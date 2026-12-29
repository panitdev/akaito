use super::*;
use charlotte_gpui::{TextareaState, labs::ChatScrollHandle};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Instant,
};

#[derive(Default)]
pub(crate) struct ChatState {
    pub room_draft: Option<Entity<TextareaState>>,
    pub(super) drafts: HashMap<String, (String, Entity<TextareaState>)>,
    pub(super) scrolls: HashMap<String, ChatScrollHandle>,
    pub(super) exchanges: HashSet<String>,
    pub(super) mentions: super::composer::Mentions,
    quick: Option<QuickIssueProps>,
    unloaded: Option<UnloadedIssueProps>,
    opener: Option<FocusHandle>,
    open: bool,
    pub(super) footer: Rc<Cell<Pixels>>,
    pub(super) rise: f32,
    pub(super) editor_key: Option<String>,
}

impl Desktop {
    pub(super) fn room_view(&mut self, s: &Screen, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let r = s.room.as_ref().expect("a room is selected");
        let width = f32::from(w.viewport_size().width);
        let phone = width <= 820.;
        let beside = width > 1180.;
        let c = self.palette();
        let listed = !r.issues.is_empty() || r.issues_partial;
        let panel = self.view.product.panel.unwrap_or(r.panel_open) && listed;
        let open = s.quick.is_some() || s.unloaded.is_some() || panel;
        let department = self.view.route.department.map(|id| id.to_string());
        let id = s.room_id().or(department.as_deref()).unwrap_or(&r.name);
        // useSide starts settled in each room. A delayed first page makes
        // the side known, not newly opened by a user.
        let side = w.use_keyed_state(SharedString::from(format!("side-{id}")), cx, |_, _| {
            (motion::Travel::new(f32::from(open), Instant::now()), false)
        });
        let progress = side.update(cx, |(track, known), cx| {
            let progress = track.sample(
                f32::from(open),
                Instant::now(),
                !*known || cx.reduce_motion(),
            );
            *known = !r.load.loading;
            progress
        });
        if progress != f32::from(open) {
            w.request_animation_frame();
        }
        let chat = &mut self.view.product.chat;
        if chat.open != open {
            chat.open = open;
            if open {
                chat.opener = w.focused(cx);
            } else if let Some(handle) = chat.opener.take() {
                handle.focus(w, cx);
            }
        }
        if s.quick.is_some() || s.unloaded.is_some() || panel || progress == 0. {
            chat.quick.clone_from(&s.quick);
            chat.unloaded.clone_from(&s.unloaded);
        }
        let quick = chat.quick.take();
        let unloaded = chat.unloaded.take();
        let side_width = if phone {
            width
        } else if quick.is_some() || unloaded.is_some() {
            420.
        } else {
            340.
        };
        let shift = if beside {
            side_width * 0.5 * (f32::from(open) - progress)
        } else {
            0.
        };
        let mut body = div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden();
        if !phone || progress != 1. || !open {
            let pane = Pane {
                load: r.load.clone(),
                items: r.items.clone(),
                composer: r.composer.clone(),
                live: r.live.clone(),
                on_run_details: false,
            };
            let main = grow()
                .id("room-main")
                .role(Role::Region)
                .aria_label(r.name.clone())
                .child(self.room_header(r, listed, phone, cx))
                .child(
                    grow()
                        .relative()
                        .left(px(shift))
                        .child(self.chat_pane(id, &pane, s.now, "room", w, cx)),
                )
                .probe("v-main");
            body = body.child(main);
        }
        if open || progress > 0. {
            let side = if let Some(q) = &quick {
                w.with_id("quick", |w| {
                    self.quick_view(Some(q), &q.close_href, &q.load, s.now, w, cx)
                })
            } else if let Some(u) = &unloaded {
                w.with_id("quick", |w| {
                    self.quick_view(None, &u.close_href, &u.load, s.now, w, cx)
                })
            } else {
                self.room_panel(r, width, cx)
            };
            let side = side
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .flex_none()
                .h_full()
                .w(px(side_width))
                .bg(c.bg)
                .when(!phone, |d| d.border_l_1().border_color(c.border))
                .when(!beside && !phone, |d| {
                    d.shadow(vec![
                        BoxShadow::new(px(0.), px(0.), black().opacity(0.16)).blur_radius(px(40.)),
                    ])
                })
                .when(beside && open, |d| d.relative())
                .when(!beside || !open, |d| d.absolute().top_0())
                .right(px(-side_width * (1. - progress)))
                .id("room-side")
                .role(Role::Complementary)
                .aria_label(if quick.is_some() || unloaded.is_some() {
                    self.tr("Issue", "이슈")
                } else {
                    self.tr("Issues in this room", "이 대화방의 이슈")
                })
                .occlude()
                .when(!open, |d| {
                    d.capture_key_down(|_, _, cx| cx.stop_propagation())
                        .child(div().absolute().inset_0().occlude())
                })
                .probe("v-side");
            body = body.child(side);
        }
        self.view.product.chat.quick = quick;
        self.view.product.chat.unloaded = unloaded;
        body.probe("v-room")
    }

    fn room_header(&self, r: &RoomProps, listed: bool, phone: bool, cx: &Cx) -> AnyElement {
        let c = self.palette();
        let mut header = row()
            .h(px(64.))
            .flex_none()
            .pl(px(if phone { S1 } else { S5 }))
            .pr(px(if phone { S2 } else { S3 }));
        if phone {
            let href = r.back_href.clone();
            header = header.child(self.room_icon(
                "back-to-rooms",
                icons::CHEVRON_LEFT,
                self.tr("All rooms", "모든 대화방"),
                phone,
                cx,
                move |a, cx| a.follow(&href, cx),
            ));
        }
        if let Some(person) = &r.coordinator {
            header = header.child(div().flex_none().mr(px(S1)).child(avatar(person, 36., c)));
        }
        let people = r
            .members
            .iter()
            .filter(|p| r.coordinator.as_ref().is_none_or(|co| co.id != p.id))
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>();
        let place = if !listed || people.is_empty() {
            r.place.clone()
        } else if people.len() > 3 {
            let names = people[..2].join(", ");
            let more = people.len() - 2;
            if self.ko {
                format!("{names} 외 {more}명")
            } else {
                format!("{names} and {more} more")
            }
        } else {
            people.join(", ")
        };
        header = header.child(
            col()
                .flex_1()
                .child(
                    div()
                        .ty(HEADING)
                        .truncate()
                        .child(r.name.clone())
                        .probe("v-cut"),
                )
                .child(
                    div()
                        .ty(QUIET)
                        .text_color(c.sub)
                        .truncate()
                        .words("v-quiet", place),
                )
                .probe("v-two"),
        );
        if listed || r.on_new {
            let waiting = r.issues.iter().filter(|i| i.group == "needs_you").count();
            let label = if listed {
                self.tr("Issues", "이슈")
            } else {
                self.tr("New issue", "새 이슈")
            };
            let panel = self.view.product.panel.unwrap_or(r.panel_open);
            let button = Button::new("room-issues")
                .size(if phone {
                    ButtonSize::Lg
                } else {
                    ButtonSize::Sm
                })
                .aria_label(if waiting > 0 {
                    format!("{label} {waiting}{}", self.tr(" need you", "개 확인 필요"))
                } else {
                    label.to_owned()
                })
                .child(div().ty((13., 20., 500.)).child(label))
                .children(count(waiting, false, c))
                .on_click(cx.listener(move |a, _, _, cx| {
                    if listed {
                        a.view.product.panel = Some(!panel);
                        cx.notify();
                    } else {
                        a.reply("", "new_issue", cx);
                    }
                }));
            header = header.child(control(
                button,
                self.theme().customize(|t| t.card = c.muted.into()),
                ButtonVariant::Outline,
                "button",
            ));
        }
        let settings = r.settings_href.clone();
        header
            .child(self.room_icon(
                "room-settings",
                icons::SLIDERS_HORIZONTAL,
                self.tr("Room settings", "대화방 설정"),
                phone,
                cx,
                move |a, cx| a.follow(&settings, cx),
            ))
            .probe("v-bar")
    }

    fn room_icon(
        &self,
        id: &'static str,
        path: &'static str,
        label: &'static str,
        phone: bool,
        cx: &Cx,
        click: impl Fn(&mut Desktop, &mut Cx) + 'static,
    ) -> AnyElement {
        let name = match id {
            "back-to-rooms" => "v-phone",
            "close-panel" => "v-cover-only",
            _ => "button",
        };
        let button = Button::new(id)
            .theme(self.theme())
            .variant(ButtonVariant::Ghost)
            .aria_label(label)
            .size(if phone {
                ButtonSize::IconLg
            } else {
                ButtonSize::IconSm
            })
            .icon(icon(path, 16., self.palette().sub))
            .on_click(cx.listener(move |a, _, _, cx| click(a, cx)));
        div().flex_none().rounded_full().child(button).probe(name)
    }

    fn room_panel(&self, r: &RoomProps, width: f32, cx: &Cx) -> Div {
        let phone = width <= 820.;
        let c = self.palette();
        let title = self.tr("Issues in this room", "이 대화방의 이슈");
        let mut bar = row()
            .flex_none()
            .h(px(64.))
            .pl(px(S5))
            .pr(px(if phone { S2 } else { S3 }))
            .child(div().min_w_0().flex_1().ty(HEADING).words("h2", title));
        if r.on_new {
            bar = bar.child(self.room_icon(
                "new-panel-issue",
                icons::PLUS,
                self.tr("New issue", "새 이슈"),
                phone,
                cx,
                |a, cx| a.reply("", "new_issue", cx),
            ));
        }
        if width <= 1180. {
            bar = bar.child(self.room_icon(
                "close-panel",
                icons::X,
                self.tr("Close issues", "이슈 닫기"),
                phone,
                cx,
                |a, cx| {
                    a.view.product.panel = Some(false);
                    cx.notify();
                },
            ));
        }
        let mut panel = grow()
            .gap(px(S4))
            .px(px(S3))
            .pb(px(S5))
            .id("room-panel")
            .overflow_y_scroll();
        for (group, label) in [
            ("needs_you", self.tr("Needs you", "확인 필요")),
            ("working", self.tr("Working", "작업 중")),
            ("next", self.tr("Next", "다음")),
            ("done", self.tr("Done", "완료")),
        ] {
            let mut issues = r.issues.iter().filter(|i| i.group == group).peekable();
            if issues.peek().is_none() {
                continue;
            }
            panel = panel.child(
                col()
                    .flex_none()
                    .child(
                        div()
                            .ty(TINY)
                            .text_color(c.sub)
                            .px(px(S3))
                            .pb(px(S1))
                            .words("h3", label),
                    )
                    .children(issues.map(|i| issue_link(i, "panel", c, cx))),
            );
        }
        if r.issues_partial {
            panel = panel.child(div().ty(QUIET).text_color(c.sub).px(px(S3)).words(
                "v-quiet",
                self.tr("Only recent issues are listed.", "최근 이슈만 표시합니다."),
            ));
        }
        col().child(bar.probe("v-bar")).child(
            panel
                .child(
                    div()
                        .ty(QUIET)
                        .text_color(c.sub)
                        .px(px(S3))
                        .mt_auto()
                        .words("v-place", r.place.clone()),
                )
                .probe("v-panel"),
        )
    }
}
