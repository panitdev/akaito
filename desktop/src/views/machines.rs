use super::*;
use crate::product::{icon, selectable};
use akaito_desktop::tokens::{HEADER, MONO, QUIET, R1, S1, S2, S3, S4, S6, TINY, TITLE};
use charlotte_gpui::{dialog_picture, dialog_preview};
use icu_normalizer::ComposingNormalizer;
use jiff::{Timestamp, Zoned};
use local::Operation;
use std::rc::{Rc, Weak};

// Lucide, under the same license as product/icons.rs.
const ARROW_LEFT: &str = r#"<path d="m12 19-7-7 7-7M19 12H5"/>"#;
const MONITOR: &str =
    r#"<rect width="20" height="14" x="2" y="3" rx="2"/><path d="M8 21h8M12 17v4"/>"#;
const BAN: &str = r#"<circle cx="12" cy="12" r="10"/><path d="M4.929 4.929 19.07 19.071"/>"#;
const OPTIONS: &str =
    r#"<path d="M10 5H3M12 19H3M14 3v4M16 17v4M21 12h-9M21 19h-5M21 5h-7M8 10v4M8 12H3"/>"#;

#[derive(Default)]
pub(crate) struct PairingFlow {
    known: Option<HashSet<Uuid>>,
    added: Option<Uuid>,
    expired: bool,
    dialog: Option<Weak<DialogHandle>>,
    focus: HashMap<&'static str, FocusHandle>,
}

pub(super) fn labels<'a>(items: impl Iterator<Item = &'a str>) -> impl Fn(&str, Uuid) -> String {
    let visible = |name: &str| {
        ComposingNormalizer::new_nfkc()
            .normalize(name)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut names = HashSet::new();
    let mut duplicates = HashSet::new();
    for key in items.map(visible) {
        if !names.insert(key.clone()) {
            duplicates.insert(key);
        }
    }
    move |name, id| {
        if duplicates.contains(&visible(name)) {
            format!("{name} · {id}")
        } else {
            name.to_owned()
        }
    }
}

fn local_time(ms: i64) -> Zoned {
    Timestamp::from_millisecond(ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(jiff::tz::TimeZone::system())
}

fn relative_time(ko: bool, at: i64, now: i64) -> String {
    let minutes = now.saturating_sub(at) / 60_000;
    if minutes < 1 {
        return if ko { "방금" } else { "now" }.into();
    }
    let hours = minutes / 60;
    let (count, en, kr) = if hours >= 24 {
        let days = local_time(at)
            .date()
            .until(local_time(now).date())
            .map(|s| s.get_days() as i64)
            .unwrap_or(hours / 24);
        if days == 1 {
            return if ko { "어제" } else { "Yesterday" }.into();
        }
        (days, "d", "일")
    } else if hours > 0 {
        (hours, "h", "시간")
    } else {
        (minutes, "min", "분")
    };
    if ko {
        format!("{count}{kr} 전")
    } else {
        format!("{count} {en} ago")
    }
}

fn page(id: &'static str, width: f32, header: Div, body: Div) -> Div {
    pane().ty(TEXT).child(
        scroll(id).child(
            col()
                .flex_none()
                .w_full()
                .max_w(px(width))
                .mx_auto()
                .px(px(S4))
                .pb(px(S6))
                .child(header.h(px(HEADER)).flex_none().mb(px(S2)))
                .child(body),
        ),
    )
}
fn heading(label: impl Into<String>) -> impl IntoElement {
    let label = label.into();
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .ty(TITLE)
        .id("setup-heading")
        .role(Role::Heading)
        .aria_label(label.clone())
        .child(label)
}

impl Desktop {
    pub(crate) fn update_pairing(&mut self, cx: &mut Cx) {
        let flow = &mut self.view.pairing_flow;
        // Charlotte releases the dialog body on dismissal. Forget the code
        // then, even if a response arrived while the dialog was closing.
        if flow
            .dialog
            .as_ref()
            .is_some_and(|dialog| dialog.upgrade().is_none())
        {
            *flow = PairingFlow::default();
            self.view.pairing = None;
            cx.notify();
            return;
        }
        if let Some(known) = &flow.known
            && let Some(joined) = self
                .view
                .data
                .index
                .machines
                .iter()
                .find(|m| !known.contains(&m.id))
        {
            flow.added = Some(joined.id);
            flow.known = None;
            self.view.pairing = None;
            cx.notify();
        } else if self
            .view
            .pairing
            .as_ref()
            .is_some_and(|p| p.expires_at <= now())
        {
            flow.expired = true;
            flow.known = None;
            self.view.pairing = None;
            cx.notify();
        }
    }

    fn connection(&self, m: &Machine) -> String {
        match m.status.as_str() {
            "revoked" => self
                .tr(
                    "Revoked. Pair again with a new private data directory.",
                    "연결이 해제되었습니다. 새 비공개 데이터 디렉터리로 다시 연결하세요.",
                )
                .into(),
            "online" => {
                let agents = m
                    .runtimes
                    .iter()
                    .map(|r| match r.as_str() {
                        "codex" => "Codex",
                        "opencode" => "OpenCode",
                        "fake" => self.tr("Simulation", "시뮬레이션"),
                        other => other,
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "{} · {}",
                    self.tr("Online", "온라인"),
                    if agents.is_empty() {
                        self.tr("No agents available", "사용 가능한 에이전트 없음")
                    } else {
                        &agents
                    }
                )
            }
            _ => {
                let mut label = self.tr("Offline", "오프라인").to_owned();
                if let Some(at) = m.last_seen_at {
                    label.push_str(self.tr(" · Last seen ", " · 마지막 연결 "));
                    label.push_str(&relative_time(self.ko, at, now()));
                }
                label.push_str(self.tr(
                    ". Work may continue. Check that the daemon is running there.",
                    " · 작업은 계속될 수 있습니다. 머신에서 데몬이 실행 중인지 확인하세요.",
                ));
                label
            }
        }
    }

    fn machine_row(&self, m: &Machine, label: String, cx: &Cx) -> Div {
        let c = self.c();
        let id = m.id;
        let revoked = m.status == "revoked";
        let dot = if revoked {
            icon(BAN, 16., c.sub)
        } else {
            div()
                .size(px(8.))
                .rounded_full()
                .flex_none()
                .when(m.status == "online", |d| d.bg(c.done))
                .when(m.status != "online", |d| d.border_2().border_color(c.sub))
                .into_any_element()
        };
        let mut line = row().py(px(S3)).child(dot).child(
            col()
                .flex_1()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(label.clone()))
                .child(
                    div()
                        .ty(QUIET)
                        .text_color(c.sub)
                        .id("connection")
                        .role(Role::Status)
                        .child(self.connection(m)),
                ),
        );
        if !revoked {
            let name = if self.ko {
                format!("{label} 옵션")
            } else {
                format!("Options for {label}")
            };
            let title = if self.ko {
                format!("{label} 연결을 해제할까요?")
            } else {
                format!("Revoke {label}?")
            };
            let warning=self.tr(
                "This permanently removes the machine’s access. Work may still be running. Check the machine before starting it elsewhere.",
                "이 머신의 접근 권한이 영구적으로 취소됩니다. 이미 시작된 작업은 계속될 수 있으니 머신에서 확인하세요.",
            );
            let options = Button::new("options")
                .theme(self.theme())
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Icon)
                .aria_label(name)
                .icon(icon(OPTIONS, 16., c.sub))
                .on_click(cx.listener(move |a, _, w, cx| {
                    let generation = a.auth.generation;
                    let restore = w.focused(cx).unwrap_or_else(|| a.focus.clone());
                    let handle = DialogHandle::default();
                    let action = handle.clone();
                    let revoke = Self::action(cx, move |a, w, cx| {
                        if generation == a.auth.generation
                            && let Some(api) = a.view.client.clone()
                        {
                            a.task(
                                cx,
                                move || api.revoke(id),
                                move |a, _, _, _| {
                                    if let Some(m) =
                                        a.view.data.index.machines.iter_mut().find(|m| m.id == id)
                                    {
                                        m.status = "revoked".into();
                                    }
                                },
                            );
                            a.track_dialog(&action, w, cx);
                        }
                    });
                    crate::product::dialog(title.clone())
                        .controlled(&handle)
                        .theme(a.theme())
                        .show_close_button(false)
                        .description(warning)
                        .cancel_label(a.tr("Cancel", "취소"))
                        .confirm(a.tr("Revoke access", "연결 해제"), revoke)
                        .open(&a.stack, restore, w, cx);
                }));
            line = line.child(options);
        }
        let label = labels(m.repositories.iter().map(|r| r.name.as_str()));
        col()
            .child(line)
            .children(m.repositories.iter().map(|repo| {
                row()
                    .ty(QUIET)
                    .py(px(S2))
                    .pl(px(S4))
                    .child(div().flex_1().min_w_0().child(label(&repo.name, repo.id)))
                    .when_some(
                        repo.default_branch.as_ref().filter(|v| !v.is_empty()),
                        |d, b| {
                            d.child(
                                div()
                                    .max_w(relative(0.5))
                                    .ty(TINY)
                                    .font_family(MONO)
                                    .text_color(c.sub)
                                    .text_right()
                                    .child(b.clone()),
                            )
                        },
                    )
            }))
    }

    pub(super) fn machines(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        if self.view.route.page == Page::Welcome {
            return page(
                "welcome",
                720.,
                row().child(heading(self.tr("Set up Akaito", "Akaito 설정"))),
                self.steps(true, w, cx),
            );
        }
        let c = self.c();
        let pair = self.tr("Pair a machine", "머신 연결");
        let button = self
            .primary(self.button(pair, cx, move |a, w, cx| {
                let target = cx.weak_entity();
                let generation = a.auth.generation;
                let restore = w.focused(cx).unwrap_or_else(|| a.focus.clone());
                let dialog = Rc::new(DialogHandle::default());
                let controls = ["generate", "hide", "pair", "install", "register", "start"];
                let close = cx.focus_handle().tab_stop(true);
                let theme = a.theme();
                let label = a.tr("Close", "닫기");
                let footer = dialog.as_ref().clone();
                a.view.pairing = None;
                a.view.pairing_flow = PairingFlow {
                    dialog: Some(Rc::downgrade(&dialog)),
                    focus: controls
                        .into_iter()
                        .map(|key| (key, cx.focus_handle().tab_stop(true)))
                        .collect(),
                    ..Default::default()
                };
                crate::product::dialog(pair)
                    .controlled(&dialog)
                    .initial_focus(&a.view.pairing_flow.focus["generate"])
                    .theme(a.theme())
                    .show_close_button(false)
                    .description(a.tr(
                        "The single-use code expires in ten minutes.",
                        "한 번만 사용할 수 있는 코드는 10분 후 만료됩니다.",
                    ))
                    .body(move |w, cx| {
                        let _keep_open = &dialog;
                        target
                            .update(cx, |a, cx| {
                                if generation == a.auth.generation
                                    && a.view.route.page == Page::Machines
                                {
                                    a.steps(false, w, cx)
                                } else {
                                    col()
                                }
                            })
                            .unwrap_or_else(|_| col())
                    })
                    .footer(move |_, _| {
                        let action = footer.clone();
                        row().justify_end().flex_none().child(
                            footer.reveal_on_focus(
                                &close,
                                Button::new("pair-close")
                                    .track_focus(&close)
                                    .label(label)
                                    .theme(theme)
                                    .variant(ButtonVariant::Outline)
                                    .on_click(move |_, w, cx| action.close(w, cx)),
                            ),
                        )
                    })
                    .open(&a.stack, restore, w, cx);
            }))
            .size(ButtonSize::Default);
        let header = row()
            .child(heading(self.tr("Machines", "머신")))
            .child(button);
        let machines = &self.view.data.index.machines;
        let label = labels(machines.iter().map(|m| m.name.as_str()));
        let mut body = col().gap(px(S4));
        if machines.is_empty() {
            body = body.child(
                row()
                    .text_color(c.sub)
                    .child(icon(MONITOR, 18., c.sub))
                    .child(self.tr("No machines paired yet.", "연결된 머신이 없습니다.")),
            );
        }
        for (i, m) in machines.iter().enumerate() {
            body = body.child(
                self.machine_row(m, label(&m.name, m.id), cx)
                    .when(i > 0, |d| d.border_t_1().border_color(c.border))
                    .id(SharedString::from(m.id.to_string())),
            );
        }
        let before=self.tr("Agents run as your user on these machines and can read what you can. Run ","에이전트는 이 머신에서 사용자 계정으로 실행되며 사용자가 읽을 수 있는 파일에 접근합니다. 머신에서 ");
        let after = self.tr(
            " at the root of each repository.",
            " 명령으로 저장소를 추가하세요.",
        );
        let command = "akaito repo add .";
        let style = TextStyle {
            color: c.sub.into(),
            font_family: akaito_desktop::tokens::SANS.into(),
            ..Default::default()
        };
        let mut code = style.to_run(command.len());
        code.font = font(MONO);
        code.font.weight = FontWeight::MEDIUM;
        let text = StyledText::new(format!("{before}{command}{after}")).with_runs(vec![
            style.to_run(before.len()),
            code,
            style.to_run(after.len()),
        ]);
        page(
            "machines",
            720.,
            header,
            body.child(div().ty(QUIET).text_color(c.sub).child(text)),
        )
    }

    pub(super) fn form(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let route = self.view.route;
        let mut header = row();
        let label = if route.page == Page::Edit {
            header = header.child(
                Button::new("back")
                    .theme(self.theme())
                    .size(ButtonSize::Icon)
                    .variant(ButtonVariant::Ghost)
                    .icon(icon(ARROW_LEFT, 16., self.c().sub))
                    .aria_label(self.tr("Back", "뒤로"))
                    .on_click(cx.listener(move |a, _, _, cx| {
                        a.navigate(Route {
                            page: Page::Home,
                            department: route.department,
                            issue: None,
                        });
                        cx.notify()
                    })),
            );
            self.view
                .data
                .index
                .departments
                .iter()
                .find(|d| Some(d.id) == route.department)
                .map(|d| format!("{}{}", d.name, self.tr(" settings", " 설정")))
                .unwrap_or_else(|| self.tr("Department settings", "부서 설정").into())
        } else {
            self.tr("New department", "새 부서").into()
        };
        let body = self.department_settings(w, cx).p_0();
        page("form", 560., header.child(heading(label)), body)
    }
}

impl Desktop {
    fn generate_code(&mut self, cx: &mut Cx) {
        let Some(api) = self.view.client.clone() else {
            return;
        };
        let known = self.view.data.index.machines.iter().map(|m| m.id).collect();
        let flow = &mut self.view.pairing_flow;
        flow.added = None;
        flow.expired = false;
        let dialog = flow.dialog.clone();
        let route = self.view.route;
        self.task(
            cx,
            move || api.pair(),
            move |app, mut code, _, cx| {
                if app.view.route != route || dialog.is_some_and(|d| d.upgrade().is_none()) {
                    return;
                }
                code.expires_at = code.expires_at.min(now() + 600_000);
                app.view.pairing = Some(code);
                app.view.pairing_flow.known = Some(known);
                app.update_pairing(cx);
            },
        );
    }

    fn pairing_button(&self, id: &'static str, button: Button) -> AnyElement {
        let flow = &self.view.pairing_flow;
        if let Some(handle) = flow.dialog.as_ref().and_then(Weak::upgrade) {
            let focus = &flow.focus[id];
            handle
                .reveal_on_focus(focus, button.track_focus(focus))
                .into_any_element()
        } else {
            button.into_any_element()
        }
    }

    fn pairing_path(
        &mut self,
        key: &'static str,
        label: &'static str,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let field = self.field(key, label, "", w, cx);
        if let Some(handle) = self
            .view
            .pairing_flow
            .dialog
            .as_ref()
            .and_then(Weak::upgrade)
        {
            handle.reveal_on_focus(&self.fields[key].read(cx).focus_handle(cx), field)
        } else {
            field
        }
    }

    fn steps(&mut self, welcome: bool, w: &mut Window, cx: &mut Cx) -> Div {
        let c = self.c();
        let machines = &self.view.data.index.machines;
        let flow = &self.view.pairing_flow;
        let active = machines.iter().filter(|m| m.status != "revoked");
        let ready = active
            .clone()
            .find(|m| !m.repositories.is_empty() && !m.runtimes.is_empty());
        let machine = active
            .clone()
            .find(|m| Some(m.id) == flow.added)
            .or_else(|| {
                if welcome {
                    ready.or_else(|| active.clone().next())
                } else {
                    None
                }
            });
        let can_create = ready.is_some();
        let registered = machine.is_some_and(|m| !m.repositories.is_empty());
        let section = |n: i32, label: &'static str, action: Option<AnyElement>| {
            dialog_picture(move || {
                col()
                    .flex_none()
                    .py(px(S4))
                    .gap(px(S1))
                    .when(n != 1, |d| d.border_t_1().border_color(c.border))
            })
            .child(
                row()
                    .gap(px(S3))
                    .child(dialog_picture(move || {
                        row()
                            .justify_center()
                            .size(px(28.))
                            .flex_none()
                            .rounded_full()
                            .border(px(1.5))
                            .border_color(c.border)
                            .ty(QUIET)
                            .child(n.to_string())
                    }))
                    .child(dialog_picture(move || {
                        div()
                            .min_w_0()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label)
                    }))
                    .children(action),
            )
        };
        let offset = 28. + S3;
        let note = |text: &'static str| {
            dialog_picture(move || div().ml(px(offset)).text_color(c.sub).child(text))
        };
        let font_id = cx
            .text_system()
            .resolve_font(&font(akaito_desktop::tokens::SANS));
        let ch = cx
            .text_system()
            .advance(font_id, px(QUIET.0), '0')
            .map(|a| a.width)
            .unwrap_or(px(QUIET.0 / 2.));
        let small = w.viewport_size().width <= px(480.);
        let status = |text: String| {
            dialog_picture(move || {
                div()
                    .ty(QUIET)
                    .max_w(ch * 24.)
                    .text_color(c.sub)
                    .text_right()
                    .child(text.clone())
            })
        };
        let command = |id: &'static str, text: String| {
            let box_style = move || {
                div()
                    .ml(px(offset))
                    .mt(px(S2))
                    .px(px(if small && id == "pair-cli" { S2 } else { S3 }))
                    .py(px(S2))
                    .rounded(px(R1))
                    .bg(c.muted)
                    .ty(TINY)
                    .font_family(MONO)
            };
            dialog_preview(
                box_style().child(selectable(text.clone().into())),
                move || box_style().child(text.clone()),
            )
            .id(id)
        };
        let generate = || {
            self.pairing_button(
                "generate",
                self.keyed_button(
                    "generate-code".into(),
                    if self.busy && self.working.as_deref() == Some("generate-code") {
                        self.tr("Generating…", "생성 중…")
                    } else {
                        self.tr("Generate code", "코드 생성")
                    },
                    cx,
                    |a, _, cx| a.generate_code(cx),
                )
                .disabled(self.busy),
            )
        };
        let issued = self.view.pairing.as_ref();
        let mut below = None;
        let action = if let Some(m) = machine {
            let label = labels(machines.iter().map(|m| m.name.as_str()))(&m.name, m.id);
            let online = if m.status == "online" {
                self.tr("Online", "온라인")
            } else {
                self.tr("Offline", "오프라인")
            };
            let label = format!("{label} · {online}");
            if small {
                below = Some(
                    dialog_picture(move || {
                        div()
                            .ml(px(offset))
                            .ty(QUIET)
                            .text_color(c.sub)
                            .child(label.clone())
                    })
                    .id("added-machine")
                    .role(Role::Status),
                );
                None
            } else {
                Some(
                    status(label)
                        .id("added-machine")
                        .role(Role::Status)
                        .into_any_element(),
                )
            }
        } else if issued.is_some() {
            Some(
                status(self.tr("Waiting for it to connect", "연결 대기 중").into())
                    .into_any_element(),
            )
        } else {
            Some(generate())
        };
        let mut pair =
            section(1, self.tr("Pair your machine", "내 머신 연결"), action).children(below);
        let replaces = self.tr(
            "Generating a code replaces any earlier code.",
            "새 코드를 생성하면 이전 코드는 만료됩니다.",
        );
        if machine.is_some() && !welcome {
            pair = pair
                .child(note(replaces))
                .child(row().ml(px(offset)).child(generate()));
        }
        if machine.is_none() {
            let suffix = if issued.is_some() {
                self.tr(
                    "Run this in a private terminal, then enter the code.",
                    "비공개 터미널에서 실행한 다음 코드를 입력하세요.",
                )
            } else {
                replaces
            };
            let agents = self.tr(
                "Agents run there, with the logins you already use.",
                "에이전트는 이 머신에서 기존 로그인 정보를 사용해 실행됩니다.",
            );
            pair = pair.child(dialog_picture(move || {
                div()
                    .ml(px(offset))
                    .text_color(c.sub)
                    .child(format!("{agents} {suffix}"))
            }));
        }
        if let Some(error) = self.error
            && !welcome
        {
            let text = self.message(error);
            let color = self.theme().destructive;
            pair = pair.child(
                dialog_picture(move || div().ml(px(offset)).text_color(color).child(text))
                    .id("setup-error")
                    .role(Role::Alert),
            );
        }
        if flow.expired {
            let text = self.tr(
                "Code expired. Generate a new code.",
                "코드가 만료되었습니다. 새 코드를 생성하세요.",
            );
            pair = pair.child(
                dialog_picture(move || div().ml(px(offset)).child(text))
                    .id("expired")
                    .role(Role::Status),
            );
        }
        if let Some(code) = issued
            && let Some(session) = &self.auth.session
        {
            let server = session.server().replace('\'', "'\\''");
            let expires = local_time(code.expires_at);
            let time = if self.ko {
                format!(
                    "{} {}",
                    if expires.hour() < 12 {
                        "오전"
                    } else {
                        "오후"
                    },
                    expires.strftime("%-I:%M:%S")
                )
            } else {
                expires.strftime("%-I:%M:%S %p").to_string()
            };
            let code_label = self.tr("Pairing code", "연결 코드");
            let expiry = format!(
                "{}{time}",
                self.tr("Single use · Expires ", "일회용 · 만료 ")
            );
            pair = pair
                .child(command(
                    "pair-cli",
                    format!("AKAITO_SERVER='{server}' akaito pair --stdin"),
                ))
                .child(
                    row()
                        .ml(px(offset))
                        .mt(px(S2))
                        .child(dialog_picture(move || div().child(code_label)))
                        .child(
                            dialog_preview(
                                div()
                                    .ty(TINY)
                                    .font_family(MONO)
                                    .child(selectable(code.code.clone().into())),
                                || div().ty(TINY).font_family(MONO).child("••••"),
                            )
                            .id("code"),
                        ),
                )
                .child(
                    row()
                        .ml(px(offset))
                        .child(
                            dialog_picture(move || {
                                div()
                                    .flex_1()
                                    .ty(QUIET)
                                    .text_color(c.sub)
                                    .child(expiry.clone())
                            })
                            .id("expiry")
                            .role(Role::Status),
                        )
                        .child(
                            self.pairing_button(
                                "hide",
                                self.button(
                                    self.tr("Hide code", "코드 숨기기"),
                                    cx,
                                    |a, _, _| {
                                        a.view.pairing = None;
                                        a.view.pairing_flow.known = None
                                    },
                                )
                                .variant(ButtonVariant::Ghost),
                            ),
                        ),
                )
                .child(
                    row().ml(px(offset)).child(
                        self.pairing_button(
                            "pair",
                            self.button(
                                self.tr("Pair this machine", "이 머신 연결"),
                                cx,
                                |a, _, cx| {
                                    if !a.busy
                                        && let Some(session) = &a.auth.session
                                        && let Some(code) = a.view.pairing.take()
                                        && code.expires_at > now()
                                    {
                                        a.local(
                                            Operation::Pair {
                                                server: session.server().into(),
                                                code: code.code,
                                            },
                                            cx,
                                        );
                                    }
                                },
                            )
                            .disabled(self.busy),
                        ),
                    ),
                );
        }
        let destination=self.tr(
            "Install a trusted Linux CLI binary into ~/.local/bin/akaito. Existing files are never replaced.",
            "신뢰하는 Linux CLI 실행 파일을 ~/.local/bin/akaito에 설치합니다. 기존 파일은 덮어쓰지 않습니다.",
        );
        let install = self.button(self.tr("Install CLI", "CLI 설치"), cx, |a, _, cx| {
            a.local(Operation::Install(a.value("binary", cx)), cx)
        });
        pair = pair
            .child(note(destination))
            .child(
                self.pairing_path(
                    "binary",
                    self.tr("Absolute path to akaito", "akaito 절대 경로"),
                    w,
                    cx,
                )
                .ml(px(offset)),
            )
            .child(
                row()
                    .ml(px(offset))
                    .child(self.pairing_button("install", install.disabled(self.busy))),
            );

        let register = self.button(
            self.tr("Register repository", "저장소 등록"),
            cx,
            |a, _, cx| a.local(Operation::Register(a.value("repository", cx)), cx),
        );
        let start = self.button(self.tr("Start daemon", "데몬 시작"), cx, |a, _, cx| {
            a.local(Operation::Start, cx)
        });
        let service=self.tr(
            "Then start the daemon in the background. To use Codex, run the second command instead.",
            "그런 다음 데몬을 백그라운드에서 시작하세요. Codex를 사용하려면 두 번째 명령을 실행하세요.",
        );
        let terminal = self.tr(
            "Without systemd, such as on macOS, keep this open in a terminal.",
            "macOS처럼 systemd가 없으면 터미널에서 다음 명령을 계속 실행해 두세요.",
        );
        let repo = section(
            2,
            self.tr("Add a repository", "저장소 추가"),
            registered.then(|| status(self.tr("Registered", "등록됨").into()).into_any_element()),
        )
        .child(note(self.tr(
            "Run this at the root of a Git repository with a commit.",
            "커밋이 있는 Git 저장소의 루트에서 실행하세요.",
        )))
        .child(command("add-repo", "akaito repo add .".into()))
        .child(
            self.pairing_path(
                "repository",
                self.tr(
                    "Absolute path to a trusted Git checkout",
                    "신뢰하는 Git 저장소의 절대 경로",
                ),
                w,
                cx,
            )
            .ml(px(offset)),
        )
        .child(
            row()
                .ml(px(offset))
                .child(self.pairing_button("register", register.disabled(self.busy))),
        )
        .child(note(service).mt(px(S2)))
        .child(command("install-service", "akaito service install".into()))
        .child(command(
            "install-service-codex",
            r#"AKAITO_CODEX_BIN="$(command -v codex)" akaito service install"#.into(),
        ))
        .child(note(terminal).mt(px(S2)))
        .child(command("run", "akaito run".into()))
        .child(
            row()
                .ml(px(offset))
                .child(self.pairing_button("start", start.disabled(self.busy))),
        );
        col()
            .ty(TEXT)
            .flex_none()
            .child(pair)
            .child(repo)
            .when(welcome, |d| {
                let create = self
                    .button(self.tr("Create", "만들기"), cx, |a, _, cx| {
                        a.edit(None, cx)
                    })
                    .disabled(!can_create);
                d.child(
                    section(
                        3,
                        self.tr("Create a department", "부서 만들기"),
                        Some(create.into_any_element()),
                    )
                    .when(!can_create, |d| d.text_color(c.sub)),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Uuid, labels, relative_time};
    #[test]
    fn setup_disambiguates_visually_duplicate_labels() {
        let label = labels([" Ａ  B", "A B", "A"].into_iter());
        let id = Uuid::nil();
        assert_eq!(label("A B", id), format!("A B · {id}"));
        assert_eq!(label("A", id), "A");
    }
    #[test]
    fn last_seen_uses_elapsed_minutes_and_local_days() {
        assert_eq!(relative_time(true, 0, 59_999), "방금");
        assert_eq!(relative_time(false, 0, 60_000), "1 min ago");
        assert_eq!(relative_time(true, 0, 86_400_000), "어제");
    }
}
