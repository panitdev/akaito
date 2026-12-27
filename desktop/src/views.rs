mod machines;
mod threads;

use super::*;
use gpui_component::input::{Input, InputEvent, Textarea};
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
    me: Rgba,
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
            me: pick(0xe5efff, 0x1b2b46),
        }
    }
}
impl Desktop {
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
            .when(hover > 0., |d| d.bg(c.ink.opacity(0.08 * hover)))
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
    ) -> Stateful<Div> {
        let label = label.into();
        let id = format!("{}-{label}", Location::caller());
        let view = row()
            .justify_center()
            .rounded_full()
            .h(px(31.))
            .px(px(11.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .border_1()
            .border_color(self.c().line)
            .flex_shrink_0()
            .child(clip(label));
        self.hit(view, id, cx, move |app, _, w, cx| click(app, w, cx))
    }
    fn primary(&self, button: Stateful<Div>) -> Stateful<Div> {
        button
            .bg(self.c().action)
            .text_color(self.c().bg)
            .active(|s| s.opacity(0.75))
    }
    fn field(
        &mut self,
        key: &'static str,
        label: &'static str,
        initial: &str,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let input = self.fields.entry(key).or_insert_with(|| {
            let field = cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(key == "password")
                    .default_value(initial.to_string())
            });
            cx.subscribe(&field, move |app, _, event: &InputEvent, cx| {
                match event {
                    InputEvent::Focus => app.view.motion.focus = Some(key),
                    InputEvent::Blur if app.view.motion.focus == Some(key) => {
                        app.view.motion.focus = None
                    }
                    InputEvent::PressEnter { .. } if key == "password" && app.session.is_none() => {
                        app.login(cx)
                    }
                    _ => return,
                }
                cx.notify();
            })
            .detach();
            field
        });
        let focus = self.view.motion.toggle(
            &format!("focus-{key}"),
            self.view.motion.focus == Some(key),
            90.,
            false,
        );
        col()
            .gap(px(5.))
            .child(div().opacity(0.78 + 0.22 * focus).child(label))
            .child(Input::new(input))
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
            Error::Status(401 | 400) if self.session.is_none() => self.tr(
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
    fn preferences(&self, cx: &Cx) -> Div {
        row()
            .flex_wrap()
            .child(self.button(self.tr("한국어", "English"), cx, |a, _, _| {
                a.ko = !a.ko;
                gpui_component::set_locale(a.tr("en", "ko"));
            }))
            .child(self.button(
                if self.dark {
                    self.tr("Light", "밝게")
                } else {
                    self.tr("Dark", "어둡게")
                },
                cx,
                |a, w, cx| {
                    a.dark = !a.dark;
                    Theme::change(
                        if a.dark {
                            ThemeMode::Dark
                        } else {
                            ThemeMode::Light
                        },
                        Some(w),
                        cx,
                    );
                },
            ))
            .child(self.button(
                if cx.reduce_motion() {
                    self.tr("Enable motion", "동작 켜기")
                } else {
                    self.tr("Reduce motion", "동작 줄이기")
                },
                cx,
                |_, _, cx| {
                    let enabled = !cx.reduce_motion();
                    cx.set_reduce_motion(enabled)
                },
            ))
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
        if let Some(session) = self.session.clone() {
            form = form.child(title(format!(
                "{} · {}",
                session.account().name,
                self.tr("Workspaces", "워크스페이스")
            )));
            for workspace in &session.account().workspaces {
                let id = workspace.id;
                form = form.child(self.hit(
                    self.box_card().child(title(&workspace.name)),
                    id.to_string(),
                    cx,
                    move |a, _, _, cx| {
                        if let Ok(owner) = a.session.as_ref().unwrap().open(id) {
                            a.reset();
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
                                a.session = Some(session);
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
                .child(self.primary(self.button(
                    self.tr("Sign in", "로그인"),
                    cx,
                    |a, _, cx| a.login(cx),
                )));
        }
        pane().child(scroll("entry").child(form.child(self.preferences(cx))))
    }
    fn navigation(&self, cx: &Cx) -> Div {
        let c = self.c();
        let view = &self.view;
        let ws = view.client.as_ref().unwrap().workspace();
        let mut nav = col().gap(px(3.)).w(px(248.)).p(px(10.)).flex_shrink_0();
        nav = nav.child(
            self.hit(
                row()
                    .px(px(10.))
                    .h(px(38.))
                    .rounded_full()
                    .child(title(&ws.name))
                    .child(space())
                    .child("⌄"),
                "workspace".into(),
                cx,
                |a, _, _, _| a.menu = !a.menu,
            ),
        );
        if self.menu {
            nav = nav.child(
                self.box_card()
                    .child(self.preferences(cx))
                    .child(self.button(
                        self.tr("Switch workspace", "워크스페이스 전환"),
                        cx,
                        |a, _, _| a.reset(),
                    ))
                    .child(
                        self.button(self.tr("Sign out", "로그아웃"), cx, |a, _, cx| {
                            a.sign_out(cx)
                        }),
                    )
                    .with_animation(
                        "menu",
                        Animation::new(Duration::from_millis(160)),
                        |v, t| v.opacity(t),
                    ),
            );
        }
        let count = view.data.index.approvals.len()
            + view
                .data
                .index
                .issues
                .iter()
                .filter(|i| i.status == "in_review")
                .count();
        for (page, label) in [
            (Page::Inbox, self.tr("▱   Needs you", "▱   확인 필요")),
            (Page::All, self.tr("☷   All issues", "☷   전체 이슈")),
            (Page::Machines, self.tr("▭   Machines", "▭   기기")),
        ] {
            let line = row()
                .h(px(36.))
                .px(px(10.))
                .rounded_full()
                .when(view.route.page == page, |v| v.bg(c.line))
                .child(label)
                .child(space())
                .when(page == Page::Inbox && count > 0, |v| {
                    v.child(self.small(count.to_string()).text_color(c.attention))
                });
            nav = nav.child(self.hit(line, label.into(), cx, move |a, _, _, _| {
                a.navigate(Route {
                    page,
                    ..Default::default()
                })
            }));
        }
        nav = nav.child(
            row()
                .mt(px(14.))
                .pl(px(10.))
                .child(self.small(self.tr("Departments", "부서")))
                .child(space())
                .child(self.button("＋", cx, |a, _, _| a.edit(false))),
        );
        for d in &view.data.index.departments {
            let id = d.id;
            let line = row()
                .h(px(36.))
                .px(px(10.))
                .rounded_full()
                .when(view.route.department == Some(id), |v| v.bg(c.line))
                .child(self.mark(&d.coordinator))
                .child(clip(&d.name))
                .child(space())
                .when(d.active_runs > 0, |v| {
                    v.child(self.status_icon("running"))
                        .child(self.small(d.active_runs.to_string()))
                });
            nav = nav.child(self.hit(line, id.to_string(), cx, move |a, _, _, _| {
                a.navigate(Route {
                    department: Some(id),
                    ..Default::default()
                })
            }));
        }
        col()
            .h_full()
            .bg(c.side)
            .border_r_1()
            .border_color(c.line)
            .child(scroll("navigation").child(nav))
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
        let loading = || {
            pane()
                .items_center()
                .justify_center()
                .child(self.small(self.tr("Loading…", "불러오는 중…")))
        };
        let mut body = if !self.view.ready {
            loading()
        } else {
            match r.page {
                Page::Machines => self.machines(w, cx),
                Page::NewIssue | Page::Edit | Page::Department => self.form(w, cx),
                Page::All | Page::Inbox => self.board(true, cx),
                Page::Home | Page::Board => {
                    let mut split = row().gap_0().size_full().overflow_hidden();
                    if (r.issue.is_none() && (!narrow || r.page == Page::Home)) || width > 1180. {
                        split = split.child(self.chat(w, cx));
                    }
                    if r.issue.is_some() {
                        let issue = self.issue(w, cx).border_l_1().border_color(self.c().line);
                        split = split.child(if width > 1180. {
                            issue.flex_none().w(relative(0.60))
                        } else {
                            issue
                        });
                    } else if !narrow || r.page == Page::Board {
                        let board = self
                            .board(false, cx)
                            .border_l_1()
                            .border_color(self.c().line);
                        split = split.child(if narrow {
                            board
                        } else {
                            board
                                .w(px(if width > 1180. { 340. } else { 290. }))
                                .flex_none()
                        });
                    }
                    split
                }
            }
        };
        if !(width > 1180. && r.page == Page::Home) {
            body = self.view.motion.page(body);
        }
        let mut main = pane();
        if narrow {
            main = main.child(
                row()
                    .px_2()
                    .py_1()
                    .child(self.button("☰", cx, |a, _, _| a.drawer = true))
                    .child(title(&self.view.client.as_ref().unwrap().workspace().name))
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
        let loaded = self.view.ready && (r.issue.is_none() || self.view.data.detail.is_some());
        let t = self.view.motion.toggle("loading", loaded, 160., false);
        root = root.child(main.child(body.when(loaded, |b| b.opacity(0.6 + 0.4 * t))));
        if let Some((id, label)) = &self.view.motion.card
            && let Some(t) = self.view.motion.card_progress()
        {
            let m = &self.view.motion;
            let x = if width > 1180. {
                248. + (width - 248.) * 0.4
            } else if narrow {
                0.
            } else {
                248.
            };
            let start = (m.card_x - 96.).clamp(0., (width - 272.).max(0.));
            let glyph = self
                .view
                .data
                .index
                .issues
                .iter()
                .find(|i| i.id == *id)
                .map(|i| self.status_icon(&i.status));
            root = root.child(
                row()
                    .absolute()
                    .left(px(start + (x + 20. - start) * t))
                    .top(px(m.card_y - 12. + (92. - m.card_y) * t))
                    .max_w(px(340.))
                    .p_1()
                    .rounded_lg()
                    .bg(self.c().card)
                    .opacity(0.95)
                    .children(glyph)
                    .child(title(label)),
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
        let c = self.c();
        let mut root = col()
            .size_full()
            .bg(c.bg)
            .text_color(c.ink)
            .text_size(px(14.))
            .line_height(px(21.))
            .capture_key_down(cx.listener(|a, e: &KeyDownEvent, w, cx| {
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
        let error = self.error.or(self.poll_error);
        if error.is_some() || self.notice.is_some() || self.busy || self.view.data.index.partial {
            let text = if let Some(e) = error {
                format!("⚠  {}", self.message(e))
            } else if self.busy {
                self.tr("Working…", "처리 중…").into()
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
        let body = if self.view.client.is_some() {
            self.workspace(w, cx)
        } else {
            self.account(w, cx)
        };
        if self.view.motion.repaint.get() {
            w.request_animation_frame();
        }
        root.child(pane().child(body))
    }
}
