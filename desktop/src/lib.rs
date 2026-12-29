//! Akaito desktop's origin-bound client.
#[path = "product/adapt.rs"]
pub mod adapt;
pub mod local;
pub mod model;
pub mod storage;

use model::*;
use reqwest::{
    Method, Url,
    blocking::{Client, Response},
    header::{HeaderValue, SET_COOKIE},
    redirect::Policy,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    time::{Duration, SystemTime},
};
use uuid::Uuid;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    Origin,
    Offline,
    Invalid,
    Ended,
    Status(u16),
    LabelLimit,
    RelationLimit,
}
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Only a definitive rejection releases the retry key. A failed transport
    /// or an invalid receipt can follow an operation which already committed.
    pub fn rejected(self) -> bool {
        matches!(
            self,
            Self::Ended
                | Self::LabelLimit
                | Self::RelationLimit
                | Self::Status(400 | 403 | 404 | 409 | 413 | 415 | 422)
        )
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum IssueEdit {
    Title(String),
    Description(String),
    Priority(String),
    AddLabel(String),
    RemoveLabel(String),
    AddRelation(Uuid),
    RemoveRelation(Uuid),
}

impl IssueEdit {
    pub fn action(&self, issue: Uuid) -> Result<Value> {
        let (action, field, value) = match self {
            Self::Title(s) if valid_issue_title(s) => ("update_issue", "title", json!(s)),
            Self::Description(s) if valid_issue_body(s) => ("update_issue", "body", json!(s)),
            Self::Priority(s) if valid_priority(s) => ("set_priority", "priority", json!(s)),
            Self::AddLabel(s) if valid_label(s) => ("add_label", "label", json!(s)),
            Self::RemoveLabel(s) if valid_label(s) => ("remove_label", "label", json!(s)),
            Self::AddRelation(id) if *id != issue => ("add_relation", "related_id", json!(id)),
            Self::RemoveRelation(id) if *id != issue => {
                ("remove_relation", "related_id", json!(id))
            }
            _ => return Err(Error::Status(422)),
        };
        Ok(json!({"action":action,"issue_id":issue,(field):value}))
    }
}

impl Receipt {
    fn matches_action(&self, action: &Value) -> bool {
        if action
            .get("department_id")
            .is_some_and(|id| *id != json!(self.department_id))
            || action
                .get("issue_id")
                .is_some_and(|id| *id != json!(self.issue_id))
        {
            return false;
        }
        let name = action["action"].as_str();
        match name {
            Some("thread_comment") => {
                self.message_id.is_some()
                    && self.delivery.as_deref() == Some("none")
                    && self.run_id.is_none()
            }
            Some("chat" | "comment") => {
                (name == Some("comment") || self.issue_id.is_none())
                    && self.message_id.is_some()
                    && matches!(
                        self.delivery.as_deref(),
                        Some("none" | "prompt" | "queued" | "steer" | "delivered")
                    )
                    && (self.delivery.as_deref() == Some("none")) == self.run_id.is_none()
            }
            _ if self.delivery.is_some() || self.message_id.is_some() => false,
            Some("cancel_wakeup" | "create_department" | "save_department") => {
                self.issue_id.is_none() && self.run_id.is_none()
            }
            Some(
                "create_issue" | "set_status" | "mark_done" | "update_issue" | "set_priority"
                | "add_label" | "remove_label" | "add_relation" | "remove_relation",
            ) => self.issue_id.is_some() && self.run_id.is_none(),
            Some("start_issue" | "start_fresh") => self.run_id.is_some(),
            Some("stop_run") => {
                self.run_id.is_some() && action["target_run_id"] == json!(self.run_id)
            }
            _ => false,
        }
    }
}

fn origin(input: &str) -> Result<String> {
    let input = input.trim();
    let url = Url::parse(input).map_err(|_| Error::Origin)?;
    let canonical = url.origin().ascii_serialization();
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if !(url.scheme() == "https" || (url.scheme() == "http" && local))
        || input.strip_suffix('/').unwrap_or(input) != canonical
    {
        return Err(Error::Origin);
    }
    Ok(canonical)
}

fn expired(expires: Option<SystemTime>) -> bool {
    expires.is_some_and(|t| t <= SystemTime::now())
}

fn expiry<'a>(attributes: impl Iterator<Item = &'a str>, now: SystemTime) -> Option<SystemTime> {
    let mut date = None;
    let mut age = None;
    for attr in attributes {
        let Some((name, value)) = attr.trim().split_once('=') else {
            continue;
        };
        if name.eq_ignore_ascii_case("max-age") {
            if let Ok(seconds) = value.trim().parse::<i64>() {
                age = Some(seconds.max(0) as u64);
            }
        } else if name.eq_ignore_ascii_case("expires") {
            date = httpdate::parse_http_date(value.trim()).ok();
        }
    }
    match age {
        Some(seconds) => now.checked_add(Duration::from_secs(seconds)),
        None => date,
    }
}

// RFC 6265 cookie-octet. A saved value must never inject a second cookie.
fn valid_cookie(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| matches!(b, 0x21 | 0x23..=0x2b | 0x2d..=0x3a | 0x3c..=0x5b | 0x5d..=0x7e))
}

#[derive(Clone)]
struct Connection {
    http: Client,
    origin: String,
    cookie: Option<HeaderValue>,
    expires: Option<SystemTime>,
}
impl Connection {
    fn new(server: &str) -> Result<Self> {
        Ok(Self {
            origin: origin(server)?,
            http: Client::builder()
                .redirect(Policy::none())
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(|_| Error::Offline)?,
            cookie: None,
            expires: None,
        })
    }

    fn authenticate(&mut self, value: &str, expires: Option<SystemTime>) -> Result<()> {
        if !valid_cookie(value) {
            return Err(Error::Invalid);
        }
        let mut header = HeaderValue::from_str(&format!("pyratite_session={value}"))
            .map_err(|_| Error::Invalid)?;
        header.set_sensitive(true);
        self.cookie = Some(header);
        self.expires = expires;
        Ok(())
    }

    fn confirm(self) -> Result<Session> {
        let account = decode(self.send("/api/session", None, None, None)?)?;
        if expired(self.expires) {
            return Err(Error::Ended);
        }
        Ok(Session {
            connection: self,
            account,
        })
    }

    fn send(
        &self,
        path: &str,
        body: Option<&Value>,
        identity: Option<Uuid>,
        key: Option<Uuid>,
    ) -> Result<Response> {
        self.request(
            if body.is_some() {
                Method::POST
            } else {
                Method::GET
            },
            path,
            body,
            identity,
            key,
        )
    }
    fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        identity: Option<Uuid>,
        key: Option<Uuid>,
    ) -> Result<Response> {
        if expired(self.expires) {
            return Err(Error::Ended);
        }
        // Accept only absolute paths within the authenticated origin.
        if !path.starts_with('/') || path.starts_with("//") {
            return Err(Error::Origin);
        }
        let url = format!("{}{path}", self.origin);
        let write = method != Method::GET;
        let mut req = self
            .http
            .request(method, url)
            .header("Accept", "application/json");
        if write {
            req = req
                .header("Origin", &self.origin)
                .header("X-Pyratite-CSRF", "1");
        }
        if let Some(body) = body {
            req = req.json(body);
        }
        if let Some(cookie) = &self.cookie {
            req = req.header("Cookie", cookie);
        }
        if let Some(id) = identity {
            req = req.header("X-Akaito-Expected-Identity", id.to_string());
        }
        if let Some(id) = key {
            req = req.header("Idempotency-Key", id.to_string());
        }
        let response = req.send().map_err(|_| Error::Offline)?;
        match response.status().as_u16() {
            200..=299 => Ok(response),
            401 | 412 if self.cookie.is_some() => Err(Error::Ended),
            409 if write && (path.ends_with("/actions") || path.ends_with("/decision")) => {
                let body: Value = decode(response)?;
                match body["code"].as_str() {
                    Some("label_limit_reached") => return Err(Error::LabelLimit),
                    Some("relation_limit_reached") => return Err(Error::RelationLimit),
                    _ => {}
                }
                if matches!(
                    body["code"].as_str(),
                    Some(
                        "actor_name_taken"
                            | "department_name_taken"
                            | "idempotency_conflict"
                            | "run_active"
                            | "run_unknown"
                            | "issue_limit_reached"
                    )
                ) {
                    Err(Error::Status(409))
                } else {
                    Err(Error::Invalid)
                }
            }
            code => Err(Error::Status(code)),
        }
    }
}
fn decode<T: DeserializeOwned>(response: Response) -> Result<T> {
    serde_json::from_reader(response.take(16 * 1024 * 1024)).map_err(|_| Error::Invalid)
}
#[derive(Clone)]
pub struct Session {
    connection: Connection,
    account: Account,
}
impl Session {
    pub fn login(server: &str, user: &str, password: &str) -> Result<Self> {
        let mut connection = Connection::new(server)?;
        #[derive(Deserialize)]
        struct Flow {
            flow_id: String,
            csrf_token: String,
        }
        let Flow {
            flow_id,
            csrf_token,
        } = decode(connection.send("/auth/v1/login", None, None, None)?)?;
        if flow_id.is_empty()
            || !flow_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(Error::Invalid);
        }
        let path = format!("/auth/v1/flows/{flow_id}");
        connection.send(
            &format!("{path}/identify"),
            Some(&json!({"identifier":user,"csrf_token":csrf_token})),
            None,
            None,
        )?;
        let response = connection.send(
            &format!("{path}/password"),
            Some(&json!({"password":password,"csrf_token":csrf_token})),
            None,
            None,
        )?;
        let cookie = response
            .headers()
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|h| h.to_str().ok())
            .find_map(|s| s.strip_prefix("pyratite_session="))
            .ok_or(Error::Invalid)?;
        let mut parts = cookie.split(';');
        let value = parts.next().ok_or(Error::Invalid)?;
        connection.authenticate(value, expiry(parts, SystemTime::now()))?;
        connection.confirm()
    }
    pub fn expired(&self) -> bool {
        expired(self.connection.expires)
    }
    pub fn account(&self) -> &Account {
        &self.account
    }
    pub fn server(&self) -> &str {
        &self.connection.origin
    }
    pub fn logout(self) -> Result<()> {
        self.connection
            .send("/auth/v1/logout", Some(&json!({})), None, None)
            .map(drop)
    }
    pub fn create(&self, name: &str) -> Result<Self> {
        let workspace = decode(self.connection.send(
            "/api/workspaces",
            Some(&json!({"name":name})),
            Some(self.account.identity_id),
            None,
        )?)?;
        let mut next = self.clone();
        next.account.workspaces.push(workspace);
        Ok(next)
    }
    pub fn open(&self, id: Uuid) -> Result<Owner> {
        let workspace = self
            .account
            .workspaces
            .iter()
            .find(|w| w.id == id)
            .ok_or(Error::Ended)?;
        Ok(Owner {
            session: self.clone(),
            workspace: workspace.clone(),
        })
    }
}
#[derive(Clone)]
pub struct Owner {
    session: Session,
    workspace: Workspace,
}

#[derive(Default, Clone, PartialEq)]
pub struct Index {
    pub departments: Vec<Department>,
    pub issues: Vec<Issue>,
    pub approvals: Vec<Approval>,
    pub machines: Vec<Machine>,
    pub partial: bool,
    pub issues_partial: bool,
    pub approvals_partial: bool,
}

#[derive(Default, Clone, PartialEq)]
pub struct Progress {
    /// Includes empty histories explicitly read via Earlier approvals.
    pub history_loaded: bool,
    pub events: Vec<Event>,
    pub approvals: Vec<Approval>,
    pub can_steer: Option<bool>,
    pub history_lost: bool,
    pub truncated: bool,
    pub more: bool,
}
impl Progress {
    /// A completed set of decisions remains visible after the next run starts.
    pub fn keep_approvals(&self) -> bool {
        self.history_loaded
            || (!self.approvals.is_empty() && self.approvals.iter().all(|a| a.decision.is_some()))
    }
}
impl Owner {
    pub fn workspace(&self) -> &Workspace {
        &self.workspace
    }
    fn path(&self, path: &str) -> String {
        format!("/api/workspaces/{}/{path}", self.workspace.id)
    }
    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let res = self
            .session
            .connection
            .send(&self.path(path), None, None, None);
        match res {
            Err(Error::Status(404))
                if matches!(path, "departments" | "issues" | "machines" | "approvals") =>
            {
                Err(Error::Ended)
            }
            _ => decode(res?),
        }
    }
    fn post<T: DeserializeOwned>(&self, path: &str, body: &Value, key: Option<Uuid>) -> Result<T> {
        decode(self.session.connection.send(
            &self.path(path),
            Some(body),
            Some(self.session.account.identity_id),
            key,
        )?)
    }
    fn pages<T: DeserializeOwned>(
        &self,
        path: &str,
        mut cursor: Option<Uuid>,
        limit: usize,
        partial: &mut bool,
    ) -> Result<Vec<T>> {
        let mut items = vec![];
        for _ in 0..limit {
            let sep = if path.contains('?') { '&' } else { '?' };
            let page: Page<T> = match cursor {
                Some(id) => match self.get(&format!("{path}{sep}before={id}")) {
                    // Expiry can invalidate an approval cursor. Never combine
                    // pages from the old snapshot with its replacement.
                    Err(Error::Status(404)) if path.starts_with("approvals") => {
                        let fresh: Page<T> = self.get(path)?;
                        *partial |= fresh.next_before.is_some();
                        return Ok(fresh.items);
                    }
                    result => result?,
                },
                None => self.get(path)?,
            };
            items.extend(page.items);
            cursor = page.next_before;
            if cursor.is_none() {
                return Ok(items);
            }
        }
        *partial = true;
        Ok(items)
    }
    pub fn index(&self) -> Result<Index> {
        let mut partial = false;
        let departments = self.pages("departments", None, 20, &mut partial)?;
        let mut issues_partial = false;
        let mut approvals_partial = false;
        let issues: Vec<Issue> = self.pages("issues", None, 20, &mut issues_partial)?;
        if !issues.iter().all(Issue::valid_fields) {
            return Err(Error::Invalid);
        }
        let approvals = self.pages("approvals", None, 20, &mut approvals_partial)?;
        let mut machines: Vec<Machine> = self.pages("machines", None, 4, &mut partial)?;
        for machine in &mut machines {
            if machine.repositories_next_before.is_some() {
                let extra: Vec<Repo> = self.pages(
                    &format!("machines/{}/repositories", machine.id),
                    machine.repositories_next_before,
                    20,
                    &mut partial,
                )?;
                machine.repositories.extend(extra);
            }
        }
        Ok(Index {
            departments,
            issues,
            approvals,
            machines,
            partial: partial || issues_partial || approvals_partial,
            issues_partial,
            approvals_partial,
        })
    }
    pub fn providers(&self) -> Result<Providers> {
        self.get("providers")
    }
    pub fn models(&self, provider: &str) -> Result<Vec<String>> {
        #[derive(Deserialize)]
        struct Models {
            models: Vec<String>,
        }
        if !matches!(provider, "openai" | "anthropic") {
            return Err(Error::Invalid);
        }
        Ok(self
            .get::<Models>(&format!("providers/{provider}/models"))?
            .models)
    }
    pub fn save_key(&self, provider: &str, key: Option<&str>) -> Result<()> {
        if !matches!(provider, "openai" | "anthropic") {
            return Err(Error::Invalid);
        }
        let res = self.session.connection.request(
            if key.is_some() {
                Method::PUT
            } else {
                Method::DELETE
            },
            &self.path(&format!("providers/{provider}")),
            key.map(|key| json!({"key":key})).as_ref(),
            Some(self.session.account.identity_id),
            None,
        )?;
        if decode::<ProviderConfig>(res)?.configured != key.is_some() {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    /// Calls use opaque delivery cursors. Preserve the oldest requested
    /// delivery as the refresh boundary when new deliveries arrive.
    pub fn calls(
        &self,
        department: Uuid,
        previous: Option<&CallHistory>,
        older: bool,
    ) -> Result<Option<CallHistory>> {
        let load = |before: Option<&str>| {
            let mut path = format!("departments/{department}/calls");
            if let Some(cursor) = before {
                let mut query =
                    Url::parse(&self.session.connection.origin).map_err(|_| Error::Origin)?;
                query.query_pairs_mut().append_pair("before", cursor);
                path.push('?');
                path.push_str(query.query().unwrap());
            }
            let page: CallHistory = self.get(&path)?;
            if !page.valid(self.workspace.actor_id, before) {
                return Err(Error::Invalid);
            }
            Ok(page)
        };
        let mut history = if let Some(prev) = previous.filter(|_| older) {
            prev.clone()
        } else {
            match load(None) {
                // An older server lacks the endpoint. A missing cursor
                // after a successful read is a failed refresh instead.
                Err(Error::Status(404)) if previous.is_none() => return Ok(None),
                result => result?,
            }
        };
        let boundary = previous.and_then(|p| p.oldest.as_ref());
        let mut seen: HashSet<_> = history.items.iter().map(|c| c.id.clone()).collect();
        for _ in 1..6 {
            let Some(cursor) = history.next_before.as_deref() else {
                break;
            };
            if history.items.len() >= THREAD_LIMIT
                || (!older && boundary.is_none_or(|id| seen.contains(id)))
            {
                break;
            }
            let page = load(Some(cursor))?;
            if history.items.len() + page.items.len() > THREAD_LIMIT
                || page.items.iter().any(|c| !seen.insert(c.id.clone()))
            {
                return Err(Error::Invalid);
            }
            history.items.extend(page.items);
            history.next_before = page.next_before;
            if older {
                break;
            }
        }
        history.oldest = boundary
            .filter(|id| !older && seen.contains(*id))
            .cloned()
            .or_else(|| history.items.last().map(|c| c.id.clone()));
        Ok(Some(history))
    }
    pub fn home(&self, id: Uuid) -> Result<Home> {
        let home: Home = self.get(&format!("departments/{id}"))?;
        if home.department.id != id || !home.thread.valid_recipients(self.workspace.actor_id) {
            return Err(Error::Invalid);
        }
        Ok(home)
    }
    pub fn candidates(&self, id: Uuid, query: &str) -> Result<Page<Issue>> {
        let mut url = Url::parse(&self.session.connection.origin).map_err(|_| Error::Origin)?;
        url.query_pairs_mut().append_pair("q", query);
        let page: Page<Issue> =
            self.get(&format!("issues/{id}/candidates?{}", url.query().unwrap()))?;
        if !page.valid_candidates() {
            return Err(Error::Invalid);
        }
        Ok(page)
    }
    pub fn detail(&self, department: Uuid, id: Uuid) -> Result<Detail> {
        let detail: Detail = self.get(&format!("issues/{id}"))?;
        if !detail.valid_fields()
            || !detail.thread.valid_recipients(self.workspace.actor_id)
            || detail.issue.id != id
            || detail.issue.department_id != department
        {
            return Err(Error::Invalid);
        }
        Ok(detail)
    }
    pub fn detail_stream(&self, department: Uuid, id: Uuid, stream: Stream) -> Result<Detail> {
        let detail: Detail = self.get(&format!("issues/{id}?stream={}", stream.key()))?;
        if !detail.valid_fields()
            || !detail.thread.valid_recipients(self.workspace.actor_id)
            || detail.issue.id != id
            || detail.issue.department_id != department
            || !stream.accepts(&detail.thread)
        {
            return Err(Error::Invalid);
        }
        Ok(detail)
    }
    pub fn older_page(
        &self,
        id: Uuid,
        stream: Option<Stream>,
        key: &str,
        thread: &mut Thread,
    ) -> Result<()> {
        let (path, cursor) = match key {
            "messages" => (key, thread.messages.next_before),
            "attempts" => (key, thread.attempts.next_before),
            "activity" => (key, thread.activity.next_before),
            _ => return Err(Error::Invalid),
        };
        let Some(cursor) = cursor else { return Ok(()) };
        let query = format!("{path}_before={cursor}");
        let prior = match stream {
            Some(stream) => {
                let detail: Detail =
                    self.get(&format!("issues/{id}?stream={}&{query}", stream.key()))?;
                if !detail.valid_fields()
                    || !detail.thread.valid_recipients(self.workspace.actor_id)
                    || detail.issue.id != id
                    || !stream.accepts(&detail.thread)
                {
                    return Err(Error::Invalid);
                }
                detail.thread
            }
            None => {
                let home: Home = self.get(&format!("departments/{id}?{query}"))?;
                if home.department.id != id
                    || !home.thread.valid_recipients(self.workspace.actor_id)
                {
                    return Err(Error::Invalid);
                }
                home.thread
            }
        };
        fn prepend<T>(
            page: &mut Page<T>,
            mut older: Page<T>,
            id: impl Fn(&T) -> Uuid,
        ) -> Result<()> {
            let mut known: std::collections::HashSet<_> = page.items.iter().map(&id).collect();
            if page.items.len() + older.items.len() > THREAD_LIMIT
                || older.items.iter().any(|row| !known.insert(id(row)))
            {
                return Err(Error::Invalid);
            }
            older.items.append(&mut page.items);
            *page = older;
            Ok(())
        }
        match key {
            "messages" => prepend(&mut thread.messages, prior.messages, |m| m.id),
            "attempts" => prepend(&mut thread.attempts, prior.attempts, |r| r.id),
            "activity" => prepend(&mut thread.activity, prior.activity, |a| a.id),
            _ => Err(Error::Invalid),
        }
    }
    fn run_approvals(&self, id: Uuid, partial: &mut bool) -> Result<Vec<Approval>> {
        let rows: Vec<Approval> =
            self.pages(&format!("approvals?run_id={id}"), None, 20, partial)?;
        let mut seen = HashSet::new();
        if rows.iter().any(|a| a.run_id != id || !seen.insert(a.id)) {
            return Err(Error::Invalid);
        }
        Ok(rows)
    }
    /// Read just the requests, without downloading past event streams.
    /// Commit the batch only if every run's history was complete.
    pub fn earlier_approvals(&self, ids: &[Uuid]) -> Result<HashMap<Uuid, Progress>> {
        let mut history = HashMap::new();
        for &id in ids {
            let mut partial = false;
            let approvals = self.run_approvals(id, &mut partial)?;
            if partial {
                return Err(Error::Invalid);
            }
            history.insert(
                id,
                Progress {
                    approvals,
                    history_loaded: true,
                    ..Default::default()
                },
            );
        }
        Ok(history)
    }
    pub fn progress(&self, id: Uuid, mut previous: Progress) -> Result<Progress> {
        #[derive(Deserialize)]
        struct Events {
            items: Vec<Event>,
            next_after: u64,
        }
        let after = previous.events.last().map_or(0, |e| e.seq);
        let page: Events = self.get(&format!("runs/{id}/events?after={after}"))?;
        previous.more = page.items.len() == 50;
        let mut seq = after;
        for item in page.items {
            seq += 1;
            if item.seq != seq {
                return Err(Error::Invalid);
            }
            match item.event {
                Step::TurnStarted {
                    history_lost,
                    can_steer,
                } => {
                    previous.history_lost |= history_lost;
                    previous.can_steer = Some(can_steer);
                }
                Step::TurnFinished { .. } | Step::RuntimeDisconnected { .. } => {
                    previous.can_steer = None
                }
                _ => {}
            }
            previous.events.push(item);
        }
        if page.next_after != seq {
            return Err(Error::Invalid);
        }
        if previous.events.len() > 300 {
            previous.events.drain(..previous.events.len() - 300);
            previous.truncated = true;
        }
        previous.approvals = self.run_approvals(id, &mut previous.truncated)?;
        Ok(previous)
    }
    pub fn action(&self, key: Uuid, body: &Value) -> Result<Receipt> {
        let receipt: Receipt = self.post("actions", body, Some(key))?;
        if !receipt.matches_action(body) {
            return Err(Error::Invalid);
        }
        Ok(receipt)
    }
    pub fn decide(&self, id: Uuid, allow: bool) -> Result<Approval> {
        let decision = if allow { "allow_once" } else { "deny" };
        let approval: Approval = self.post(
            &format!("approvals/{id}/decision"),
            &json!({"decision":decision}),
            None,
        )?;
        if approval.id != id
            || approval.decision.as_deref() != Some(decision)
            || approval.decided_by != Some(self.workspace.actor_id)
            || approval.withdrawn_at.is_some()
            || approval.allowed.is_some() && approval.responded_at.is_none()
            || !allow && approval.allowed == Some(true)
        {
            return Err(Error::Invalid);
        }
        Ok(approval)
    }
    pub fn pair(&self) -> Result<Pairing> {
        self.post("pairing-codes", &json!({}), None)
    }
    pub fn revoke(&self, id: Uuid) -> Result<()> {
        self.post::<Value>(&format!("machines/{id}/revoke"), &json!({}), None)
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    #[test]
    fn retries_distinguish_rejections_from_unconfirmed_receipts() {
        for error in [Error::Invalid, Error::Offline, Error::Status(503)] {
            assert!(!error.rejected())
        }
        for code in [400, 403, 404, 409, 413, 415, 422] {
            assert!(Error::Status(code).rejected())
        }
        let issue = Uuid::new_v4();
        let run = Uuid::new_v4();
        let mut receipt = Receipt {
            department_id: Uuid::new_v4(),
            issue_id: Some(issue),
            run_id: None,
            message_id: Some(Uuid::new_v4()),
            delivery: Some("none".into()),
        };
        let action = json!({"action":"thread_comment","issue_id":issue});
        assert!(receipt.matches_action(&action));
        assert!(
            !receipt.matches_action(&json!({"action":"thread_comment","issue_id":Uuid::new_v4()}))
        );
        receipt.run_id = Some(run);
        assert!(!receipt.matches_action(&action));
        receipt.delivery = Some("queued".into());
        assert!(receipt.matches_action(&json!({"action":"comment","issue_id":issue})));
        assert!(
            !receipt
                .matches_action(&json!({"action":"chat","department_id":receipt.department_id}))
        );
        receipt.delivery = None;
        receipt.message_id = None;
        assert!(receipt.matches_action(&json!({"action":"stop_run","target_run_id":run})));
        assert!(
            !receipt.matches_action(&json!({"action":"stop_run","target_run_id":Uuid::new_v4()}))
        );
    }
    #[test]
    fn issue_writes_are_scoped_and_leave_unrelated_fields_alone() {
        use IssueEdit::*;
        let id = Uuid::new_v4();
        let other = Uuid::new_v4();
        let receipt = Receipt {
            issue_id: Some(id),
            department_id: other,
            run_id: None,
            message_id: None,
            delivery: None,
        };
        for edit in [
            Title("제목".repeat(120)),
            Description(String::new()),
            Priority("urgent".into()),
            AddLabel("검".repeat(40)),
            RemoveLabel("Fix".into()),
            AddRelation(other),
            RemoveRelation(other),
        ] {
            let action = edit.action(id).unwrap();
            assert_eq!(action.as_object().unwrap().len(), 3);
            assert!(receipt.matches_action(&action));
            assert!(!receipt.matches_action(&edit.action(Uuid::new_v4()).unwrap()));
        }
        for edit in [
            Title("a".repeat(241)),
            Description("한".repeat(16385)),
            Priority("hot".into()),
            AddLabel("a".repeat(41)),
            AddRelation(id),
            RemoveRelation(id),
        ] {
            assert_eq!(edit.action(id), Err(Error::Status(422)));
        }
        assert!(Error::LabelLimit.rejected() && Error::RelationLimit.rejected());
    }
    #[test]
    fn reads_withdrawn_large_and_unknown_events() {
        let events: Vec<Event> = serde_json::from_str(
            r#"[
            {"seq":1,"event":{"type":"request_withdrawn","approval_id":"00000000-0000-4000-8000-000000000001"}},
            {"seq":2,"event":{"type":"usage","input_tokens":7,"output_tokens":"9007199254740993"}},
            {"seq":3,"event":{"type":"from_a_newer_server","field":1}}]"#,
        )
        .unwrap();
        assert!(matches!(events[0].event, Step::RequestWithdrawn { .. }));
        assert!(matches!(
            events[1].event,
            Step::Usage {
                input_tokens: 7,
                output_tokens: 9_007_199_254_740_993
            }
        ));
        assert!(matches!(events[2].event, Step::Unknown));
    }

    #[test]
    fn cookie_lifetime_uses_max_age_before_expires() {
        let now = SystemTime::UNIX_EPOCH;
        let date = "Expires=Wed, 21 Oct 2015 07:28:00 GMT";
        let parse = |attrs: &[&str]| expiry(attrs.iter().copied(), now);
        assert_eq!(parse(&[date]), Some(now + Duration::from_secs(1445412480)));
        assert_eq!(
            parse(&[date, " MAX-AGE=604800"]),
            Some(now + Duration::from_secs(604800))
        );
        assert_eq!(parse(&["max-age=0", date]), Some(now));
        assert_eq!(parse(&["Max-Age=-1"]), Some(now));
        assert_eq!(parse(&["Secure", "Expires=invalid"]), None);
        assert_eq!(parse(&["Max-Age=bad", date]), parse(&[date]));
    }

    #[test]
    fn rejects_non_origins_and_remote_plaintext() {
        for value in [
            "https://name@host",
            "http://127.0.0.1.invalid",
            "https://localhost/path/..",
            "http://host",
            "https://host?api",
            "file:///",
            "https://host#frag",
            "https://user:password@host",
        ] {
            assert_eq!(origin(value), Err(Error::Origin));
        }
        for value in [
            "https://example.org",
            "http://localhost:3210",
            "http://127.0.0.1:3210",
            "http://[::1]",
        ] {
            assert_eq!(origin(value).unwrap(), value);
        }
    }

    fn responder(
        replies: Vec<(&'static str, &'static str, String)>,
    ) -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        (
            address,
            thread::spawn(move || {
                replies.into_iter().map(|(status,headers,body)|{
                let (mut socket,_) = listener.accept().unwrap();
                let mut input=BufReader::new(&socket);
                let mut request=String::new();
                while !request.ends_with("\r\n\r\n") {assert!(input.read_line(&mut request).unwrap()>0)}
                let size=request.lines().find_map(|line|line.strip_prefix("content-length: ")).unwrap_or("0").parse::<usize>().unwrap();
                let mut bytes=vec![0;size];input.read_exact(&mut bytes).unwrap();
                write!(socket,"HTTP/1.1 {status}\r\nConnection: close\r\n{headers}Content-Length: {}\r\n\r\n{body}",body.len()).unwrap();
                request
            }).collect()
            }),
        )
    }
    #[test]
    fn calls_follow_opaque_cursors_and_refresh_through_the_requested_boundary() {
        let ws = Uuid::new_v4();
        let dept = Uuid::new_v4();
        let session = json!({"identity_id":Uuid::new_v4(),"name":"Owner","workspaces":[{"id":ws,"name":"Studio","actor_id":Uuid::new_v4()}]});
        let row = |id: &str| {
            json!({"id":id,"message_id":Uuid::new_v4(),"exchange_id":Uuid::new_v4(),
            "sender":{"id":Uuid::new_v4(),"name":"Roy","kind":"coordinator"},
            "target":null,"issue":{"id":Uuid::new_v4(),"number":1,"title":"First"},
            "state":"missed","body":"Hi","mentions":[],"created_at":1})
        };
        let cursor = "a/b?+& x";
        let first = json!({"items":[row(cursor)],"next_before":cursor}).to_string();
        let older = json!({"items":[row("first")],"next_before":"first"}).to_string();
        let update =
            json!({"items":[row("second"),row("first"),row("extra")],"next_before":"extra"})
                .to_string();
        let (url, server) = responder(vec![
            ("200 OK", "", session.to_string()),
            ("404 Not Found", "", "{}".to_owned()),
            ("200 OK", "", first.clone()),
            ("200 OK", "", older),
            ("200 OK", "", first.clone()),
            ("200 OK", "", update),
            ("404 Not Found", "", "{}".to_owned()),
            ("200 OK", "", first.clone()),
            ("200 OK", "", first),
        ]);
        let owner = Connection::new(&url)
            .unwrap()
            .confirm()
            .unwrap()
            .open(ws)
            .unwrap();
        assert!(owner.calls(dept, None, false).unwrap().is_none());
        let page = owner.calls(dept, None, false).unwrap().unwrap();
        let history = owner.calls(dept, Some(&page), true).unwrap().unwrap();
        assert_eq!(history.oldest.as_deref(), Some("first"));
        let refreshed = owner.calls(dept, Some(&history), false).unwrap().unwrap();
        assert_eq!(refreshed.items.len(), 4);
        assert_eq!(refreshed.oldest, history.oldest);
        assert_eq!(
            owner.calls(dept, Some(&refreshed), true),
            Err(Error::Status(404))
        );
        assert_eq!(
            owner.calls(dept, Some(&history), false),
            Err(Error::Invalid)
        );
        let req = server.join().unwrap();
        assert!(req[3].starts_with(&format!(
            "GET /api/workspaces/{ws}/departments/{dept}/calls?before=a%2Fb%3F%2B%26+x "
        )));
        assert_eq!(req[3], req[5]);
    }

    #[test]
    fn earlier_approval_pages_require_a_complete_consistent_snapshot() {
        let ws = Uuid::new_v4();
        let run = Uuid::new_v4();
        let cursor = Uuid::new_v4();
        let session = json!({"identity_id":Uuid::new_v4(),"name":"Owner","workspaces":[{"id":ws,"name":"Studio","actor_id":Uuid::new_v4()}]});
        let row = json!({"id":Uuid::new_v4(),"run_id":run,"actor_id":Uuid::new_v4(),"department_id":Uuid::new_v4(),"summary":"check","kind":"command","created_at":1,"expires_at":2,"decision":"deny"});
        let page = json!({"items":[row],"next_before":cursor}).to_string();
        let last = json!({"items":[row],"next_before":null}).to_string();
        let empty = json!({"items":[],"next_before":null}).to_string();
        let (url, handle) = responder(vec![
            ("200 OK", "", session.to_string()),
            ("200 OK", "", page.clone()),
            ("200 OK", "", empty.clone()),
            ("200 OK", "", page.clone()),
            ("404 Not Found", "", "{}".into()),
            ("200 OK", "", empty),
            ("200 OK", "", page.clone()),
            ("200 OK", "", last.clone()),
            ("200 OK", "", last),
            ("200 OK", "", page.clone()),
            ("404 Not Found", "", "{}".into()),
            ("200 OK", "", page),
        ]);
        let owner = Connection::new(&url)
            .unwrap()
            .confirm()
            .unwrap()
            .open(ws)
            .unwrap();
        let history = owner.earlier_approvals(&[run]).unwrap();
        assert_eq!(history[&run].approvals.len(), 1);
        let fresh = owner.earlier_approvals(&[run]).unwrap();
        assert!(fresh[&run].approvals.is_empty() && fresh[&run].keep_approvals());
        // Duplicate, foreign run and still-partial replacement respectively.
        for id in [run, Uuid::new_v4(), run] {
            assert_eq!(owner.earlier_approvals(&[id]).err(), Some(Error::Invalid));
        }
        let requests = handle.join().unwrap();
        assert!(requests[2].starts_with(&format!(
            "GET /api/workspaces/{ws}/approvals?run_id={run}&before={cursor} "
        )));
    }
    const FLOW: &str = r#"{"flow_id":"login","csrf_token":"local"}"#;
    #[test]
    fn no_redirects_password_replay_or_missing_cookie() {
        for (status, headers, error) in [
            ("401 Unauthorized", "", Error::Status(401)),
            ("200 OK", "", Error::Invalid),
            (
                "307 Temporary Redirect",
                "Location: http://localhost:1/\r\n",
                Error::Status(307),
            ),
        ] {
            let (url, handle) = responder(vec![
                ("200 OK", "", FLOW.into()),
                ("200 OK", "", "{}".into()),
                (status, headers, "{}".into()),
            ]);
            assert_eq!(Session::login(&url, "owner", "dummy").err(), Some(error));
            assert_eq!(handle.join().unwrap().len(), 3);
        }
    }
    #[test]
    fn applies_expected_identity_and_discards_lost_workspace() {
        let identity = Uuid::new_v4();
        let workspace = Uuid::new_v4();
        let session = json!({"identity_id":identity,"name":"Owner","workspaces":[{"id":workspace,"name":"Studio","actor_id":Uuid::new_v4()}]});
        let (url, handle) = responder(vec![
            ("200 OK", "", FLOW.into()),
            ("200 OK", "", "{}".into()),
            (
                "200 OK",
                "Set-Cookie: pyratite_session=fixture; Path=/; Secure\r\n",
                "{}".into(),
            ),
            ("200 OK", "", session.to_string()),
            ("404 Not Found", "", "{}".into()),
            ("412 Precondition Failed", "", "{}".into()),
        ]);
        let auth = Session::login(&url, "owner", "dummy").unwrap();
        assert!(auth.saved().is_none(), "no persistence without a lifetime");
        assert_eq!(auth.open(Uuid::new_v4()).err(), Some(Error::Ended));
        let client = auth.open(workspace).unwrap();
        assert_eq!(client.index().err(), Some(Error::Ended));
        let key = Uuid::new_v4();
        assert_eq!(client.action(key, &json!({})).err(), Some(Error::Ended));
        let requests = handle.join().unwrap();
        let last = requests.last().unwrap();
        for required in [
            format!("/api/workspaces/{workspace}/actions"),
            format!("origin: {url}"),
            format!("x-akaito-expected-identity: {identity}"),
            format!("idempotency-key: {key}"),
            "x-pyratite-csrf: 1".into(),
            "cookie: pyratite_session=fixture".into(),
        ] {
            assert!(last.contains(&required));
        }
    }
}
#[path = "product/tokens.rs"]
pub mod tokens;
pub mod types;
