use super::*;
use charlotte_gpui::{
    TextareaState, Theme,
    labs::{AgentChat, AgentReply, BubbleStyle, ChatComposer, ChatStyle},
};
use gpui_component::ElementExt;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::{Duration, Instant},
};

fn body_text(parts: &[TextPart]) -> String {
    parts
        .iter()
        .map(|p| match p {
            TextPart::Text(t) => t.clone(),
            TextPart::Mention { mention } => format!("@{}", mention.name),
        })
        .collect()
}

// AgentChat takes a bounded pixel height. Give the native control the full
// flex slot during prepaint, even on the first frame of a pane transition.
fn fit_log(log: AgentChat, before: Rc<Cell<Bounds<Pixels>>>) -> AnyElement {
    // AgentChat sizes the user label at .875rem. Scope that scale to
    // its tree, and keep the web's pixel insets and line boxes.
    let rem = Some(px(BODY.0 / 0.875));
    canvas(
        move |bounds, w, cx| {
            let mut panel = log.height(bounds.size.height.into()).into_any_element();
            w.with_rem_size(rem, |w| {
                panel.prepaint_as_root(
                    bounds.origin,
                    bounds.size.map(AvailableSpace::Definite),
                    w,
                    cx,
                )
            });
            panel
        },
        move |bounds, mut panel, w, cx| {
            let _ = (bounds, &before);
            #[cfg(feature = "specimen")]
            {
                let mut log = bounds;
                log.size.height = before.get().top() - bounds.top();
                probe::capture::observed("v-log", log, StyleRefinement::default(), None);
            }
            w.with_rem_size(rem, |w| panel.paint(w, cx));
        },
    )
    .flex_1()
    .min_h_0()
    .w_full()
    .into_any_element()
}

fn bubble_padding() -> Edges<Pixels> {
    Edges {
        left: px(S4),
        right: px(S4),
        ..px(S3).into()
    }
}

#[cfg(feature = "specimen")]
struct ChatBounds {
    before: Rc<Cell<Bounds<Pixels>>>,
    after: Rc<Cell<Bounds<Pixels>>>,
    note: Rc<Cell<Bounds<Pixels>>>,
    prompts: std::collections::HashMap<ElementId, String>,
}

fn foot(phone: bool) -> Div {
    col()
        .flex_none()
        .gap(px(S2))
        .w_full()
        .max_w(px(760. + 2. * S5))
        .mx_auto()
        .px(px(if phone { S3 } else { S5 }))
        .pb(px(S3))
}

impl Desktop {
    pub(super) fn details(&self, m: &Message, w: &mut Window, cx: &mut Cx) -> Vec<AnyElement> {
        let c = self.palette();
        let mut items = Vec::new();
        if let Some(code) = &m.code {
            items.push(
                div()
                    .w_full()
                    .max_w(px(560.))
                    .flex()
                    .child(
                        div()
                            .min_w_0()
                            .max_w_full()
                            .id(SharedString::from(format!("code-{}", m.id)))
                            .focusable()
                            .tab_stop(true)
                            .overflow_x_scroll()
                            .px(px(S4))
                            .py(px(10.))
                            .border_1()
                            .border_color(c.border)
                            .rounded(px(R2))
                            .ty(TINY)
                            .font_family(MONO)
                            .whitespace_nowrap()
                            .child(selectable(code.clone().into()))
                            .probe("v-code"),
                    )
                    .into_any_element(),
            );
        }
        if let Some(l) = &m.link {
            items.push(
                text_link(
                    div().when(issue::phone(w), |d| {
                        d.min_w(px(44.)).min_h(px(44.)).flex().items_center()
                    }),
                    &l.href,
                    format!("link-{}", m.id),
                    c,
                    cx,
                )
                .words("v-link", l.label.clone()),
            );
        }
        if !m.issues.is_empty() {
            items.push(
                col()
                    .w_full()
                    .max_w(px(440.))
                    .p(px(S1))
                    .border_1()
                    .border_color(c.border)
                    .rounded(px(R2 + S1))
                    .children(m.issues.iter().map(|i| issue_link(i, &m.id, c, cx)))
                    .probe("v-card"),
            );
        }
        items.extend(self.answer(&m.id, &m.replies, m.feedback.as_deref(), false, w, cx));
        if let Some(text) = &m.problem {
            items.push(self.issue_problem("message", text));
        }
        if let Some(text) = &m.delivery {
            items.push(
                div()
                    .ty(QUIET)
                    .text_color(c.sub)
                    .words("v-quiet", text.clone()),
            );
        }
        items
    }

    fn agent_message(&self, m: &Message, fresh: bool, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let c = self.palette();
        let agents =
            m.to.iter()
                .filter(|p| p.kind != "human")
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
        let mut title = m.from.name.clone();
        let mut by = row()
            .ty(QUIET)
            .text_color(c.sub)
            .gap(px(3.25))
            .flex_wrap()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(c.ink)
                    .child(m.from.name.clone()),
            );
        if !agents.is_empty() {
            let arrow = format!("→ {agents}");
            title.push_str(&format!(" {arrow}"));
            by = by.child(arrow);
        }
        if let Some(i) = &m.source {
            let label = if self.ko {
                format!("#{}에서", i.number)
            } else {
                format!("in #{}", i.number)
            };
            title.push_str(&format!(" {label}"));
            by = by.child(
                text_link(
                    row().h(px(15.)).when(issue::phone(w), |d| {
                        d.h(px(44.)).min_w(px(44.)).my(px(-12.))
                    }),
                    &i.href,
                    format!("source-{}", m.id),
                    c,
                    cx,
                )
                .words("a", label),
            );
        }
        by = by.child(time(self.ko, m.at, false, m.at, c));
        let by = if agents.is_empty() {
            by.probe("v-quiet")
        } else {
            by.measure(
                "v-quiet",
                Some(format!("{title} {}", clock(self.ko, m.at)).into()),
                None,
            )
        };
        // Charlotte invokes the renderer when the first paced prefix is
        // actually shown. Cards follow that instant, even across a save.
        let (animated, answered) = w
            .use_keyed_state(
                SharedString::from(format!("answered-{}", m.display_id())),
                cx,
                |_, cx| {
                    (
                        ((fresh && m.replies.is_empty()) || m.streaming) && !cx.reduce_motion(),
                        Rc::new(Cell::new(None::<Instant>)),
                    )
                },
            )
            .read(cx)
            .clone();
        let mut said = col().flex_1().items_start().gap(px(6.)).child(by);
        if !m.body.is_empty() || m.streaming {
            let text = rich_text(&m.body);

            let corners = Corners {
                top_left: px(6.),
                ..px(R3).into()
            };
            let started = answered.clone();
            let reply = AgentReply::new("reply", (!text.text.is_empty()).then_some(text.text))
                .theme(self.theme())
                .fresh(animated)
                .streaming(m.streaming)
                .style(BubbleStyle {
                    thinking: Some(c.sub.into()),
                    background: Some(c.muted.into()),
                    foreground: Some(c.ink.into()),
                    padding: Some(bubble_padding()),
                    width_fraction: 1.,
                    max_width: Some(px(560.)),
                    line_height: Some(px(21.)),
                    corners,
                })
                .render_with_fades(move |value, fades| {
                    if started.get().is_none() && !value.is_empty() {
                        started.set(Some(Instant::now()));
                    }
                    let mentions = text
                        .highlights
                        .into_iter()
                        .filter(|(r, _)| r.end <= value.len());
                    Selectable {
                        text: value.clone(),
                        highlights: combine_highlights(mentions, fades).collect(),
                    }
                });
            // The animated shell measures against its entire available
            // line. Intrinsic sizing would lock it to the initial dots.
            said = if animated {
                said.child(div().w_full().child(reply))
            } else {
                said.child(
                    div()
                        .min_w_0()
                        .max_w_full()
                        .rounded(px(R3))
                        .rounded_tl(px(6.))
                        .child(reply)
                        .probe("v-bubble"),
                )
            };
        }
        let mut details = self.details(m, w, cx);
        if !cx.reduce_motion()
            && animated
            && m.replies.is_empty()
            && !m.body.is_empty()
            && (!m.issues.is_empty() || m.feedback.is_some())
        {
            let index = usize::from(m.code.is_some()) + usize::from(m.link.is_some());
            let elapsed = answered
                .get()
                .map_or(0., |t| t.elapsed().as_secs_f32() * 1000. - 120.);
            if elapsed < 260. {
                w.request_animation_frame();
                let opacity = charlotte_gpui::motion::cubic_bezier(
                    (elapsed / 200.).clamp(0., 1.),
                    [0.25, 0.1, 0.25, 1.],
                );
                let rise = 1.
                    - charlotte_gpui::motion::cubic_bezier(
                        (elapsed / 260.).clamp(0., 1.),
                        [0.2, 0.78, 0.24, 1.],
                    );
                let count = usize::from(!m.issues.is_empty()) + usize::from(m.feedback.is_some());
                for (offset, detail) in details.iter_mut().skip(index).take(count).enumerate() {
                    let item = std::mem::replace(detail, div().into_any_element());
                    *detail = div()
                        .when(offset == 0 && !m.issues.is_empty(), |d| d.w_full())
                        .relative()
                        .top(px(6. * rise))
                        .opacity(opacity)
                        .child(item)
                        .into_any_element();
                }
            }
        }
        let said = said.children(details).probe("v-said");
        let theirs = div()
            .flex()
            .min_w_0()
            .gap(px(S3))
            .ty(BODY)
            .child(avatar(&m.from, 36., c))
            .child(said)
            .probe("v-theirs");
        div()
            .id("turn")
            .role(Role::Article)
            .aria_label(format!("{} {}", m.from.name, role(self.ko, &m.from)))
            .child(theirs)
            .probe("agent-chat-turn")
    }

    fn exchange(
        &mut self,
        e: &Exchange,
        handle: &charlotte_gpui::labs::ChatScrollHandle,
        reading: Entity<bool>,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let c = self.palette();
        let id = e.id.clone();
        let phone = issue::phone(w);
        let open = self.view.product.chat.exchanges.contains(&id);
        let t = self.travel(&format!("exchange-{id}"), f32::from(open), w, cx);
        // Opening a transcript is a request to read it in place. Pin
        // the reader for this expansion only, never for new replies.
        let bookmark = w.use_keyed_state(SharedString::from(format!("read-{id}")), cx, |_, _| {
            None::<charlotte_gpui::labs::ChatPosition>
        });
        if open && let Some(pos) = bookmark.read(cx).clone() {
            handle.restore(pos);
            if t >= 1. {
                bookmark.update(cx, |pos, _| *pos = None);
            }
        }
        let scroll = handle.clone();
        let n = e.lines.len();
        let caption = if self.ko {
            format!("이야기 {n}개")
        } else {
            format!("{n} messages")
        };
        let arrow = vector(icons::CHEVRON_DOWN, 24., 2., 16., c.ink)
            .with_transformation(Transformation::rotate(radians(t * std::f32::consts::PI)))
            .probe("icon");
        let more = row()
            .flex_none()
            .gap(px(2.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(caption.clone())
            .child(arrow)
            .measure("v-more", Some(caption.clone().into()), None);
        let button = row()
            .min_h(px(if phone { 44. } else { 40. }))
            .max_w_full()
            .py(px(S1))
            .pl(px(6.))
            .pr(px(S3))
            .rounded(px(if phone { R2 } else { PILL }))
            .ty(QUIET)
            .id("exchange")
            .role(Role::Button)
            .aria_expanded(open)
            .aria_label(format!("{} {caption}", e.summary))
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .focus_visible(|s| s.border_2().border_color(c.ink))
            .hover(move |s| s.bg(c.muted))
            .on_click(cx.listener(move |app, _, _, cx| {
                let exchanges = &mut app.view.product.chat.exchanges;
                let opening = !exchanges.remove(&id);
                reading.update(cx, |active, _| *active = opening);
                if opening {
                    exchanges.insert(id.clone());
                    bookmark.update(cx, |pos, _| *pos = scroll.position_with_gap());
                }
                cx.notify();
            }))
            .child(faces(&e.people, 26., c))
            .child(div().min_w_0().child(e.summary.clone()))
            .child(more)
            .probe("button");
        let mut exchange = col()
            .ml(px(if phone { 0. } else { 42. }))
            .child(div().flex().child(button));
        if t > 0. || open {
            let mut lines = col()
                .flex_none()
                .gap(px(S3))
                .ml(px(19.))
                .pl(px(S4))
                .border_l_2()
                .border_color(c.line);
            for line in &e.lines {
                let number = format!("#{}", line.issue.number);
                let label = format!("{} → {} {number}", line.from.name, line.to.name);
                let author = row()
                    .gap(px(3.25))
                    .ty(QUIET)
                    .text_color(c.sub)
                    .h(px(15.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c.ink)
                            .child(line.from.name.clone()),
                    )
                    .child(format!("→ {}", line.to.name))
                    .child(
                        text_link(
                            row().h(px(15.)).when(issue::phone(w), |d| {
                                d.h(px(44.)).min_w(px(44.)).my(px(-12.))
                            }),
                            &line.issue.href,
                            format!("exchange-{}", line.id),
                            c,
                            cx,
                        )
                        .words("a", number),
                    )
                    .measure("v-quiet", Some(label.into()), None);
                lines = lines.child(
                    col()
                        .id(SharedString::from(line.id.clone()))
                        .child(row().h(px(22.)).child(author))
                        .child(div().ty(TEXT).child(says(&line.body, c))),
                );
            }
            let height = w
                .use_keyed_state(
                    SharedString::from(format!("height-{}", e.id)),
                    cx,
                    |_, _| Rc::new(Cell::new(px(0.))),
                )
                .read(cx)
                .clone();
            let fold = col()
                .overflow_hidden()
                .opacity(t.clamp(0., 1.))
                .when(t < 1., |d| d.h(height.get() * t))
                .on_children_prepainted(move |b, _, _| {
                    if let Some(b) = b.first() {
                        height.set(b.size.height)
                    }
                })
                .child(col().flex_none().pt(px(S2)).child(lines))
                .probe("v-fold");
            exchange = exchange.child(fold);
        }
        exchange.probe("v-exchange")
    }

    pub(super) fn conditions(&self, load: &Load, w: &mut Window, cx: &mut Cx) -> Vec<AnyElement> {
        let c = self.palette();
        let notice = || {
            row()
                .flex_wrap()
                .gap_x(px(S3))
                .gap_y(px(S2))
                .min_h(px(48.))
                .py(px(6.))
                .pl(px(S4))
                .pr(px(S2))
                .rounded(px(R3))
                .bg(c.muted)
                .ty(QUIET)
        };
        let mut out = Vec::new();
        for n in &load.notices {
            let mut d = notice()
                .id(SharedString::from(format!("notice-{}", n.id)))
                .role(Role::Status)
                .child(
                    div()
                        .flex_grow(1.)
                        .flex_basis(px(200.))
                        .child(n.text.clone()),
                );
            if let Some(l) = &n.link {
                d = d.child(
                    text_link(
                        row().p(px(S2)).when(issue::phone(w), |d| {
                            d.min_w(px(44.)).min_h(px(44.)).justify_center()
                        }),
                        &l.href,
                        format!("notice-link-{}", n.id),
                        c,
                        cx,
                    )
                    .words("v-link", l.label.clone()),
                );
            }
            if let Some(action) = &n.action {
                d = d.child(self.waiting_replies(&n.id, std::slice::from_ref(action), w, cx));
            }
            out.push(d.probe("v-notice"));
        }
        if let Some(problem) = &load.problem {
            let mut d = notice().child(div().flex_1().child(self.issue_problem("load", problem)));
            if load.on_retry {
                let button = Button::new("load-retry")
                    .size(issue::small_size(w))
                    .aria_label(self.tr("Retry", "다시 시도"))
                    .child(
                        div()
                            .ty((13., 20., 500.))
                            .child(self.tr("Retry", "다시 시도")),
                    )
                    .on_click(cx.listener(|a, _, _, cx| a.reply("", "retry", cx)));
                d = d.child(control(
                    button,
                    self.theme().customize(|t| t.card = c.bg.into()),
                    ButtonVariant::Outline,
                    "button",
                ));
            }
            out.push(d.probe("v-notice"));
        }
        out
    }

    pub(super) fn earlier(&self, load: &Load, w: &mut Window, cx: &mut Cx) -> Option<AnyElement> {
        self.earlier_for(load, "comments", w, cx)
    }
    pub(super) fn earlier_for(
        &self,
        load: &Load,
        stream: &str,
        w: &Window,
        cx: &Cx,
    ) -> Option<AnyElement> {
        if load.earlier.is_empty() {
            return None;
        }
        let c = self.palette();
        let mut d = row()
            .flex_none()
            .flex_wrap()
            .justify_center()
            .py(px(S2))
            .px(px(S4));
        for p in &load.earlier {
            if p.on_load {
                let id = format!("{stream}:{}", p.id);
                let button = Button::new(SharedString::from(id.clone()))
                    .size(issue::small_size(w))
                    .aria_label(p.label.clone())
                    .child(div().ty((13., 20., 500.)).child(p.label.clone()))
                    .disabled(p.busy)
                    .on_click(cx.listener(move |a, _, _, cx| a.reply(&id, "older", cx)));
                d = d.child(control(
                    button,
                    self.theme().customize(|t| t.card = c.muted.into()),
                    ButtonVariant::Outline,
                    "button",
                ));
            } else {
                d = d.child(
                    div()
                        .ty(QUIET)
                        .text_color(c.sub)
                        .words("v-quiet", p.label.clone()),
                );
            }
        }
        Some(d.probe("v-earlier"))
    }

    fn live_line(&self, live: &Option<String>, cx: &Cx) -> AnyElement {
        let c = self.palette();
        let d = row()
            .min_h(px(20.))
            .ty(QUIET)
            .text_color(c.sub)
            .id("chat-live")
            .role(Role::Status);
        let Some(text) = live else {
            return d.probe("v-live");
        };
        let mut dots = row().gap(px(3.)).flex_none();
        for i in 0usize..3 {
            let dot = div().size(px(6.)).rounded_full().bg(c.thread);
            dots = if cx.reduce_motion() {
                dots.child(dot)
            } else {
                dots.child(dot.with_animation(
                    ("working", i),
                    Animation::new(Duration::from_millis(1400)).repeat(),
                    move |d, t| {
                        let t = (t - i as f32 / 7.).rem_euclid(1.);
                        let ease =
                            |v| charlotte_gpui::motion::cubic_bezier(v, [0.25, 0.1, 0.25, 1.]);
                        let light = if t < 0.3 {
                            ease(t / 0.3)
                        } else if t < 0.6 {
                            1. - ease((t - 0.3) / 0.3)
                        } else {
                            0.
                        };
                        d.opacity(0.35 + 0.65 * light)
                    },
                ))
            };
        }
        d.child(dots.probe("v-dots")).words("v-live", text.clone())
    }

    fn chat_theme(
        &self,
        composer: &ComposerProps,
        field: &Entity<TextareaState>,
        cx: &Cx,
    ) -> Theme {
        let c = self.palette();
        let disabled = composer.state != "ready" || field.read(cx).value(cx).trim().is_empty();
        self.theme().customize(|t| {
            t.primary = if disabled { c.muted } else { c.ink }.into();
            t.primary_foreground = if disabled { c.sub } else { c.bg }.into();
            t.card = gpui::transparent_black();
            t.border = c.line.into();
            t.ring = c.ink.into();
        })
    }

    pub(super) fn conversation(
        &mut self,
        id: &str,
        pane: &Pane,
        now: i64,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        self.chat_pane(id, pane, now, "log", w, cx)
    }

    pub(super) fn chat_pane(
        &mut self,
        id: &str,
        pane: &Pane,
        now: i64,
        stream: &'static str,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let c = self.palette();
        let phone = issue::phone(w);
        let key = format!("{stream}:{id}");
        let editor_key = self
            .view
            .product
            .chat
            .editor_key
            .as_deref()
            .unwrap_or(&key)
            .to_owned();
        let field = self.chat_field(&editor_key, &pane.composer, w, cx);
        if stream == "room" {
            self.view.product.chat.room_draft = Some(field.clone());
        }
        let handle = self
            .view
            .product
            .chat
            .scrolls
            .entry(key.clone())
            .or_default()
            .clone();
        if !pane.items.is_empty() {
            w.use_keyed_state(SharedString::from(format!("restore-{key}")), cx, |_, _| {
                if let Some(pos) = handle.position_with_gap() {
                    handle.restore(pos);
                }
            });
        }
        let first = w.use_keyed_state(SharedString::from(format!("first-{key}")), cx, |_, _| {
            None::<HashSet<String>>
        });
        // A page can arrive after one or more empty polls. Remember the first
        // actual timeline, not the day labels, loading state or older pages.
        let initial = !pane.items.is_empty() && first.read(cx).is_none();
        if initial {
            first.update(cx, |known, _| {
                *known = Some(
                    pane.items
                        .iter()
                        .map(|i| i.display_id().to_owned())
                        .collect(),
                )
            });
        }
        // An expansion alone is not a scroll away from the tail. As on
        // the web, offer the jump again on a scroll or a new last item.
        let tail = pane.items.last().map_or("", TimelineItem::display_id);
        let reading = w.use_keyed_state(
            SharedString::from(format!("reading-{key}-{tail}")),
            cx,
            |_, _| false,
        );
        let mut after_known = false;
        let mut log = AgentChat::new(
            SharedString::from(key.clone()),
            self.chat_theme(&pane.composer, &field, cx),
        )
        .scroll_handle(&handle)
        .tail_motion(true)
        .flight_from_form(c.card.into())
        .style(ChatStyle {
            insets: Some(Edges {
                top: px(S2),
                bottom: px(S3),
                left: px(if phone { S4 } else { S5 }),
                right: px(if phone { S4 } else { S5 }),
            }),
            max_width: px(760.),
            row_gap: Some(px(18.)),
            top_fade: false,
            jump: (!*reading.read(cx)).then_some(point(px(0.).into(), px(S3).into())),
            selectable: true,
            user: BubbleStyle {
                background: Some(c.you.into()),
                corners: Corners {
                    bottom_right: px(6.),
                    ..px(R3).into()
                },
                padding: Some(bubble_padding()),
                foreground: Some(c.ink.into()),
                width_fraction: 0.82,
                max_width: Some(px(560.)),
                line_height: Some(px(21.)),
                ..Default::default()
            },
            ..Default::default()
        });
        let before = Rc::new(Cell::new(Bounds::default()));
        let after = Rc::new(Cell::new(Bounds::default()));
        let note_bounds = Rc::new(Cell::new(Bounds::default()));
        let origin = Rc::new(Cell::new(Point::default()));
        let recipient = self.recipient(&pane.composer, w, cx);
        let form_style = composer::style(c, w, false);
        log = log
            .composer_style(form_style)
            .composer_appearance(self.composer_appearance(&editor_key));
        #[cfg(feature = "specimen")]
        {
            let observer = self.editor_observer(
                &editor_key,
                &pane.composer,
                form_style,
                Some(ChatBounds {
                    before: before.clone(),
                    after: after.clone(),
                    note: note_bounds.clone(),
                    prompts: pane
                        .items
                        .iter()
                        .filter_map(|item| match item {
                            TimelineItem::Message(m) if m.from.kind == "human" => Some((
                                ElementId::from(SharedString::from(m.id.clone())),
                                body_text(&m.body),
                            )),
                            _ => None,
                        })
                        .collect(),
                }),
                cx,
            );
            log = log.observe_bounds(&observer);
        }
        if let Some(to) = recipient {
            log = log.leading(to);
        }
        if pane.items.is_empty() && pane.load.problem.is_none() {
            if pane.load.loading {
                if let Some(loading) = self.load_indicator(
                    format!("chat-loading-{key}"),
                    self.tr("Loading messages…", "메시지 불러오는 중…"),
                    w,
                    cx,
                ) {
                    log = log.metadata("loading", loading);
                }
            } else {
                log = log.metadata(
                    "empty",
                    div().ty(QUIET).text_color(c.sub).text_center().words(
                        "v-empty",
                        self.tr("Send your first message.", "첫 메시지를 보내세요."),
                    ),
                );
            }
        }
        let sent = self.view.sent.get(&key).map(|s| s.message.id.clone());
        let mut day = None;
        let mut occurrences = HashMap::<String, usize>::new();
        let mut previous_event = false;
        for item in &pane.items {
            let known = first
                .read(cx)
                .as_ref()
                .is_some_and(|set| set.contains(item.display_id()));
            let fresh = after_known && !known;
            after_known |= known;
            let at = match item {
                // The temporary prompt has no day header until it is saved.
                TimelineItem::Message(m) if sent.as_ref() == Some(&m.id) => None,
                TimelineItem::Message(m) => Some(m.at),
                TimelineItem::Event(e) => Some(e.at),
                _ => None,
            };
            if let Some(at) = at {
                let label = day_label(self.ko, at, now);
                if day.as_ref() != Some(&label) {
                    day = Some(label.clone());
                    // The web applies text-transform to ::first-letter only.
                    let mut painted = label.clone();
                    if let Some(initial) = painted.get_mut(..1) {
                        initial.make_ascii_uppercase();
                    }
                    let text = StyledText::new(painted);
                    let layout = text.layout().clone();
                    previous_event = false;
                    // Outstanding turns may return to a previous day. Its
                    // separators stay distinct even if the first row changes.
                    let occurrence = occurrences.entry(label.clone()).or_default();
                    *occurrence += 1;
                    log = log.metadata(
                        SharedString::from(format!("day-{label}-{occurrence}")),
                        div().child(
                            div()
                                .ty(QUIET)
                                .text_color(c.sub)
                                .text_center()
                                .child(text)
                                .measure("v-day", Some(label.into()), Some(layout)),
                        ),
                    );
                }
            }
            let event = matches!(item, TimelineItem::Event(_));
            let gap = if event && previous_event {
                S1 - 18.
            } else {
                0.
            };
            previous_event = event;
            let custom = |content| div().ty(BODY).mt(px(gap)).child(content);
            match item {
                TimelineItem::Message(m) if m.from.kind == "human" => {
                    let agents: Vec<_> = m.to.iter().filter(|p| p.kind != "human").collect();
                    let recipient = agents.iter().any(|p| p.kind == "worker").then(|| {
                        let names = agents
                            .iter()
                            .map(|p| p.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ");
                        let to = if self.ko {
                            format!("{names}에게")
                        } else {
                            format!("To {names}")
                        };
                        div()
                            .flex()
                            .justify_end()
                            .pb(px(6.))
                            .child(div().ty(QUIET).text_color(c.sub).words("v-quiet", to))
                            .into_any_element()
                    });
                    let details = self.details(m, w, cx);
                    // Keep a slot under the sent prompt. On receipt, its
                    // details unfold without re-mounting the flying message.
                    let slot = w.use_keyed_state(
                        SharedString::from(format!("under-{}", m.id)),
                        cx,
                        |_, _| {
                            (
                                details.is_empty(),
                                None::<Instant>,
                                Rc::new(Cell::new(px(0.))),
                            )
                        },
                    );
                    let (shown, height) = slot.update(cx, |(empty, start, height), cx| {
                        if *empty && !details.is_empty() {
                            *start = Some(Instant::now());
                        }
                        *empty = details.is_empty();
                        let shown = if cx.reduce_motion() {
                            *start = None;
                            1.
                        } else {
                            start.map_or(1., |t| motion::spring(t.elapsed()))
                        };
                        (shown, height.clone())
                    });
                    if shown < 1. {
                        w.request_animation_frame();
                    }
                    let under = (!details.is_empty()).then(|| {
                        col()
                            .when(shown < 1., |d| {
                                d.h(height.get() * shown).opacity(shown).overflow_hidden()
                            })
                            .on_children_prepainted(move |b, _, _| {
                                if let Some(b) = b.first() {
                                    height.set(b.size.height)
                                }
                            })
                            .child(
                                col()
                                    .flex_none()
                                    .pt(px(6.))
                                    .gap(px(6.))
                                    .items_end()
                                    .children(details),
                            )
                            .into_any_element()
                    });
                    log = log.user_group(
                        SharedString::from(m.id.clone()),
                        body_text(&m.body),
                        m.delivery.is_some(),
                        recipient,
                        under,
                    );
                }
                TimelineItem::Message(m) => {
                    log = log.turn(
                        SharedString::from(m.display_id().to_owned()),
                        custom(self.agent_message(m, fresh, w, cx)),
                    )
                }
                TimelineItem::Exchange(e) => {
                    log = log.metadata(
                        SharedString::from(e.id.clone()),
                        custom(self.exchange(e, &handle, reading.clone(), w, cx)),
                    )
                }
                TimelineItem::Event(e) => {
                    let event = row()
                        .justify_center()
                        .ty(QUIET)
                        .text_color(c.sub)
                        .when_some(e.status.as_deref(), |d, status_name| {
                            d.child(status(status_name, c, false))
                        })
                        .child(
                            row()
                                .gap(px(3.25))
                                .child(event_text(e, c, cx))
                                .child("·")
                                .child(time(self.ko, e.at, false, now, c)),
                        )
                        .probe("v-event");
                    log = log.metadata(SharedString::from(e.id.clone()), custom(event));
                }
            }
        }
        if initial {
            log = log.history_len(usize::MAX);
        }
        if let Some(target) = self.view.flight_targets.remove(&key) {
            log = log.flight_target(target);
        }
        if stream == "log" {
            let edge = self.view.product.chat.footer.clone();
            log = log.before_composer(
                canvas(move |b, _, _| edge.set(b.top()), |_, _, _, _| {})
                    .h(px(0.))
                    .mt(px(-self.view.product.chat.rise))
                    .flex_none(),
            );
        }
        let measure = before.clone();
        let mut top = foot(phone)
            .pb(px(S2))
            .ty(BODY)
            .child(self.live_line(&pane.live, cx))
            .children(self.conditions(&pane.load, w, cx));
        if let Some(problem) = &pane.composer.problem {
            top = top.child(self.issue_problem("composer", problem));
        }
        let anchor = origin.clone();
        log = log.before_composer(top.on_prepaint(move |b, _, _| {
            anchor.set(point(
                b.left() + px(if phone { S3 } else { S5 }),
                b.bottom(),
            ));
            measure.set(b);
        }));
        let log = self.attach_composer(log, &field, &pane.composer, stream, cx);
        let note = foot(phone)
            .child(
                div()
                    .on_prepaint(move |b, _, _| note_bounds.set(b))
                    .child(self.note(&pane.composer)),
            )
            .on_prepaint(move |b, _, _| after.set(b));
        let editor = self.with_mentions(
            grow().relative().child(fit_log(log, before)),
            origin,
            &field,
            &pane.composer,
            w,
            cx,
        );
        grow()
            .relative()
            .id(SharedString::from(format!("chat-{key}")))
            .on_scroll(cx.listener(move |_, _, _, cx| {
                if *reading.read(cx) {
                    reading.update(cx, |active, _| *active = false);
                    cx.notify();
                }
            }))
            .role(Role::Region)
            .aria_label(if stream == "room" {
                self.tr("Messages", "메시지")
            } else {
                self.tr("Work log", "작업 로그")
            })
            .children(self.earlier_for(&pane.load, stream, w, cx))
            .child(editor)
            .child(note)
            .into_any_element()
    }

    #[cfg(feature = "specimen")]
    fn editor_observer(
        &self,
        key: &str,
        props: &ComposerProps,
        style: charlotte_gpui::labs::ComposerStyle,
        edges: Option<ChatBounds>,
        cx: &Cx,
    ) -> charlotte_gpui::BoundsObserver {
        use charlotte_gpui::Part;
        use probe::capture::observed;
        let c = self.palette();
        let (hint, field) = &self.view.product.chat.drafts[key];
        let corners = self.composer_appearance(key).form_corners;
        let value = field.read(cx).value(cx);
        let disabled = props.state != "ready" || value.trim().is_empty();
        let label = if value.is_empty() {
            hint.clone()
        } else {
            value.to_string()
        };
        charlotte_gpui::BoundsObserver::new(move |part, b| {
            let base = StyleRefinement::default();
            match part {
                Part::PromptGroup(_) => observed("v-mine", b, base, None),
                Part::Prompt(id) => observed(
                    "agent-user-message",
                    b,
                    base.bg(c.you)
                        .rounded(px(R3))
                        .rounded_br(px(6.))
                        .ty((BODY.0, 21., 400.))
                        .text_color(c.ink)
                        .py(bubble_padding().top)
                        .px(bubble_padding().left),
                    edges.as_ref().and_then(|e| e.prompts.get(&id)).cloned(),
                ),
                Part::Composer => {
                    if let Some(edges) = &edges {
                        let foot = edges.before.get().union(&edges.after.get());
                        observed("v-compose", b.union(&edges.note.get()), base.clone(), None);
                        observed("v-foot", foot, base.clone(), None);
                    }
                    observed(
                        "v-box",
                        b,
                        base.rounded(style.corners.top_left)
                            .border_1()
                            .border_color(c.line),
                        None,
                    );
                }
                Part::ComposerForm => observed(
                    "agent-chat-composer",
                    b,
                    base.rounded(corners.top_left),
                    None,
                ),
                Part::SendIcon => observed(
                    "icon",
                    b,
                    base.text_color(if disabled { c.sub } else { c.bg }),
                    None,
                ),
                Part::EditorContent => observed(
                    "textarea",
                    b,
                    base.ty((style.text_size.into(), style.line_height.into(), 400.))
                        .text_color(c.ink)
                        .py(style.editor_padding.unwrap_or_default().top),
                    Some(label.clone()),
                ),
                Part::Send => observed(
                    "button",
                    b,
                    base.bg(if disabled { c.muted } else { c.ink })
                        .rounded_full(),
                    None,
                ),
                _ => {}
            }
        })
    }

    pub(super) fn comment_foot(
        &mut self,
        id: &str,
        pane: &Pane,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let key = format!("comments:{id}");
        let field = self.chat_field(&key, &pane.composer, w, cx);
        let draft = field.clone();
        let send = cx.listener(move |a, text: &SharedString, w, cx| {
            draft.update(cx, |input, cx| input.set_value(text.clone(), w, cx));
            a.send_message("comments", text.clone(), draft.clone(), w, cx);
            cx.notify();
        });
        let style = composer::style(self.palette(), w, true);
        let composer = ChatComposer::new(
            SharedString::from(key.clone()),
            &field,
            move |text, w, cx| send(&text, w, cx),
        )
        .theme(self.chat_theme(&pane.composer, &field, cx))
        .style(style)
        .appearance(self.composer_appearance(&key))
        .sending(pane.composer.state != "ready");
        #[cfg(feature = "specimen")]
        let composer =
            composer.observe_bounds(&self.editor_observer(&key, &pane.composer, style, None, cx));
        let mut body = col().relative().flex_none();
        if let Some(problem) = &pane.composer.problem {
            body = body.child(self.issue_problem("composer", problem));
        }
        let origin = Rc::new(Cell::new(Point::default()));
        let anchor = origin.clone();
        body = body.child(
            div()
                .on_prepaint(move |b, _, _| anchor.set(b.origin))
                .child(composer),
        );
        let body = self
            .with_mentions(body, origin, &field, &pane.composer, w, cx)
            .child(self.note(&pane.composer))
            .probe("v-compose");
        foot(issue::phone(w))
            .children(self.conditions(&pane.load, w, cx))
            .child(body)
            .probe("v-foot")
    }
}

// Keep drag offsets in UTF-8, as returned by the actual shaped GPUI text.
// A selection lives with its parent message and can survive an appended delta.
struct Selection {
    focus: FocusHandle,
    start: usize,
    end: usize,
}

#[derive(IntoElement)]
pub(super) struct Selectable {
    text: SharedString,
    highlights: Vec<(std::ops::Range<usize>, HighlightStyle)>,
}

pub(crate) fn selectable(text: SharedString) -> impl IntoElement {
    Selectable {
        text,
        highlights: vec![],
    }
}

pub(super) fn rich_text(parts: &[TextPart]) -> Selectable {
    let mut text = String::new();
    let mut highlights = Vec::new();
    for part in parts {
        match part {
            TextPart::Text(plain) => text.push_str(plain),
            TextPart::Mention { mention } => {
                let start = text.len();
                text.push('@');
                text.push_str(&mention.name);
                highlights.push((
                    start..text.len(),
                    HighlightStyle {
                        font_weight: Some(FontWeight::SEMIBOLD),
                        ..Default::default()
                    },
                ));
            }
        }
    }
    Selectable {
        text: text.into(),
        highlights,
    }
}

impl RenderOnce for Selectable {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        use unicode_segmentation::UnicodeSegmentation;
        let state = w.use_state(cx, |_, cx| Selection {
            focus: cx.focus_handle(),
            start: 0,
            end: 0,
        });
        let s = state.read(cx);
        let range = s.start.min(s.end)..s.start.max(s.end);
        let selection =
            (!range.is_empty() && s.focus.is_focused(w) && self.text.get(range.clone()).is_some())
                .then(|| {
                    (
                        range.clone(),
                        HighlightStyle {
                            background_color: Some(rgb(0x508bea).opacity(0.3).into()),
                            ..Default::default()
                        },
                    )
                });
        let text = StyledText::new(self.text.clone()).with_highlights(combine_highlights(
            self.highlights.iter().cloned(),
            selection,
        ));
        let down = state.clone();
        let drag = state.clone();
        let layout = text.layout().clone();
        let text = probe::inline_mentions("v-mention", text, &self.text, self.highlights);
        let locate = move |p| layout.index_for_position(p).unwrap_or_else(|index| index);
        let start = locate.clone();
        let value = self.text.clone();
        div()
            .min_w_0()
            .id("select-text")
            .track_focus(&s.focus)
            .tab_stop(false)
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |event, w, cx| {
                let at = start(event.position);
                down.update(cx, |s, cx| {
                    s.focus.focus(w, cx);
                    s.start = if event.modifiers.shift { s.start } else { at };
                    s.end = at;
                    if event.click_count >= 3 {
                        s.start = 0;
                        s.end = value.len();
                    } else if event.click_count == 2
                        && let Some((i, word)) = value
                            .split_word_bound_indices()
                            .find(|(i, word)| (*i..*i + word.len()).contains(&at))
                    {
                        s.start = i;
                        s.end = i + word.len();
                    }
                    cx.notify();
                });
            })
            .on_mouse_move(move |event, w, cx| {
                if event.dragging() && drag.read(cx).focus.is_focused(w) {
                    let end = locate(event.position);
                    drag.update(cx, |s, cx| {
                        if s.end != end {
                            s.end = end;
                            cx.notify();
                        }
                    });
                }
            })
            .on_key_down(move |event, _, cx| {
                if !event.keystroke.modifiers.secondary(cx) {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "a" => state.update(cx, |s, cx| {
                        s.start = 0;
                        s.end = self.text.len();
                        cx.notify();
                    }),
                    "c" if !range.is_empty() => {
                        if let Some(text) = self.text.get(range.clone()) {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()))
                        }
                    }
                    _ => return,
                }
                cx.stop_propagation();
            })
            .child(text)
    }
}
