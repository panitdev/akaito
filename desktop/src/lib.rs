//! Akaito desktop's origin-bound client.
pub mod local;
pub mod model;
pub mod storage;

use model::*;
use reqwest::{
    Url,
    blocking::{Client, Response},
    header::{HeaderValue, SET_COOKIE},
    redirect::Policy,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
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
}
pub type Result<T> = std::result::Result<T, Error>;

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
        if expired(self.expires) {
            return Err(Error::Ended);
        }
        // Accept only absolute paths within the authenticated origin.
        if !path.starts_with('/') || path.starts_with("//") {
            return Err(Error::Origin);
        }
        let url = format!("{}{path}", self.origin);
        let mut req = if let Some(body) = body {
            self.http
                .post(url)
                .header("Origin", &self.origin)
                .header("X-Pyratite-CSRF", "1")
                .json(body)
        } else {
            self.http.get(url)
        }
        .header("Accept", "application/json");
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
}

#[derive(Default, Clone, PartialEq)]
pub struct Progress {
    pub events: Vec<Event>,
    pub approvals: Vec<Approval>,
    pub can_steer: Option<bool>,
    pub history_lost: bool,
    pub truncated: bool,
    pub more: bool,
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
                Some(id) => self.get(&format!("{path}{sep}before={id}"))?,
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
        let issues = self.pages("issues", None, 20, &mut partial)?;
        let approvals = self.pages("approvals", None, 20, &mut partial)?;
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
            partial,
        })
    }
    pub fn home(&self, id: Uuid) -> Result<Home> {
        let home: Home = self.get(&format!("departments/{id}"))?;
        if home.department.id != id {
            return Err(Error::Invalid);
        }
        Ok(home)
    }
    pub fn detail(&self, department: Uuid, id: Uuid) -> Result<Detail> {
        let detail: Detail = self.get(&format!("issues/{id}"))?;
        if detail.issue.id != id || detail.issue.department_id != department {
            return Err(Error::Invalid);
        }
        Ok(detail)
    }
    pub fn older(&self, id: Uuid, issue: bool, thread: &mut Thread) -> Result<()> {
        let path = if issue { "issues" } else { "departments" };
        let mut query = Vec::new();
        for (key, cursor) in [
            ("messages", thread.messages.next_before),
            ("attempts", thread.attempts.next_before),
            ("activity", thread.activity.next_before),
        ] {
            if let Some(cursor) = cursor {
                query.push(format!("{key}_before={cursor}"));
            }
        }
        #[derive(Deserialize)]
        struct Wrapper {
            thread: Thread,
        }
        let older: Wrapper = self.get(&format!("{path}/{id}?{}", query.join("&")))?;
        fn prepend<T>(page: &mut Page<T>, mut older: Page<T>) {
            if page.next_before.is_some() {
                older.items.append(&mut page.items);
                *page = older;
            }
        }
        prepend(&mut thread.messages, older.thread.messages);
        prepend(&mut thread.attempts, older.thread.attempts);
        prepend(&mut thread.activity, older.thread.activity);
        Ok(())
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
            if let Step::TurnStarted {
                history_lost,
                can_steer,
            } = item.event
            {
                previous.history_lost |= history_lost;
                previous.can_steer = Some(can_steer);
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
        previous.approvals = self.pages(
            &format!("approvals?run_id={id}"),
            None,
            20,
            &mut previous.truncated,
        )?;
        if previous.approvals.iter().any(|a| a.run_id != id) {
            return Err(Error::Invalid);
        }
        Ok(previous)
    }
    pub fn action(&self, key: Uuid, body: &Value) -> Result<Receipt> {
        self.post("actions", body, Some(key))
    }
    pub fn decide(&self, id: Uuid, allow: bool) -> Result<Approval> {
        self.post(
            &format!("approvals/{id}/decision"),
            &json!({"decision":if allow {"allow_once"} else {"deny"}}),
            None,
        )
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
