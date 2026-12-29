use akaito_desktop::{
    local,
    storage::{self, Command, Saved},
};
use std::sync::mpsc::{Receiver, Sender};
mod logo;
mod motion;
mod notifications;
mod product;
#[cfg(feature = "specimen")]
mod specimen;
mod views;

use akaito_desktop::{Error, Index, Owner, Progress, Result, Session, model::*};
use charlotte_gpui::{
    DialogHandle, InputState, OverlayHost, OverlayStack, Root, TextareaState, Theme,
};
use gpui::{prelude::*, *};
use gpui_component::ThemeMode;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    env,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

type Cx<'a> = Context<'a, Desktop>;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Page {
    #[default]
    Home,
    Activity,
    Machines,
    Welcome,
    Log,
    All,
    Department,
    Edit,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Route {
    department: Option<Uuid>,
    issue: Option<Uuid>,
    page: Page,
}

type Depth = HashMap<(Uuid, Option<Stream>, String), u8>;
#[derive(Default, PartialEq)]
#[cfg_attr(feature = "specimen", derive(Clone))]
struct Data {
    index: Index,
    homes: HashMap<Uuid, Home>,
    details: HashMap<Uuid, Detail>,
    comments: Option<Detail>,
    progress: HashMap<Uuid, Progress>,
}
impl Data {
    fn load(
        owner: Owner,
        route: Route,
        depth: Depth,
        expanded: HashSet<Uuid>,
        mut previous: HashMap<Uuid, Progress>,
        waiting_page: usize,
    ) -> Result<Self> {
        let mut data = Self {
            index: owner.index()?,
            ..Default::default()
        };
        if let Some(dep) = route.department
            && route.page == Page::Home
        {
            data.homes.insert(dep, owner.home(dep)?);
        }
        if let (Some(dep), Some(issue)) = (route.department, route.issue) {
            data.details
                .insert(issue, owner.detail_stream(dep, issue, Stream::Log)?);
            if matches!(route.page, Page::Activity | Page::Log) {
                data.comments = Some(owner.detail_stream(dep, issue, Stream::Comments)?);
            }
        }
        // Verify the senders of requests on this page against their conversations.
        if matches!(route.page, Page::All | Page::Home) {
            for (dept, issue) in data.index.waiting_lookups(route.department, waiting_page) {
                if let Some(id) = issue {
                    if let std::collections::hash_map::Entry::Vacant(entry) = data.details.entry(id)
                    {
                        entry.insert(owner.detail_stream(dept, id, Stream::Log)?);
                    }
                } else if let std::collections::hash_map::Entry::Vacant(entry) =
                    data.homes.entry(dept)
                {
                    entry.insert(owner.home(dept)?);
                }
            }
        }
        for (id, stream, thread) in data
            .homes
            .values_mut()
            .map(|h| (h.department.id, None, &mut h.thread))
            .chain(
                data.details
                    .values_mut()
                    .map(|d| (d.issue.id, Some(Stream::Log), &mut d.thread)),
            )
            .chain(
                data.comments
                    .iter_mut()
                    .map(|d| (d.issue.id, Some(Stream::Comments), &mut d.thread)),
            )
        {
            for ((target, channel, key), pages) in &depth {
                if (*target, *channel) == (id, stream) {
                    for _ in 0..*pages {
                        owner.older_page(id, stream, key, thread)?;
                    }
                }
            }
            if stream == Some(Stream::Comments) {
                continue;
            }
            for (n, run) in thread.attempts.items.iter().rev().enumerate() {
                if n == 0 || run.active() || expanded.contains(&run.id) {
                    data.progress.insert(
                        run.id,
                        owner.progress(run.id, previous.remove(&run.id).unwrap_or_default())?,
                    );
                } else if let Some(p) = previous.remove(&run.id)
                    && p.keep_approvals()
                {
                    data.progress.insert(run.id, p);
                }
            }
        }
        for run in data
            .details
            .values()
            .filter_map(|d| d.issue.latest_run.as_ref())
        {
            if let std::collections::hash_map::Entry::Vacant(entry) = data.progress.entry(run.id) {
                entry.insert(owner.progress(run.id, previous.remove(&run.id).unwrap_or_default())?);
            }
        }
        Ok(data)
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Default)]
struct WorkspaceView {
    product: product::State,
    client: Option<Owner>,
    route: Route,
    history: Vec<Route>,
    data: Data,
    calls: Option<CallHistory>,
    calls_error: bool,
    calls_unavailable: bool,
    calls_at: Option<Instant>,
    calls_task: Option<Task<()>>,
    older_calls: bool,
    ready: bool,
    depth: Depth,
    expanded: HashSet<Uuid>,
    sending: Option<(Uuid, String, Entity<TextareaState>, SharedString)>,
    flight_targets: HashMap<String, SharedString>,
    sent: HashMap<String, product::live::SentPrompt>,
    held: HashSet<(Uuid, Stream)>,
    receipts: HashMap<Uuid, Approval>,
    seen_requests: HashMap<Uuid, i64>,
    pending: HashMap<String, (Uuid, u64)>,
    next_action: u64,
    revision: u64,
    decisions: HashMap<Uuid, bool>,
    pairing: Option<Pairing>,
    pairing_flow: views::machines::PairingFlow,
    pending_dialog: Option<DialogHandle>,
    show_new_issue: bool,
    issue_department: Option<Uuid>,
    issue_invalid: Option<&'static str>,
    settings: views::settings::Settings,
    repository: Option<Uuid>,
    runtime: String,
    motion: motion::Motion,
}

enum Startup {
    Loading,
    Confirming(Saved, Option<Uuid>),
    Done,
}

struct Auth {
    generation: u64,
    startup: Startup,
    session: Option<Session>,
    drafts: HashMap<Uuid, product::Drafts>,
    store: Option<Sender<Command>>,
}

impl Auth {
    fn new(store: Option<Sender<Command>>) -> Self {
        Self {
            generation: 0,
            startup: if store.is_some() {
                Startup::Loading
            } else {
                Startup::Done
            },
            session: None,
            drafts: HashMap::new(),
            store,
        }
    }

    fn persist(&self, command: Command) {
        if let Some(store) = &self.store {
            let _ = store.send(command);
        }
    }

    fn forget(&mut self) {
        self.generation += 1;
        self.session = None;
        self.drafts.clear();
        self.startup = Startup::Done;
        self.persist(Command::Clear);
    }

    fn failure(&mut self, error: Error) -> bool {
        if error == Error::Ended {
            self.forget();
            return true;
        }
        false
    }

    fn current<T>(&self, generation: u64, response: Result<T>) -> Option<Result<T>> {
        (generation == self.generation).then_some(response)
    }

    fn loaded(&mut self, value: Option<(Saved, Option<Uuid>)>) {
        if matches!(self.startup, Startup::Loading) {
            self.startup = match value {
                Some((saved, workspace)) => Startup::Confirming(saved, workspace),
                None => Startup::Done,
            };
        }
    }
}

struct Desktop {
    auth: Auth,
    storage_warning: bool,
    /// Prefills sign-in. Survives sign-out, unlike everything in `view`.
    server: String,
    focus: FocusHandle,
    overlays: Entity<OverlayHost>,
    stack: OverlayStack,
    view: WorkspaceView,
    fields: HashMap<&'static str, Entity<InputState>>,
    description: Option<Entity<TextareaState>>,
    working: Option<String>,
    ko: bool,
    dark: bool,
    busy: bool,
    refreshing: bool,
    refresh_at: Instant,
    error: Option<Error>,
    poll_error: Option<Error>,
    notice: Option<(&'static str, &'static str)>,
}

// An unconfirmed edit may already have committed. Its receipt is no
// longer a valid retry once we have changed the same value again.
fn edit_target(payload: &str) -> Option<(Uuid, String)> {
    let body: Value = serde_json::from_str(payload).ok()?;
    let id = body["issue_id"].as_str()?.parse::<Uuid>().ok()?;
    let field = match body["action"].as_str()? {
        "update_issue" if body.get("title").is_some() => "title".into(),
        "update_issue" => "body".into(),
        "set_priority" => "priority".into(),
        "set_status" | "mark_done" => "status".into(),
        "add_label" | "remove_label" => {
            let nfkc = icu_normalizer::ComposingNormalizer::new_nfkc();
            let name = nfkc.normalize(body["label"].as_str()?);
            let mut folded = String::new();
            for ch in name.chars().flat_map(char::to_lowercase) {
                if ch == 'ı' {
                    folded.push(ch);
                } else {
                    folded.extend(ch.to_uppercase());
                }
            }
            let key = nfkc
                .normalize(&folded)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            format!("label:{key}")
        }
        "add_relation" | "remove_relation" => {
            let other = body["related_id"].as_str()?.parse::<Uuid>().ok()?;
            return Some((id.min(other), format!("relation:{}", id.max(other))));
        }
        _ => return None,
    };
    Some((id, field))
}

impl WorkspaceView {
    fn succeeded(&mut self, payload: &str) {
        if let Some((_, order)) = self.pending.remove(payload)
            && !self.pending.is_empty()
            && let Some(target) = edit_target(payload)
        {
            self.pending
                .retain(|other, (_, n)| *n > order || edit_target(other).as_ref() != Some(&target));
        }
    }
    fn action_key(&mut self, payload: &str) -> Result<Uuid> {
        if self.pending.len() >= 32 && !self.pending.contains_key(payload) {
            return Err(Error::Invalid);
        }
        // Retrying can be the first time the server sees this payload.
        // Preserve its key but put it after any intervening submissions.
        self.next_action += 1;
        let key = self.pending.get(payload).map_or_else(Uuid::new_v4, |p| p.0);
        self.pending
            .insert(payload.to_owned(), (key, self.next_action));
        Ok(key)
    }
}

impl Desktop {
    fn new(
        window: &mut Window,
        cx: &mut Cx,
        storage: Option<(Sender<Command>, Receiver<storage::Event>)>,
    ) -> Self {
        let (store, events) = storage.unzip();
        let ko = env::var("LANG").is_ok_and(|v| v.starts_with("ko"));
        Self::set_language(ko, cx);
        let dark = ThemeMode::from(window.appearance()).is_dark();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                if this
                    .update_in(cx, |app, _, cx| {
                        if let Some(events) = &events {
                            app.storage_events(events, cx);
                        }
                        if app.auth.session.as_ref().is_some_and(Session::expired)
                            || matches!(&app.auth.startup, Startup::Confirming(saved, _) if saved.expired()) {
                            app.failure(Error::Ended);
                            cx.notify();
                        }
                        app.update_pairing(cx);
                        // Also without focus: the window may stand beside another one.
                        if app.refresh_at <= Instant::now() {
                            app.refresh(cx);
                        }
                        app.refresh_calls(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let (overlays, stack) = OverlayHost::new(window, cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let app = Self {
            auth: Auth::new(store),
            storage_warning: false,
            server: "http://localhost:3210".into(),
            focus,
            overlays,
            stack,
            view: WorkspaceView::default(),
            fields: HashMap::new(),
            description: None,
            working: None,
            ko,
            dark,
            busy: false,
            refreshing: false,
            refresh_at: Instant::now(),
            error: None,
            poll_error: None,
            notice: None,
        };
        #[cfg(feature = "specimen")]
        let app = specimen::install(app, window, cx);
        app
    }
    fn storage_events(&mut self, events: &Receiver<storage::Event>, cx: &mut Cx) {
        use std::sync::mpsc::TryRecvError;
        while self.auth.store.is_some() {
            match events.try_recv() {
                Ok(storage::Event::Server(server)) => self.server = server,
                Ok(storage::Event::Loaded(value)) => {
                    self.auth.loaded(value);
                    self.resume(cx);
                }
                Ok(storage::Event::Unavailable) => self.storage_warning = true,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.auth.store = None;
                    self.auth.loaded(None);
                    self.storage_warning = true;
                }
            }
            cx.notify();
        }
    }

    fn reset(&mut self) {
        if let Some(owner) = &self.view.client {
            self.view
                .product
                .reset_issue(self.view.route.issue, None, false);
            let mut drafts = std::mem::take(&mut self.view.product.drafts);
            drafts.leave_workspace();
            self.auth.drafts.insert(owner.workspace().id, drafts);
        }
        self.auth.generation += 1;
        self.reset_view();
    }
    fn reset_view(&mut self) {
        self.view = WorkspaceView::default();
        self.fields.clear();
        self.description = None;
        self.working = None;
        self.busy = false;
        self.refreshing = false;
        self.error = None;
        self.poll_error = None;
        self.notice = None;
    }
    fn failure(&mut self, error: Error) {
        if self.auth.failure(error) {
            self.reset_view();
        }
        self.error = Some(error);
    }
    pub(crate) fn track_dialog(&mut self, handle: &DialogHandle, w: &mut Window, cx: &mut Cx) {
        if self.busy {
            handle.set_error(None, w);
            handle.set_busy(true, w);
            self.view.pending_dialog = Some(handle.clone());
        } else if self.view.client.is_some()
            && let Some(error) = self.error.take()
        {
            handle.set_busy(false, w);
            handle.set_error(Some(self.message(error).into()), w);
        } else {
            handle.close(w, cx);
        }
    }
    fn task<T: Send + 'static>(
        &mut self,
        cx: &mut Cx,
        work: impl FnOnce() -> Result<T> + Send + 'static,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Cx) + 'static,
    ) {
        if self.busy {
            return;
        }
        self.error = None;
        self.notice = None;
        self.busy = true;
        self.view.revision = self.view.revision.wrapping_add(1);
        let generation = self.auth.generation;
        let task = cx.background_executor().spawn(async move { work() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, w, cx| {
                let Some(result) = app.auth.current(generation, result) else {
                    return;
                };
                app.busy = false;
                app.working = None;
                let dialog = app.view.pending_dialog.take();
                match result {
                    Ok(value) => apply(app, value, w, cx),
                    Err(error) => {
                        app.view.sending = None;
                        app.failure(error)
                    }
                }
                if let Some(handle) = dialog {
                    app.track_dialog(&handle, w, cx);
                }
                app.refresh_at = Instant::now();
                cx.notify();
            });
        })
        .detach();
    }
    // Calls poll independently. A missing route on older servers or an
    // error on this stream must not disable the rest of the conversation.
    fn refresh_calls(&mut self, cx: &mut Cx) {
        let v = &mut self.view;
        let Some(dept) = v.route.department else {
            return;
        };
        if v.route.page != Page::Home
            || v.calls_unavailable
            || v.calls_task.is_some()
            || v.calls_at.is_some_and(|due| due > Instant::now())
        {
            return;
        }
        let Some(owner) = v.client.clone() else {
            return;
        };
        let generation = self.auth.generation;
        let older = v.older_calls;
        let previous = v.calls.clone();
        let task = cx
            .background_executor()
            .spawn(async move { owner.calls(dept, previous.as_ref(), older) });
        v.calls_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                let Some(result) = app.auth.current(generation, result) else {
                    return;
                };
                let view = &mut app.view;
                if view.route.page != Page::Home || view.route.department != Some(dept) {
                    return;
                }
                view.calls_task = None;
                if older {
                    view.older_calls = false;
                }
                view.calls_at =
                    (!view.older_calls).then(|| Instant::now() + Duration::from_millis(1200));
                match result {
                    Err(Error::Ended) => app.failure(Error::Ended),
                    Err(_) => view.calls_error = true,
                    Ok(data) => {
                        view.calls_unavailable = data.is_none();
                        if !older && !view.calls_error && data == view.calls {
                            return;
                        }
                        view.calls = data;
                        view.calls_error = false;
                    }
                }
                cx.notify();
            });
        }));
    }
    fn refresh(&mut self, cx: &mut Cx) {
        if self.refreshing || self.busy {
            return;
        }
        let Some(owner) = self.view.client.clone() else {
            return;
        };
        self.refreshing = true;
        let route = self.view.route;
        let generation = self.auth.generation;
        let revision = self.view.revision;
        let depth = self.view.depth.clone();
        let expanded = self.view.expanded.clone();
        let depth_before = depth.clone();
        let previous = self.view.data.progress.clone();
        let page = self.view.product.waiting_page;
        let task = cx
            .background_executor()
            .spawn(async move { Data::load(owner, route, depth, expanded, previous, page) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                let Some(result) = app.auth.current(generation, result) else {
                    return;
                };
                app.refreshing = false;
                if (route != app.view.route
                    || app.busy
                    || revision != app.view.revision
                    || page != app.view.product.waiting_page
                    || app.view.depth != depth_before)
                    && !matches!(result, Err(Error::Ended))
                {
                    return;
                }
                match result {
                    Err(Error::Ended) => app.failure(Error::Ended),
                    Err(error) => {
                        app.poll_error = Some(error);
                        app.refresh_at = Instant::now() + Duration::from_secs(4);
                    }
                    Ok(data) => {
                        app.notify_requests(&data, window, cx);
                        let view = &mut app.view;
                        let more = data.progress.values().any(|p| p.more);
                        let active = data
                            .homes
                            .values()
                            .any(|h| h.thread.attempts.items.iter().any(Run::active))
                            || data
                                .details
                                .values()
                                .any(|d| d.thread.attempts.items.iter().any(Run::active));
                        app.refresh_at = Instant::now()
                            + Duration::from_millis(if more {
                                150
                            } else if active {
                                450
                            } else {
                                1200
                            });
                        // Polling an unchanged workspace must not wake a still window.
                        if app.poll_error.take().is_none()
                            && view.ready
                            && data == view.data
                            && data.index.approvals.is_empty()
                            && !data
                                .progress
                                .values()
                                .any(|p| p.approvals.iter().any(Approval::awaiting_response))
                        {
                            return;
                        }
                        if !view.ready && route == Route::default() {
                            if let Some(first) = data.index.departments.first() {
                                if !view.product.phone {
                                    view.route.department = Some(first.id);
                                }
                            } else {
                                view.route.page = Page::Welcome
                            }
                            app.refresh_at = Instant::now();
                        }
                        view.ready = true;
                        view.data = data;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn navigate(&mut self, route: Route) {
        if self.view.route != route {
            if self.view.history.len() >= 64 {
                self.view.history.remove(0);
            }
            self.view.history.push(self.view.route);
        }
        self.show(route);
    }
    fn show(&mut self, route: Route) {
        self.view.leave_chats(route);
        if self.view.route.page != route.page {
            self.view.product.waiting_page = 1;
            self.view.product.by_room = None;
            self.view.product.details = false;
        }
        if self.view.route.issue != route.issue || self.view.route.page != route.page {
            self.view.product.reset_issue(
                self.view.route.issue,
                route.issue,
                self.view.route.issue == route.issue
                    && matches!(route.page, Page::Activity | Page::Log),
            );
        }
        if self.view.route.issue != route.issue {
            self.view.data.comments = None;
            self.view.product.details = false;
        }
        if self.view.route.department != route.department || route.page != Page::Home {
            self.view.calls_task = None;
            self.view.calls_at = None;
            self.view.calls = None;
            self.view.calls_error = false;
            self.view.calls_unavailable = false;
            self.view.older_calls = false;
        }
        if self.view.route.department != route.department {
            self.view.product.reset_room();
        }
        if !matches!(route.page, Page::Edit | Page::Department) {
            self.view.settings.key = None;
        }
        self.view.route = route;
        #[cfg(feature = "specimen")]
        specimen::detail(self);
        self.view.pairing = None;
        self.view.pairing_flow = Default::default();
        self.error = None;
        self.notice = None;
        self.poll_error = None;
        self.refresh_at = Instant::now();
    }
    fn back(&mut self) {
        if self.view.product.details {
            self.view.product.details = false;
            return;
        }
        if let Some(route) = self.view.history.pop() {
            self.show(route);
        }
    }
    fn value(&self, key: &str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|input| input.read(cx).value(cx).to_string())
            .unwrap_or_default()
    }
    /// Go straight to the last workspace or the only one. Switch workspace
    /// returns to the chooser.
    fn enter(&mut self, session: Session, last: Option<Uuid>, cx: &mut Cx) {
        self.reset();
        self.auth.drafts.clear();
        self.server = session.server().into();
        self.auth.persist(Command::Server(self.server.clone()));
        let workspace = last.or(match &session.account().workspaces[..] {
            [only] => Some(only.id),
            _ => None,
        });
        self.auth.session = Some(session);
        if let Some(id) = workspace {
            self.open(id, cx);
        }
    }
    fn open(&mut self, id: Uuid, cx: &mut Cx) {
        let Some(session) = &self.auth.session else {
            return;
        };
        match session.open(id) {
            Ok(owner) => {
                self.reset();
                self.auth.persist(Command::Workspace(id));
                self.view.product.drafts = self.auth.drafts.remove(&id).unwrap_or_default();
                self.view.client = Some(owner);
                self.refresh(cx);
            }
            Err(error) => self.failure(error),
        }
    }
    fn resume(&mut self, cx: &mut Cx) {
        let Startup::Confirming(saved, workspace) = &self.auth.startup else {
            return;
        };
        let saved = saved.clone();
        let workspace = *workspace;
        self.task(
            cx,
            move || saved.resume(),
            move |app, session, _, cx| {
                app.auth.startup = Startup::Done;
                app.enter(session, workspace, cx);
            },
        );
    }
    fn login(&mut self, cx: &mut Cx) {
        if cfg!(feature = "specimen") {
            return;
        }
        if self.busy {
            return;
        }
        if !matches!(self.auth.startup, Startup::Done) || self.auth.session.is_some() {
            return;
        }
        self.auth.persist(Command::Clear);
        let server = self.value("server", cx);
        let user = self.value("user", cx);
        let password = self.value("password", cx);
        self.fields.remove("password");
        self.working = Some("login".into());
        self.task(
            cx,
            move || Session::login(&server, &user, &password),
            |app, session, _, cx| {
                app.auth.persist(Command::Save(session.saved()));
                app.enter(session, None, cx);
            },
        );
    }
    fn sign_out(&mut self, cx: &mut Cx) {
        let session = self.auth.session.take();
        let startup = std::mem::replace(&mut self.auth.startup, Startup::Done);
        self.auth.forget();
        self.reset_view();
        cx.background_executor()
            .spawn(async move {
                if let Some(session) = session {
                    let _ = session.logout();
                } else if let Startup::Confirming(saved, _) = startup {
                    let _ = saved.logout();
                }
            })
            .detach();
    }
    fn submit(&mut self, body: Value, cx: &mut Cx) {
        self.submit_action(body, None, cx)
    }
    fn submit_action(&mut self, body: Value, open_after_start: Option<Uuid>, cx: &mut Cx) {
        if self.busy {
            return;
        }
        let Some(owner) = self.view.client.clone() else {
            return;
        };
        let payload = body.to_string();
        let Ok(key) = self.view.action_key(&payload) else {
            self.error = Some(Error::Invalid);
            return;
        };
        let route = self.view.route;
        let sent = body.clone();
        self.task(
            cx,
            move || Ok(owner.action(key, &sent)),
            move |app, result, w, cx| {
                let receipt = match result {
                    Ok(receipt) => receipt,
                    Err(error) => {
                        if error.rejected() {
                            app.view.pending.remove(&payload);
                        }
                        app.view.sending = None;
                        app.failure(error);
                        return;
                    }
                };
                if let Some((id, stream, field, text)) = app.view.sending.take()
                    && let Some(message) = receipt.message_id
                {
                    if field.read(cx).value(cx) == text && !field.read(cx).is_composing(cx) {
                        field.update(cx, |f, cx| f.set_value("", w, cx));
                    }
                    app.view.sent_message(id, &stream, message, &text);
                }
                app.view.succeeded(&payload);
                if body.get("origin_message_id").is_some() {
                    if let Some(id) = receipt.issue_id {
                        app.submit_action(
                            json!({"action":"start_issue","issue_id":id}),
                            (app.view.route == route).then_some(id),
                            cx,
                        );
                    }
                    return;
                }
                if let Some(id) = open_after_start
                    && app.view.route == route
                {
                    app.navigate(Route {
                        department: Some(receipt.department_id),
                        issue: Some(id),
                        page: Page::Home,
                    });
                }
                if app.view.route == route
                    && matches!(
                        body["action"].as_str(),
                        Some("create_issue" | "create_department" | "save_department")
                    )
                {
                    app.fields.clear();
                    app.description = None;
                    let created = body["action"] == "create_issue";
                    let destination = Route {
                        department: Some(receipt.department_id),
                        issue: receipt.issue_id,
                        page: if created
                            && (route.page != Page::Home
                                || route.department != Some(receipt.department_id))
                        {
                            Page::Activity
                        } else {
                            Page::Home
                        },
                    };
                    if created {
                        app.navigate(destination);
                    } else {
                        app.show(destination);
                    }
                }
            },
        );
    }
    fn decide(&mut self, id: Uuid, allow: bool, cx: &mut Cx) {
        if self.busy
            || self
                .view
                .decisions
                .get(&id)
                .is_some_and(|old| *old != allow)
        {
            return;
        }
        if self.view.decisions.len() >= 32 && !self.view.decisions.contains_key(&id) {
            self.error = Some(Error::Invalid);
            return;
        }
        let Some(owner) = self.view.client.clone() else {
            return;
        };
        let Some(request) = self.view.data.approval(id).cloned() else {
            return;
        };
        self.view.decisions.insert(id, allow);
        self.task(
            cx,
            move || Ok(owner.decide(id, allow)),
            move |app, result, _, _| {
                let approval = match result {
                    Ok(a)
                        if a.run_id == request.run_id
                            && a.actor_id == request.actor_id
                            && a.department_id == request.department_id
                            && a.issue_id == request.issue_id
                            && a.kind == request.kind
                            && a.summary == request.summary
                            && a.expires_at == request.expires_at =>
                    {
                        a
                    }
                    Ok(_) => {
                        app.failure(Error::Invalid);
                        return;
                    }
                    Err(error) => {
                        if error.rejected() {
                            app.view.decisions.remove(&id);
                        }
                        if matches!(error, Error::Status(404 | 409)) {
                            app.request_unavailable();
                        } else {
                            app.failure(error);
                        }
                        return;
                    }
                };
                app.view.decisions.remove(&id);
                if app.view.receipts.len() >= 300 {
                    app.view
                        .receipts
                        .retain(|id, _| app.view.data.index.approvals.iter().any(|a| a.id == *id));
                }
                app.view.receipts.insert(id, approval.clone());
                for p in app.view.data.progress.values_mut() {
                    if let Some(item) = p.approvals.iter_mut().find(|a| a.id == id) {
                        *item = approval.clone();
                    }
                }
                app.view.data.index.approvals.retain(|a| a.id != id);
            },
        );
    }
    fn local(&mut self, operation: local::Operation, cx: &mut Cx) {
        if cfg!(feature = "specimen") {
            return;
        }
        self.task(
            cx,
            move || operation.run().map_err(|_| Error::Status(0)),
            |app, _, _, _| {
                app.notice = Some((
                    "Local command accepted. Check the machine list.",
                    "로컬 명령이 처리되었습니다. 기기 목록을 확인하세요.",
                ));
            },
        );
    }
}

// A missing GNOME schema, command or preference is not a request to reduce motion.
fn reduced_motion(enable_animations: Option<&[u8]>) -> bool {
    enable_animations.is_some_and(|value| value.trim_ascii() == b"false")
}

#[core::prelude::v1::test]
fn animation_default_needs_no_gnome_setting() {
    assert!(!reduced_motion(None));
    assert!(!reduced_motion(Some(b"")));
    assert!(!reduced_motion(Some(b"true\n")));
    assert!(reduced_motion(Some(b"false\n")));
}

fn main() {
    let worker = (!cfg!(any(test, feature = "specimen"))).then(storage::start);
    let shutdown = worker.as_ref().map(|(tx, _, _)| tx.clone());
    let (storage, handle) = worker.map(|(tx, rx, h)| ((tx, rx), h)).unzip();
    gpui_platform::application().run(move |cx| {
        charlotte_gpui::init(cx);
        product::bind_mentions(cx);
        akaito_desktop::tokens::install_fonts(cx);
        #[cfg(feature = "specimen")]
        if product::reference::run(cx) {
            return;
        }
        let setting = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "enable-animations"])
            .output()
            .ok()
            .filter(|out| out.status.success());
        cx.set_reduce_motion(reduced_motion(
            setting.as_ref().map(|out| out.stdout.as_slice()),
        ));
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1380.), px(880.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Akaito".into()),
                    ..Default::default()
                }),
                app_id: Some("Akaito".into()),
                // GPUI otherwise drops transitions below 30 fps in power-saver mode.
                low_power_frame_interval: None,
                ..Default::default()
            },
            move |window, cx| {
                let app = cx.new(|cx| Desktop::new(window, cx, storage));
                app.read(cx).theme().apply(cx);
                cx.new(|cx| Root::new(app, window, cx))
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    if let (Some(tx), Some(handle)) = (shutdown, handle) {
        let _ = tx.send(Command::Stop);
        let _ = handle.join();
    }
}

#[cfg(test)]
mod auth_tests {
    use super::{Auth, Command, Duration, Error, Saved, Startup, SystemTime, Uuid, json};
    use std::sync::mpsc;

    fn stored() -> Saved {
        serde_json::from_value(json!({
            "origin": "https://example.org",
            "value": "fixture",
            "expires": SystemTime::now() + Duration::from_secs(60)
        }))
        .unwrap()
    }

    #[test]
    fn startup_keeps_retry_and_sign_out_available_after_transient_errors() {
        let (tx, rx) = mpsc::channel();
        let mut auth = Auth::new(Some(tx));
        assert!(matches!(auth.startup, Startup::Loading));
        let workspace = Uuid::new_v4();
        auth.loaded(Some((stored(), Some(workspace))));
        for error in [Error::Offline, Error::Status(500), Error::Status(503)] {
            assert!(!auth.failure(error));
            assert!(matches!(auth.startup,Startup::Confirming(_, Some(id)) if id == workspace));
            assert!(rx.try_recv().is_err());
        }
        let generation = auth.generation;
        auth.forget();
        assert!(matches!(rx.try_recv(), Ok(Command::Clear)));
        auth.loaded(Some((stored(), Some(workspace))));
        assert!(matches!(auth.startup, Startup::Done));
        assert!(auth.current(generation, Ok(stored())).is_none());
        assert!(
            auth.current(generation, Err::<(), _>(Error::Ended))
                .is_none()
        );
    }

    #[test]
    fn ended_session_invalidates_pending_work_and_deletes_storage() {
        let (tx, rx) = mpsc::channel();
        let mut auth = Auth::new(Some(tx));
        auth.loaded(Some((stored(), None)));
        let generation = auth.generation;
        assert!(auth.failure(Error::Ended));
        assert!(auth.current(generation, Ok(stored())).is_none());
        assert!(matches!(rx.try_recv(), Ok(Command::Clear)));
        assert!(matches!(auth.startup, Startup::Done) && auth.session.is_none());
    }
}
