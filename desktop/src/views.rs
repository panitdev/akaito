mod machines;
mod threads;

use super::*;
use charlotte_gpui::{
    AlertDialog, Button, ButtonSize, ButtonVariant, DropdownMenu, Select, labs::*,
};
use charlotte_gpui::{Input, LabelKey, TextEvent};
use std::panic::Location;

fn col() -> Div {
    div().flex().flex_col().min_w_0()
}
fn row() -> Div {
    div().flex().items_center().min_w_0().gap(px(8.))
}
fn space() -> Div {
    div().flex_1()
}
fn title(text: impl Into<String>) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(15.))
        .truncate()
        .child(text.into())
}
fn clip(text: impl Into<String>) -> Div {
    div().min_w_0().truncate().child(text.into())
}
fn column() -> Div {
    col()
        .w_full()
        .max_w(px(740.))
        .mx_auto()
        .py(px(24.))
        .px(px(20.))
        .gap(px(16.))
        .flex_shrink_0()
}
fn scroll(id: &'static str) -> Stateful<Div> {
    col()
        .id(id)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .overflow_x_hidden()
}
fn pane() -> Div {
    col().flex_1().h_full().overflow_hidden()
}
fn tint(id: Uuid) -> Rgba {
    rgb([0x4564b4, 0x067a68, 0x59679b, 0x784ead, 0x367197][id.as_bytes()[15] as usize % 5])
}

#[derive(Clone, Copy)]
struct Colors {
    bg: Rgba,
    ink: Rgba,
    sub: Rgba,
    muted: Rgba,
    line: Rgba,
    side: Rgba,
    card: Rgba,
    action: Rgba,
    attention: Rgba,
    thread: Rgba,
    done: Rgba,
}
impl Colors {
    fn new(dark: bool) -> Self {
        let pick = |a, b| rgb(if dark { b } else { a });
        Self {
            bg: pick(0xfefdfd, 0x151112),
            ink: pick(0x1e1717, 0xf2eeee),
            sub: pick(0x6d6262, 0xb2a8a8),
            muted: pick(0xf5f2f2, 0x292323),
            line: pick(0xe7e1e1, 0x393031),
            side: pick(0xfaf6f6, 0x0f0b0c),
            card: pick(0xffffff, 0x201a1b),
            action: pick(0x261d1d, 0xeee9e9),
            attention: pick(0x925700, 0xf4c65d),
            thread: pick(0xe12635, 0xfa686e),
            done: pick(0x087545, 0x66cb93),
        }
    }
}
impl Desktop {
    pub(super) fn theme(&self) -> Theme {
        let c = self.c();
        let base = if self.dark {
            Theme::dark()
        } else {
            Theme::light()
        };
        base.customize(|t| {
            t.background = c.bg.into();
            t.foreground = c.ink.into();
            t.primary = c.action.into();
            t.primary_foreground = c.bg.into();
            t.card = c.card.into();
            t.card_foreground = c.ink.into();
            t.border = c.line.into();
            t.muted = c.muted.into();
            t.muted_foreground = c.sub.into();
            t.sidebar = c.side.into();
            t.sidebar_accent = c.line.into();
            t.sidebar_border = c.line.into();
        })
    }
    fn c(&self) -> Colors {
        Colors::new(self.dark)
    }
    fn tr(&self, en: &'static str, ko: &'static str) -> &'static str {
        if self.ko { ko } else { en }
    }
    fn small(&self, text: impl Into<String>) -> Div {
        div()
            .text_size(px(13.))
            .text_color(self.c().sub)
            .child(text.into())
    }
    fn bar(&self) -> Div {
        row()
            .w_full()
            .flex_shrink_0()
            .h(px(56.))
            .px(px(16.))
            .border_b_1()
            .border_color(self.c().line)
    }
    fn box_card(&self) -> Div {
        col()
            .gap(px(8.))
            .p(px(14.))
            .rounded(px(14.))
            .border_1()
            .bg(self.c().card)
            .border_color(self.c().line)
            .flex_shrink_0()
    }
    fn hit(
        &self,
        view: Div,
        id: String,
        cx: &Cx,
        click: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Cx) + 'static,
    ) -> Stateful<Div> {
        let c = self.c();
        let m = &self.view.motion;
        let hover = m.toggle(
            &format!("hover-{id}"),
            m.hover.as_ref() == Some(&id),
            90.,
            false,
        );
        let press = m.toggle(
            &format!("press-{id}"),
            m.pressed.as_ref() == Some(&id),
            90.,
            false,
        );
        let key = id.clone();
        let down = id.clone();
        view.id(SharedString::from(id))
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .when(hover > 0., |d| {
                d.border_color(c.line.blend(c.ink.opacity(0.22 * hover)))
            })
            .opacity(1. - 0.25 * press)
            .focus_visible(move |s| s.border_2().border_color(c.ink))
            .on_hover(cx.listener(move |app, on, _, cx| {
                let m = &mut app.view.motion;
                if *on {
                    m.hover = Some(key.clone())
                } else {
                    if m.hover.as_ref() == Some(&key) {
                        m.hover = None;
                    }
                    if m.pressed.as_ref() == Some(&key) {
                        m.pressed = None;
                    }
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, _, cx| {
                    app.view.motion.pressed = Some(down.clone());
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |app, event, w, cx| {
                app.view.motion.pressed = None;
                click(app, event, w, cx);
                cx.stop_propagation();
                cx.notify();
            }))
    }
    #[track_caller]
    fn button(
        &self,
        label: impl Into<String>,
        cx: &Cx,
        click: impl Fn(&mut Self, &mut Window, &mut Cx) + 'static,
    ) -> Button {
        self.keyed_button(Location::caller().to_string(), label, cx, click)
    }
    fn keyed_button(
        &self,
        key: String,
        label: impl Into<String>,
        cx: &Cx,
        click: impl Fn(&mut Self, &mut Window, &mut Cx) + 'static,
    ) -> Button {
        Button::new(SharedString::from(key.clone()))
            .theme(self.theme())
            .size(ButtonSize::Sm)
            .variant(ButtonVariant::Outline)
            .label(label.into())
            .loading(self.busy && self.working.as_ref() == Some(&key))
            .on_click(cx.listener(move |a, _, w, cx| {
                let busy = a.busy;
                click(a, w, cx);
                if !busy && a.busy {
                    a.working = Some(key.clone());
                }
                cx.notify();
            }))
    }
    fn primary(&self, button: Button) -> Button {
        button.variant(ButtonVariant::Default)
    }
    fn field(
        &mut self,
        key: &'static str,
        label: &'static str,
        initial: &str,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let theme = self.theme();
        let password = key == "password";
        let field = self.fields.entry(key).or_insert_with(|| {
            let input = cx.new(|cx| {
                InputState::builder()
                    .masked(password)
                    .default_value(initial.to_owned())
                    .build(w, cx)
            });
            if password {
                cx.subscribe(&input, |app, _, event: &TextEvent, cx| {
                    if matches!(event, TextEvent::Submit(_)) && app.auth.session.is_none() {
                        app.login(cx);
                        cx.notify();
                    }
                })
                .detach();
            }
            input
        });
        col().child(
            Input::new(key, field)
                .label(label)
                .theme(theme)
                .disabled(password && self.busy),
        )
    }
    fn action(
        cx: &Cx,
        f: impl Fn(&mut Self, &mut Window, &mut Cx) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let handle = cx.listener(move |app, _: &(), w, cx| {
            f(app, w, cx);
            cx.notify();
        });
        move |w, cx| handle(&(), w, cx)
    }
    fn message(&self, error: Error) -> &'static str {
        match error {
            Error::Origin => self.tr(
                "Use a bare HTTPS origin or HTTP on localhost.",
                "HTTPS 서버 주소 또는 localhost의 HTTP 주소를 입력하세요.",
            ),
            Error::Offline => self.tr(
                "Offline. Check the server and your connection.",
                "오프라인입니다. 서버와 연결을 확인하세요.",
            ),
            Error::Ended => self.tr(
                "Session ended. Sign in again.",
                "세션이 종료되었습니다. 다시 로그인하세요.",
            ),
            Error::Invalid => self.tr(
                "Invalid response or too many pending changes.",
                "응답이 잘못되었거나 대기 중인 변경이 너무 많습니다.",
            ),
            Error::Status(0) => self.tr(
                "Local command failed. Check the CLI, pairing and paths.",
                "로컬 명령에 실패했습니다. CLI와 연결, 경로를 확인하세요.",
            ),
            Error::Status(401 | 400) if self.auth.session.is_none() => self.tr(
                "Check your username and password.",
                "사용자 이름과 비밀번호를 확인하세요.",
            ),
            Error::Status(404) => self.tr(
                "Item unavailable. Check the machine and repository.",
                "항목을 찾을 수 없습니다. 기기와 저장소를 확인하세요.",
            ),
            Error::Status(409) => self.tr(
                "The request conflicts with current data. Check and try again.",
                "현재 데이터와 충돌합니다. 확인 후 다시 시도하세요.",
            ),
            Error::Status(422) => self.tr(
                "Check the fields and try again.",
                "입력값을 확인하고 다시 시도하세요.",
            ),
            _ => self.tr(
                "Request failed. Check the server and try again.",
                "요청에 실패했습니다. 서버 확인 후 다시 시도하세요.",
            ),
        }
    }
    pub(super) fn set_language(ko: bool, cx: &mut App) {
        gpui_component::set_locale(if ko { "ko" } else { "en" });
        charlotte_gpui::set_labels(cx, move |key| {
            if !ko {
                return None;
            }
            Some(
                match key {
                    LabelKey::Menu => "메뉴",
                    LabelKey::Select => "선택",
                    LabelKey::Close => "닫기",
                    LabelKey::Cancel => "취소",
                    LabelKey::SortedAscending => "오름차순 정렬",
                    LabelKey::SortedDescending => "내림차순 정렬",
                    LabelKey::Unsorted => "정렬 안 됨",
                    LabelKey::Loading => "불러오는 중",
                    LabelKey::EmptyTable => "표시할 항목이 없습니다",
                    LabelKey::Back => "뒤로",
                    LabelKey::ExpandSidebar => "사이드바 펼치기",
                    LabelKey::CollapseSidebar => "사이드바 접기",
                    LabelKey::Collapse => "접기",
                    LabelKey::Pending => "대기 중",
                    LabelKey::Running => "실행 중",
                    LabelKey::Success => "성공",
                    LabelKey::Error => "오류",
                    LabelKey::Thinking => "생각 중",
                    LabelKey::Responding => "응답 중",
                    LabelKey::Stop => "중지",
                    LabelKey::Send => "보내기",
                    LabelKey::Message => "에이전트에게 메시지 보내기",
                    LabelKey::JumpToLatest => "최신 메시지로 이동",
                    LabelKey::NewReplies(n) => return Some(format!("새 답변 {n}개").into()),
                    _ => return None,
                }
                .into(),
            )
        });
    }
    fn preferences(&self, label: &str, cx: &Cx) -> DropdownMenu {
        DropdownMenu::new("workspace", self.stack.clone())
            .theme(self.theme())
            .label(label.to_string())
            .item(
                self.tr("한국어", "English"),
                Self::action(cx, |a, _, cx| {
                    a.ko = !a.ko;
                    Self::set_language(a.ko, cx);
                    // Placeholders are set at construction. Keep any draft in progress.
                    a.view.drafts.retain(|_, draft| {
                        let field = draft.read(cx);
                        field.is_composing(cx) || !field.value(cx).is_empty()
                    });
                }),
            )
            .item(
                if self.dark {
                    self.tr("Light", "밝게")
                } else {
                    self.tr("Dark", "어둡게")
                },
                Self::action(cx, |a, _, cx| {
                    a.dark = !a.dark;
                    a.theme().apply(cx);
                }),
            )
            .item(
                if cx.reduce_motion() {
                    self.tr("Enable motion", "동작 켜기")
                } else {
                    self.tr("Reduce motion", "동작 줄이기")
                },
                Self::action(cx, |_, _, cx| {
                    let reduced = !cx.reduce_motion();
                    cx.set_reduce_motion(reduced)
                }),
            )
    }
    fn loading(&self) -> Div {
        pane()
            .items_center()
            .justify_center()
            .child(self.small(self.tr("Loading…", "불러오는 중…")))
    }
    fn account(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let mut form = col()
            .w_full()
            .max_w(px(410.))
            .p(px(24.))
            .gap(px(18.))
            .my_auto()
            .mx_auto()
            .flex_shrink_0()
            .child(title("Akaito").text_size(px(23.)));
        if let Some(session) = self.auth.session.clone() {
            form = form.child(title(format!(
                "{} · {}",
                session.account().name,
                self.tr("Workspaces", "워크스페이스")
            )));
            for workspace in &session.account().workspaces {
                let id = workspace.id;
                form = form.child(self.keyed_button(
                    id.to_string(),
                    workspace.name.clone(),
                    cx,
                    move |a, _, cx| {
                        if let Ok(owner) = a.auth.session.as_ref().unwrap().open(id) {
                            a.reset();
                            a.auth.persist(Command::Workspace(id));
                            a.view.client = Some(owner);
                            a.refresh(cx);
                        }
                    },
                ));
            }
            form = form
                .child(self.field(
                    "workspace",
                    self.tr("Workspace name", "워크스페이스 이름"),
                    "",
                    w,
                    cx,
                ))
                .child(self.button(
                    self.tr("Create workspace", "워크스페이스 만들기"),
                    cx,
                    move |a, _, cx| {
                        let name = a.value("workspace", cx);
                        let session = session.clone();
                        a.task(
                            cx,
                            move || session.create(&name),
                            |a, session, _, _| {
                                a.fields.clear();
                                a.auth.session = Some(session);
                            },
                        );
                    },
                ))
                .child(
                    self.button(self.tr("Sign out", "로그아웃"), cx, |a, _, cx| {
                        a.sign_out(cx)
                    }),
                );
        } else {
            form = form
                .child(self.field(
                    "server",
                    self.tr("Server", "서버"),
                    "http://localhost:3210",
                    w,
                    cx,
                ))
                .child(self.field("user", self.tr("Username", "사용자 이름"), "", w, cx))
                .child(self.field("password", self.tr("Password", "비밀번호"), "", w, cx))
                .child(self.primary(self.keyed_button(
                    "login".into(),
                    self.tr("Sign in", "로그인"),
                    cx,
                    |a, _, cx| a.login(cx),
                )));
        }
        pane().child(
            scroll("entry")
                .child(form.child(self.preferences(self.tr("Preferences", "환경 설정"), cx))),
        )
    }
    fn navigation(&self, cx: &Cx) -> Div {
        let c = self.c();
        let view = &self.view;
        let ws = view
            .client
            .as_ref()
            .map_or("Specimen", |o| o.workspace().name.as_str());
        let menu = self
            .preferences(ws, cx)
            .item(
                self.tr("Switch workspace", "워크스페이스 전환"),
                Self::action(cx, |a, _, _| a.reset()),
            )
            .item(
                self.tr("Sign out", "로그아웃"),
                Self::action(cx, |a, _, cx| a.sign_out(cx)),
            );
        let count = view.data.index.approvals.len()
            + view
                .data
                .index
                .issues
                .iter()
                .filter(|i| i.status == "in_review")
                .count();
        let pages = [
            ("inbox", Page::Inbox, self.tr("Needs you", "확인 필요")),
            ("all", Page::All, self.tr("All issues", "전체 이슈")),
            ("machines", Page::Machines, self.tr("Machines", "기기")),
        ];
        let main = SidebarSection::new(
            "pages",
            pages
                .map(|(key, page, label)| {
                    let mut item = SidebarItem::new(key, label).active(view.route.page == page);
                    if page == Page::Inbox && count > 0 {
                        item.badge = Some(
                            self.small(count.to_string())
                                .text_color(c.attention)
                                .into_any_element(),
                        );
                    }
                    item
                })
                .into(),
        );
        let mut departments = SidebarSection::new(
            "departments",
            view.data
                .index
                .departments
                .iter()
                .map(|d| {
                    let mut item = SidebarItem::new(d.id.to_string(), d.name.clone())
                        .icon(self.mark(&d.coordinator))
                        .active(view.route.department == Some(d.id));
                    if d.active_runs > 0 {
                        item.badge = Some(
                            row()
                                .child(self.status_icon("running"))
                                .child(self.small(d.active_runs.to_string()))
                                .into_any_element(),
                        );
                    }
                    item
                })
                .collect(),
        );
        departments.label = Some(self.tr("Departments", "부서").into());
        let nav = Sidebar::new("sidebar", vec![main, departments])
            .width(247.)
            .collapsible(false)
            .theme(self.theme())
            .on_select(cx.listener(move |a, key: &SharedString, _, cx| {
                let mut route = Route::default();
                if let Some((_, page, _)) = pages.iter().find(|p| p.0 == key.as_ref()) {
                    route.page = *page;
                } else {
                    route.department = Uuid::parse_str(key).ok();
                }
                a.navigate(route);
                cx.notify();
            }))
            .new_action(
                self.tr("New department", "새 부서"),
                cx.listener(|a, _, _, cx| {
                    a.edit(false);
                    cx.notify();
                }),
            );
        col()
            .h_full()
            .bg(c.side)
            .border_r_1()
            .border_color(c.line)
            .child(self.bar().child(menu))
            .child(pane().child(nav))
    }
    fn workspace(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let width = f32::from(w.viewport_size().width);
        let narrow = width <= 820.;
        let expanded = !narrow || self.drawer;
        let side = self.view.motion.toggle("sidebar", expanded, 240., !narrow);
        let mut root = row().size_full().gap_0().overflow_hidden().relative();
        if side > 0. && !narrow {
            root = root.child(
                self.navigation(cx)
                    .w(px(248. * side))
                    .overflow_hidden()
                    .flex_shrink_0(),
            )
        }
        let r = self.view.route;

        let body = if !self.view.ready {
            self.loading()
        } else {
            match r.page {
                Page::Machines => self.machines(w, cx),
                Page::NewIssue | Page::Edit | Page::Department => self.form(w, cx),
                Page::All | Page::Inbox => self.board(true, cx),
                Page::Home | Page::Board => {
                    let p = self.view.motion.position;
                    let available = width - if narrow { 0. } else { 248. * side };
                    let wide = width > 1180.;
                    let closed = if narrow {
                        available
                    } else if wide {
                        340.
                    } else {
                        290.
                    };
                    let open = if wide { available * 0.6 } else { available };
                    let mut split = row().gap_0().size_full().overflow_hidden();
                    if !narrow || (r.page == Page::Home && r.issue.is_none()) {
                        split = split.child(self.chat(w, cx));
                    }
                    if !narrow || r.page == Page::Board || r.issue.is_some() {
                        let content = if r.issue.is_some() {
                            self.issue(w, cx)
                        } else {
                            self.board(false, cx)
                        };
                        split = split.child(
                            content
                                .border_l_1()
                                .border_color(self.c().line)
                                .flex_none()
                                .w(px(closed + (open - closed) * p)),
                        );
                    }
                    split
                }
            }
        };
        let mut main = pane();
        if narrow {
            main = main.child(
                row()
                    .px_2()
                    .py_1()
                    .child(self.button("☰", cx, |a, _, _| a.drawer = true))
                    .child(title(
                        self.view
                            .client
                            .as_ref()
                            .map_or("Specimen", |o| o.workspace().name.as_str()),
                    ))
                    .child(space())
                    .when(r.department.is_some() && r.issue.is_none(), |v| {
                        v.child(self.button(
                            if r.page == Page::Board {
                                self.tr("Chat", "대화")
                            } else {
                                self.tr("Issues", "이슈")
                            },
                            cx,
                            |a, _, _| {
                                a.navigate(Route {
                                    page: if a.view.route.page == Page::Board {
                                        Page::Home
                                    } else {
                                        Page::Board
                                    },
                                    ..a.view.route
                                })
                            },
                        ))
                    }),
            );
        }
        root = root.child(main.child(body));
        let m = &self.view.motion;
        if m.moving
            && let Some(id) = &m.card
            && let Some(issue) = self.view.data.index.issues.iter().find(|i| i.id == *id)
        {
            let t = m.position;
            let available = if narrow { width } else { width - 248. };
            let panel = if width > 1180. {
                available * 0.6
            } else {
                available
            };
            let x = width - panel + 1. + ((panel - 1. - 740.) * 0.5).max(0.) + 20.;
            let y = if narrow { 120. } else { 80. };
            root = root.child(
                self.headline(issue, t)
                    .absolute()
                    .left(px(m.card_x + (x - m.card_x) * t))
                    .top(px(m.card_y + (y - m.card_y) * t))
                    .w(px((panel - 41.).min(700.))),
            );
        }
        if narrow && side > 0. {
            root = root
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(gpui::black().opacity(0.25 * side))
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|a, _, _, cx| {
                                a.drawer = false;
                                cx.notify()
                            }),
                        ),
                )
                .child(
                    self.navigation(cx)
                        .absolute()
                        .left(px((side - 1.) * 248.))
                        .w(px(248.))
                        .occlude(),
                );
        }
        root
    }
}
impl Render for Desktop {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        self.view.motion.reduced = cx.reduce_motion();
        self.view.motion.repaint.set(false);
        self.view.motion.advance(Instant::now());
        let c = self.c();
        let mut root = col()
            .size_full()
            .bg(c.bg)
            .text_color(c.ink)
            .text_size(px(14.))
            .line_height(px(21.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|a, e: &KeyDownEvent, w, cx| {
                #[cfg(feature = "specimen")]
                if specimen::key(a, &e.keystroke.key, w, cx) {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                match e.keystroke.key.as_str() {
                    "escape" => a.back(),
                    "tab" => {
                        if e.keystroke.modifiers.shift {
                            w.focus_prev(cx)
                        } else {
                            w.focus_next(cx)
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }));
        let retry = matches!(self.auth.startup, Startup::Confirming(..)) && !self.busy;
        let error = if retry {
            None
        } else {
            self.error.or(self.poll_error)
        };
        if self.storage_warning {
            let message = self.tr(
                "Can’t save your sign-in securely. You’ll be signed out when you close Akaito.",
                "로그인 정보를 안전하게 저장할 수 없습니다. Akaito를 닫으면 로그아웃됩니다.",
            );
            root = root.child(
                row()
                    .px_3()
                    .py_1()
                    .bg(c.muted)
                    .child(message)
                    .child(space())
                    .child(self.button("×", cx, |a, _, _| a.storage_warning = false)),
            );
        }
        if error.is_some() || self.notice.is_some() || self.view.data.index.partial {
            let text = if let Some(e) = error {
                format!("⚠  {}", self.message(e))
            } else if let Some((en, ko)) = self.notice {
                self.tr(en, ko).into()
            } else {
                self.tr(
                    "Only part of this workspace is shown.",
                    "워크스페이스의 일부만 표시됩니다.",
                )
                .into()
            };
            root = root.child(
                row()
                    .px_3()
                    .py_1()
                    .bg(c.muted)
                    .child(text)
                    .child(space())
                    .child(self.button(
                        if self.poll_error.is_some() {
                            self.tr("Retry", "다시 시도")
                        } else {
                            "×"
                        },
                        cx,
                        |a, _, _| {
                            a.error = None;
                            a.notice = None;
                            a.refresh_at = Instant::now();
                        },
                    )),
            );
        }
        let body = if retry {
            pane()
                .items_center()
                .justify_center()
                .gap_3()
                .child(self.tr("Can’t reach the server.", "서버에 연결할 수 없습니다."))
                .child(
                    row()
                        .gap_2()
                        .child(self.primary(self.button(
                            self.tr("Try again", "다시 시도"),
                            cx,
                            |a, _, cx| a.resume(cx),
                        )))
                        .child(
                            self.button(self.tr("Sign out", "로그아웃"), cx, |a, _, cx| {
                                a.sign_out(cx)
                            }),
                        ),
                )
        } else if !matches!(self.auth.startup, Startup::Done) {
            self.loading()
        } else if self.view.client.is_some() || self.view.ready {
            self.workspace(w, cx)
        } else {
            self.account(w, cx)
        };
        if self.view.motion.repaint.get() {
            w.request_animation_frame();
        }
        div()
            .size_full()
            .relative()
            .child(root.child(pane().child(body)))
            .child(self.overlays.clone())
    }
}
