use akaito_desktop::local;
mod motion;
mod views;

use akaito_desktop::{Error, Index, Owner, Progress, Result, Session, model::*};
use gpui::{prelude::*, *};
use gpui_component::{
    Root, Theme, ThemeMode,
    input::{InputState, TextareaState},
};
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

#[derive(Default)]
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
    scroll: HashMap<Uuid, ScrollHandle>,
    drafts: HashMap<Uuid, Entity<TextareaState>>,
    pending: HashMap<String, Uuid>,
    decisions: HashMap<Uuid, bool>,
    pairing: Option<Pairing>,
    repository: Option<Uuid>,
    runtime: String,
    confirm: Option<Uuid>,
    mentions: Option<Uuid>,
    motion: motion::Motion,
}

struct Desktop {
    session: Option<Session>,
    view: WorkspaceView,
    fields: HashMap<&'static str, Entity<InputState>>,
    ko: bool,
    dark: bool,
    drawer: bool,
    menu: bool,
    busy: bool,
    refreshing: bool,
    generation: u64,
    refresh_at: Instant,
    error: Option<Error>,
    poll_error: Option<Error>,
    notice: Option<(&'static str, &'static str)>,
}

impl Desktop {
    fn new(window: &mut Window, cx: &mut Cx) -> Self {
        let ko = env::var("LANG").is_ok_and(|v| v.starts_with("ko"));
        gpui_component::set_locale(if ko { "ko" } else { "en" });
        let dark = ThemeMode::from(window.appearance()).is_dark();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                if this
                    .update_in(cx, |app, window, cx| {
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
        Self {
            session: None,
            view: WorkspaceView::default(),
            fields: HashMap::new(),
            ko,
            dark,
            drawer: false,
            menu: false,
            busy: false,
            refreshing: false,
            generation: 0,
            refresh_at: Instant::now(),
            error: None,
            poll_error: None,
            notice: None,
        }
    }
    fn reset(&mut self) {
        self.view = WorkspaceView::default();
        self.fields.clear();
        self.drawer = false;
        self.menu = false;
        self.busy = false;
        self.refreshing = false;
        self.generation += 1;
        self.error = None;
        self.poll_error = None;
        self.notice = None;
    }
    fn failure(&mut self, error: Error) {
        if error == Error::Ended {
            self.reset();
            self.session = None;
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
        let generation = self.generation;
        let task = cx.background_executor().spawn(async move { work() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, w, cx| {
                if app.generation != generation {
                    return;
                }
                app.busy = false;
                match result {
                    Ok(value) => apply(app, value, w, cx),
                    Err(error) => app.failure(error),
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
        let generation = self.generation;
        let depth = self.view.depth.clone();
        let expanded = self.view.expanded.clone();
        let previous = self.view.data.progress.clone();
        let task = cx
            .background_executor()
            .spawn(async move { Data::load(owner, route, depth, expanded, previous) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if generation != app.generation {
                    return;
                }
                app.refreshing = false;
                if route != app.view.route || app.busy {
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
                        app.poll_error = None;
                        if data
                            .index
                            .machines
                            .iter()
                            .any(|m| !view.data.index.machines.iter().any(|old| old.id == m.id))
                        {
                            view.pairing = None;
                        }
                        for (id, thread) in data
                            .home
                            .as_ref()
                            .map(|h| (h.department.id, &h.thread))
                            .into_iter()
                            .chain(data.detail.as_ref().map(|d| (d.issue.id, &d.thread)))
                        {
                            let scroll = view.scroll.entry(id).or_default();
                            if scroll.max_offset().y + scroll.offset().y <= px(3.) {
                                scroll.scroll_to_bottom();
                            }
                            view.motion.arrivals(id, thread, &data.progress);
                        }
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
        self.view.pairing = None;
        self.view.confirm = None;
        self.view.mentions = None;
        self.menu = false;
        self.drawer = false;
        self.error = None;
        self.notice = None;
        self.poll_error = None;
        self.refresh_at = Instant::now();
    }
    fn back(&mut self) {
        if self.menu {
            self.menu = false;
        } else if self.drawer {
            self.drawer = false;
        } else if self.view.confirm.is_some() {
            self.view.confirm = None;
        } else if let Some(route) = self.view.history.pop() {
            self.show(route);
        }
    }
    fn value(&self, key: &str, cx: &App) -> String {
        self.fields
            .get(key)
            .map(|input| input.read(cx).value().to_string())
            .unwrap_or_default()
    }
    fn login(&mut self, cx: &mut Cx) {
        if self.busy {
            return;
        }
        let server = self.value("server", cx);
        let user = self.value("user", cx);
        let password = self.value("password", cx);
        self.fields.remove("password");
        self.task(
            cx,
            move || Session::login(&server, &user, &password),
            |app, session, _, _| {
                app.reset();
                app.session = Some(session);
            },
        );
    }
    fn sign_out(&mut self, cx: &mut Cx) {
        let session = self.session.take();
        self.reset();
        if let Some(session) = session {
            self.task(cx, move || session.logout(), |_, _, _, _| {});
        }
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
            move |app, receipt, window, cx| {
                app.view.pending.remove(&payload);
                if let Some(text) = body["body"].as_str()
                    && matches!(body["action"].as_str(), Some("chat" | "comment"))
                    && let Some(input) = app
                        .view
                        .drafts
                        .get(&receipt.issue_id.unwrap_or(receipt.department_id))
                    && input.read(cx).value().as_ref() == text
                {
                    input.update(cx, |field, cx| field.set_value("", window, cx));
                }
                if app.view.route == route
                    && matches!(
                        body["action"].as_str(),
                        Some("create_issue" | "create_department" | "update_department")
                    )
                {
                    app.fields.clear();
                    app.show(Route {
                        department: Some(receipt.department_id),
                        issue: receipt.issue_id,
                        page: Page::Home,
                    });
                }
            },
        );
    }
    fn send(&mut self, id: Uuid, issue: bool, cx: &mut Cx) {
        let text = self.view.drafts[&id].read(cx).value().to_string();
        if text.trim().is_empty() {
            return;
        }
        self.submit(
            if issue {
                json!({"action":"comment","issue_id":id,"body":text})
            } else {
                json!({"action":"chat","department_id":id,"body":text})
            },
            cx,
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
    gpui_platform::application().run(|cx| {
        gpui_component::init(cx);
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
            |window, cx| {
                Theme::change(window.appearance(), Some(window), cx);
                let app = cx.new(|cx| Desktop::new(window, cx));
                cx.new(|cx| Root::new(app, window, cx))
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
