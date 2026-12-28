use akaito_desktop::{
    local,
    storage::{self, Command, Saved},
};
use std::sync::mpsc::{Receiver, Sender};
mod logo;
mod motion;
#[cfg(feature = "specimen")]
mod specimen;
mod views;

use akaito_desktop::{Error, Index, Owner, Progress, Result, Session, model::*};
use charlotte_gpui::{
    InputState, OverlayHost, OverlayStack, Root, TextareaState, Theme, labs::ChatScrollHandle,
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
    Board,
    Machines,
    Inbox,
    All,
    NewIssue,
    Department,
    Edit,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Route {
    department: Option<Uuid>,
    issue: Option<Uuid>,
    page: Page,
}

#[derive(Default, PartialEq)]
struct Data {
    index: Index,
    home: Option<Home>,
    detail: Option<Detail>,
    progress: HashMap<Uuid, Progress>,
}

impl Data {
    fn load(
        owner: Owner,
        route: Route,
        depth: HashMap<Uuid, u8>,
        expanded: HashSet<Uuid>,
        mut previous: HashMap<Uuid, Progress>,
    ) -> Result<Self> {
        let index = owner.index()?;
        let mut home = match route.department {
            Some(dep) if matches!(route.page, Page::Home | Page::Board) => Some(owner.home(dep)?),
            _ => None,
        };
        let mut detail = match (route.department, route.issue) {
            (Some(dep), Some(issue)) => Some(owner.detail(dep, issue)?),
            _ => None,
        };
        let mut progress = HashMap::new();
        for (id, issue, thread) in home
            .as_mut()
            .map(|h| (h.department.id, false, &mut h.thread))
            .into_iter()
            .chain(detail.as_mut().map(|d| (d.issue.id, true, &mut d.thread)))
        {
            for _ in 0..*depth.get(&id).unwrap_or(&0) {
                if !has_older(thread) {
                    break;
                }
                owner.older(id, issue, thread)?;
            }
            for (n, run) in thread.attempts.items.iter().rev().enumerate() {
                if n == 0 || run.active() || expanded.contains(&run.id) {
                    progress.insert(
                        run.id,
                        owner.progress(run.id, previous.remove(&run.id).unwrap_or_default())?,
                    );
                }
            }
        }
        Ok(Self {
            index,
            home,
            detail,
            progress,
        })
    }
}

fn has_older(t: &Thread) -> bool {
    t.messages.next_before.is_some()
        || t.attempts.next_before.is_some()
        || t.activity.next_before.is_some()
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Default)]
struct WorkspaceView {
    client: Option<Owner>,
    route: Route,
    history: Vec<Route>,
    data: Data,
    ready: bool,
    expanded: HashSet<Uuid>,
    depth: HashMap<Uuid, u8>,
    sending: Option<(Uuid, SharedString)>,
    drafts: HashMap<Uuid, Entity<TextareaState>>,
    scrolls: HashMap<Uuid, ChatScrollHandle>,
    pending: HashMap<String, Uuid>,
    decisions: HashMap<Uuid, bool>,
    pairing: Option<Pairing>,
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
    drawer: bool,
    busy: bool,
    refreshing: bool,
    refresh_at: Instant,
    error: Option<Error>,
    poll_error: Option<Error>,
    notice: Option<(&'static str, &'static str)>,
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
                    .update_in(cx, |app, window, cx| {
                        if let Some(events) = &events {
                            app.storage_events(events, cx);
                        }
                        if app.auth.session.as_ref().is_some_and(Session::expired)
                            || matches!(&app.auth.startup, Startup::Confirming(saved, _) if saved.expired()) {
                            app.failure(Error::Ended);
                            cx.notify();
                        }
                        if app
                            .view
                            .pairing
                            .as_ref()
                            .is_some_and(|p| p.expires_at <= now())
                        {
                            app.view.pairing = None;
                            cx.notify();
                        }
                        if window.is_window_active() && app.refresh_at <= Instant::now() {
                            app.refresh(cx);
                        }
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
            drawer: false,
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
        self.auth.generation += 1;
        self.reset_view();
    }
    fn reset_view(&mut self) {
        self.view = WorkspaceView::default();
        self.fields.clear();
        self.description = None;
        self.working = None;
        self.drawer = false;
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
                match result {
                    Ok(value) => {
                        app.view.sending = None;
                        apply(app, value, w, cx)
                    }
                    Err(error) => {
                        app.restore_draft(w, cx);
                        app.failure(error)
                    }
                }
                app.refresh_at = Instant::now();
                cx.notify();
            });
        })
        .detach();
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
        let depth = self.view.depth.clone();
        let expanded = self.view.expanded.clone();
        let previous = self.view.data.progress.clone();
        let task = cx
            .background_executor()
            .spawn(async move { Data::load(owner, route, depth, expanded, previous) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                let Some(result) = app.auth.current(generation, result) else {
                    return;
                };
                app.refreshing = false;
                if (route != app.view.route || app.busy) && !matches!(result, Err(Error::Ended)) {
                    return;
                }
                match result {
                    Err(Error::Ended) => app.failure(Error::Ended),
                    Err(error) => {
                        app.poll_error = Some(error);
                        app.refresh_at = Instant::now() + Duration::from_secs(4);
                    }
                    Ok(data) => {
                        let view = &mut app.view;
                        let active =
                            data.progress.values().any(|p| p.more)
                                || data.home.as_ref().is_some_and(|h| {
                                    h.thread.attempts.items.iter().any(Run::active)
                                })
                                || data.detail.as_ref().is_some_and(|d| {
                                    d.thread.attempts.items.iter().any(Run::active)
                                });
                        app.refresh_at =
                            Instant::now() + Duration::from_millis(if active { 450 } else { 1100 });
                        // Polling an unchanged workspace must not wake a still window.
                        if app.poll_error.take().is_none() && view.ready && data == view.data {
                            return;
                        }
                        if data
                            .index
                            .machines
                            .iter()
                            .any(|m| !view.data.index.machines.iter().any(|old| old.id == m.id))
                        {
                            view.pairing = None;
                        }
                        view.motion.approvals(&view.data.progress, &data.progress);
                        if !view.ready && route == Route::default() {
                            if let Some(first) = data.index.departments.first() {
                                view.route.department = Some(first.id);
                            } else {
                                view.route.page = Page::Machines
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
        if self.view.route.issue != route.issue {
            self.view.data.detail = None;
        }
        if self.view.route.department != route.department {
            self.view.data.home = None;
        }
        self.view
            .motion
            .navigate(self.view.route.issue, route.issue);
        self.view.route = route;
        #[cfg(feature = "specimen")]
        specimen::detail(self);
        self.view.pairing = None;
        self.drawer = false;
        self.error = None;
        self.notice = None;
        self.poll_error = None;
        self.refresh_at = Instant::now();
    }
    fn back(&mut self) {
        if self.drawer {
            self.drawer = false;
        } else if let Some(route) = self.view.history.pop() {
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
        if self.busy {
            return;
        }
        let Some(owner) = self.view.client.clone() else {
            return;
        };
        let payload = body.to_string();
        if self.view.pending.len() >= 32 && !self.view.pending.contains_key(&payload) {
            self.error = Some(Error::Invalid);
            return;
        }
        let key = *self
            .view
            .pending
            .entry(payload.clone())
            .or_insert_with(Uuid::new_v4);
        let route = self.view.route;
        let sent = body.clone();
        self.task(
            cx,
            move || owner.action(key, &sent),
            move |app, receipt, _, _| {
                app.view.pending.remove(&payload);
                if app.view.route == route
                    && matches!(
                        body["action"].as_str(),
                        Some("create_issue" | "create_department" | "update_department")
                    )
                {
                    app.fields.clear();
                    app.description = None;
                    app.show(Route {
                        department: Some(receipt.department_id),
                        issue: receipt.issue_id,
                        page: Page::Home,
                    });
                }
            },
        );
    }
    fn send(&mut self, id: Uuid, issue: bool, text: SharedString, w: &mut Window, cx: &mut Cx) {
        #[cfg(feature = "specimen")]
        if self.view.client.is_none() {
            specimen::send(self, issue, &text);
            cx.notify();
            return;
        }
        self.view.sending = Some((id, text.clone()));
        self.submit(
            if issue {
                json!({"action":"comment","issue_id":id,"body":text.as_ref()})
            } else {
                json!({"action":"chat","department_id":id,"body":text.as_ref()})
            },
            cx,
        );
        if !self.busy {
            self.restore_draft(w, cx);
        }
        cx.notify();
    }
    fn restore_draft(&mut self, w: &mut Window, cx: &mut Cx) {
        if let Some((id, text)) = self.view.sending.take()
            && let Some(draft) = self.view.drafts.get(&id)
        {
            draft.update(cx, |field, cx| {
                let next = field.value(cx);
                let value = if next.is_empty() {
                    text
                } else {
                    format!("{text}\n{next}").into()
                };
                field.set_value(value, w, cx);
            });
        }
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
        self.view.decisions.insert(id, allow);
        self.task(
            cx,
            move || owner.decide(id, allow),
            move |app, approval, _, _| {
                app.view.decisions.remove(&id);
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

fn main() {
    let worker = (!cfg!(any(test, feature = "specimen"))).then(storage::start);
    let shutdown = worker.as_ref().map(|(tx, _, _)| tx.clone());
    let (storage, handle) = worker.map(|(tx, rx, h)| ((tx, rx), h)).unzip();
    gpui_platform::application().run(move |cx| {
        charlotte_gpui::init(cx);
        let reduced = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "enable-animations"])
            .output()
            .is_ok_and(|out| out.stdout.starts_with(b"false"));
        cx.set_reduce_motion(reduced);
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
