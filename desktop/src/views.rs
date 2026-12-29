mod create;
pub(super) mod machines;
pub(super) mod settings;
mod threads;

use super::*;
use charlotte_gpui::{Button, ButtonSize, ButtonVariant, DropdownMenu, Select, labs::*};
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

use akaito_desktop::tokens::{Palette as Colors, TEXT, Typography};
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
            t.primary = c.primary.into();
            t.primary_foreground = c.inverse.into();
            t.card = c.card.into();
            t.card_foreground = c.ink.into();
            t.border = c.border.into();
            t.muted = c.muted.into();
            t.muted_foreground = c.sub.into();
            t.sidebar = c.side.into();
            t.sidebar_accent = c.border.into();
            t.sidebar_border = c.border.into();
        })
    }
    fn c(&self) -> Colors {
        Colors::new(self.dark)
    }
    pub(crate) fn tr(&self, en: &'static str, ko: &'static str) -> &'static str {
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
        let setting = matches!(key, "department" | "coordinator" | "model" | "limit");
        let placeholder = match key {
            "coordinator" => self.value("department", cx).trim().to_owned(),
            "model" => self
                .tr("Search or enter a model ID", "모델 검색 또는 ID 입력")
                .into(),
            _ => String::new(),
        };
        let problem = match key {
            "limit" => self.tr(
                "Enter a whole number from 1 to 255.",
                "1부터 255까지의 정수를 입력하세요.",
            ),
            "model" => self.tr(
                "Enter a model ID of up to 240 characters.",
                "모델 ID를 240자 이내로 입력하세요.",
            ),
            _ => self.tr(
                "Use 1–120 characters without control characters.",
                "제어 문자를 제외하고 1~120자로 입력해 주세요.",
            ),
        };
        let field = self.fields.entry(key).or_insert_with(|| {
            let input = cx.new(|cx| {
                InputState::builder()
                    .masked(password)
                    .placeholder(placeholder)
                    .default_value(initial.to_owned())
                    .build(w, cx)
            });
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            if setting {
                cx.subscribe(&input, move |app, _, event: &TextEvent, cx| {
                    if key == "model" {
                        app.model_input(event);
                    }
                    if matches!(event, TextEvent::Change(_)) {
                        app.view.settings.invalid = None;
                        app.error = None;
                        cx.notify();
                    }
                })
                .detach();
            }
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
        col()
            .child(
                Input::new(key, field)
                    .show_check(false)
                    .min_height(px(if w.viewport_size().width <= px(820.) {
                        44.
                    } else {
                        36.
                    }))
                    .label(label)
                    .theme(theme)
                    .disabled(self.busy && (password || setting)),
            )
            .when(self.view.settings.invalid == Some(key), |d| {
                d.child(
                    div()
                        .id("field-error")
                        .role(Role::Alert)
                        .text_color(theme.destructive)
                        .child(problem),
                )
            })
    }
    pub(crate) fn action(
        cx: &Cx,
        f: impl Fn(&mut Self, &mut Window, &mut Cx) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let handle = cx.listener(move |app, _: &(), w, cx| {
            f(app, w, cx);
            cx.notify();
        });
        move |w, cx| handle(&(), w, cx)
    }
    pub(crate) fn message(&self, error: Error) -> &'static str {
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
                    a.view.product.search = None;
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
            .max_w(px(488.))
            .p(px(24.))
            .gap(px(16.))
            .mx_auto()
            .flex_shrink_0();
        if let Some(session) = self.auth.session.clone() {
            form = form
                .child(title("Akaito").text_size(px(23.)))
                .child(title(format!(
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
                    move |a, _, cx| a.open(id, cx),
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
            let server = self.server.clone();
            let c = self.c();
            form = form
                .child(logo::wordmark(self.view.motion.logo(), c.ink, c.thread))
                .child(self.field("server", self.tr("Server", "서버"), &server, w, cx))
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
    pub(crate) fn setup_view(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        match self.view.route.page {
            Page::Edit | Page::Department => self.form(w, cx),
            _ => self.machines(w, cx),
        }
    }
    fn workspace(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        if !self.view.ready {
            return self.loading();
        }
        if std::mem::take(&mut self.view.show_new_issue) {
            self.open_issue_dialog(w, cx);
        }
        let screen = self
            .view
            .product
            .screen
            .clone()
            .unwrap_or_else(|| self.live_screen(w, cx));
        let mut body = self.frame(screen, w, cx);
        if self.view.product.details {
            body = body.child(self.run_details(cx));
        }
        body
    }
}
impl Render for Desktop {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        self.view.motion.reduced = cx.reduce_motion();
        self.view.motion.repaint.set(false);
        self.view.product.phone = w.viewport_size().width <= px(820.);
        let c = self.c();
        let mut root = col()
            .size_full()
            .bg(c.bg)
            .text_color(c.ink)
            .ty(TEXT)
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
        // Storage can fail before or during sign-in. Say so only once it is
        // true that the person is signed in.
        if self.storage_warning && self.auth.session.is_some() {
            let message = self.tr(
                "You’re signed in. This computer can’t store sign-ins securely, so you’ll need to sign in again after closing Akaito.",
                "로그인되었습니다. 이 컴퓨터에 로그인 정보를 안전하게 저장할 수 없어, Akaito를 닫으면 다시 로그인해야 합니다.",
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
        let window = div()
            .size_full()
            .relative()
            .child(root.child(pane().child(body)))
            .child(self.overlays.clone());
        #[cfg(feature = "specimen")]
        let window = window.child(product::end_frame());
        window
    }
}
