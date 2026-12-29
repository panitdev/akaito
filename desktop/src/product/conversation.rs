use super::*;
use charlotte_gpui::{
    TextareaState, Theme,
    labs::{AgentChat, ChatScrollHandle, StreamText},
};
use std::{cell::Cell, rc::Rc, time::Duration};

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
fn fit_log(log: AgentChat, width: Entity<Cell<f32>>) -> AnyElement {
    canvas(
        move |bounds, w, cx| {
            let available = f32::from(bounds.size.width);
            if width.read(cx).replace(available) != available {
                w.request_animation_frame();
            }
            let mut panel = log.height(bounds.size.height.into()).into_any_element();
            panel.prepaint_as_root(
                bounds.origin,
                bounds.size.map(AvailableSpace::Definite),
                w,
                cx,
            );
            panel
        },
        |_, mut panel, w, cx| panel.paint(w, cx),
    )
    .flex_1()
    .min_h_0()
    .w_full()
    .probe("v-log")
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
                link(
                    div().underline().when(issue::phone(w), |d| {
                        d.min_w(px(44.)).min_h(px(44.)).flex().items_center()
                    }),
                    &l.href,
                    format!("link-{}", m.id),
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
        if !m.replies.is_empty() {
            items.push(self.replies(&m.id, &m.replies, w, cx));
        }
        if let Some(text) = &m.feedback {
            items.push(
                div()
                    .ty(QUIET)
                    .text_color(c.sub)
                    .words("v-quiet", text.clone()),
            );
        }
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

    fn agent_message(&self, m: &Message, w: &mut Window, cx: &mut Cx) -> AnyElement {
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
                link(
                    row().h(px(15.)).underline(),
                    &i.href,
                    format!("source-{}", m.id),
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
        let mut said = col().flex_1().items_start().gap(px(6.)).child(by);
        if !m.body.is_empty() || m.streaming {
            let bubble = div()
                .ty(BODY)
                .min_w_0()
                .max_w_full()
                .px(px(S4))
                .py(px(10.))
                .rounded(px(R3))
                .rounded_tl(px(6.))
                .bg(c.muted);
            let bubble = if m.streaming || m.body.iter().all(|p| matches!(p, TextPart::Text(_))) {
                let text = body_text(&m.body);
                let hint = self.tr("Thinking", "생각 중");
                bubble.child(
                    StreamText::new("reply", text)
                        .streaming(m.streaming)
                        .render_with_fades(move |value, highlights| Selectable {
                            text: if value.is_empty() { hint.into() } else { value },
                            highlights,
                        }),
                )
            } else {
                bubble.child(says(&m.body, c))
            };
            said = said.child(
                div()
                    .w_full()
                    .max_w(px(560.))
                    .flex()
                    .child(bubble.probe("v-bubble")),
            );
        }
        let said = said.children(self.details(m, w, cx)).probe("v-said");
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
        scroll: &ChatScrollHandle,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let c = self.palette();
        let id = e.id.clone();
        let phone = issue::phone(w);
        let open = self.view.product.chat.exchanges.contains(&id);
        let t = self.travel(&format!("exchange-{id}"), f32::from(open), w, cx);
        // Expanding an exchange is a reading action. Preserve the visible
        // turn while its height changes instead of following the log's tail.
        let last = w.use_keyed_state(SharedString::from(format!("fold-{id}")), cx, |_, _| {
            Cell::new(t)
        });
        if last.read(cx).replace(t) != t
            && let Some(position) = scroll.position()
        {
            scroll.restore(position);
        }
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
                if !exchanges.remove(&id) {
                    exchanges.insert(id.clone());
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
                        link(
                            row().h(px(15.)).underline(),
                            &line.issue.href,
                            format!("exchange-{}", line.id),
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
                    link(
                        row()
                            .p(px(S2))
                            .underline()
                            .when(issue::phone(w), |d| d.min_h(px(44.))),
                        &l.href,
                        format!("notice-link-{}", n.id),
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
                        d.opacity(0.35 + 0.65 * (1. - (t - 0.3).abs() / 0.3).max(0.))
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
            t.card = c.bg.into();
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
        let field = self.chat_field(&key, &pane.composer, w, cx);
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
        w.use_keyed_state(SharedString::from(format!("restore-{key}")), cx, |_, _| {
            if !pane.items.is_empty()
                && let Some(pos) = handle.position()
            {
                handle.restore(pos);
            }
        });
        let first = w.use_keyed_state(SharedString::from(format!("first-{key}")), cx, |_, _| {
            Cell::new(false)
        });
        let mut log = AgentChat::new(
            SharedString::from(key.clone()),
            self.chat_theme(&pane.composer, &field, cx),
        )
        .scroll_handle(&handle);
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
        // AgentChat centers its rows at max-width 736px with 14px gutters.
        // Only add the remainder of v-log's inset to Akaito-owned children.
        let width = w.use_keyed_state(SharedString::from(format!("width-{key}")), cx, |_, _| {
            Cell::new(0f32)
        });
        let native_gutter = ((width.read(cx).get() - 736.) / 2.).max(14.);
        let desired_gutter = if phone { S4 } else { S5 };
        let inset = (desired_gutter - native_gutter).max(0.);
        let mut day = None;
        let mut previous = None;
        let mut previous_event = false;
        for item in &pane.items {
            let at = match item {
                TimelineItem::Message(m) => Some(m.at),
                TimelineItem::Event(e) => Some(e.at),
                _ => None,
            };
            if let Some(at) = at {
                let mut label = day_label(self.ko, at, now);
                if let Some(initial) = label.get_mut(..1) {
                    initial.make_ascii_uppercase();
                }
                if day.as_ref() != Some(&label) {
                    day = Some(label.clone());
                    previous_event = false;
                    log = log.metadata(
                        SharedString::from(format!("day-{at}")),
                        div().px(px(inset)).child(
                            div()
                                .ty(QUIET)
                                .text_color(c.sub)
                                .text_center()
                                .words("v-day", label),
                        ),
                    );
                    previous = Some(false);
                }
            }
            // Charlotte supplies 6px between custom turns and 16px after prompts.
            // The v-log spacing includes those in the web's 18px separation.
            let event = matches!(item, TimelineItem::Event(_));
            let gap = match previous {
                Some(false) if event && previous_event => 0.,
                Some(true) => 2.,
                Some(false) => 12.,
                None => 0.,
            };
            previous_event = event;
            let custom = |content| div().ty(BODY).pt(px(gap)).px(px(inset)).child(content);
            previous = Some(false);
            match item {
                TimelineItem::Message(m) if m.from.kind == "human" => {
                    let agents: Vec<_> = m.to.iter().filter(|p| p.kind != "human").collect();
                    if agents.iter().any(|p| p.kind == "worker") {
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
                        log = log.metadata(
                            SharedString::from(format!("to-{}", m.id)),
                            div()
                                .text_right()
                                .ty(QUIET)
                                .text_color(c.sub)
                                .words("v-quiet", to),
                        );
                    }
                    log = log.user(
                        SharedString::from(m.id.clone()),
                        body_text(&m.body),
                        m.delivery.is_some(),
                    );
                    let details = self.details(m, w, cx);
                    previous = Some(details.is_empty());
                    if !details.is_empty() {
                        log = log.metadata(
                            SharedString::from(format!("details-{}", m.id)),
                            col()
                                .gap(px(6.))
                                .items_end()
                                .children(details)
                                .probe("v-mine"),
                        );
                    }
                }
                TimelineItem::Message(m) => {
                    log = log.turn(
                        SharedString::from(m.id.clone()),
                        custom(self.agent_message(m, w, cx)),
                    )
                }
                TimelineItem::Exchange(e) => {
                    log = log.metadata(
                        SharedString::from(e.id.clone()),
                        custom(self.exchange(e, &handle, w, cx)),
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
        if !pane.items.is_empty() && !first.read(cx).replace(true) {
            log = log.history_len(usize::MAX);
        }
        let log = self.attach_composer(log, &field, &pane.composer, stream, cx);
        // Charlotte owns the log and editor as a unit. Never put persistent
        // controls into its history: they would become the scroll and send anchor.
        let mut bottom = foot(phone)
            .child(self.live_line(&pane.live, cx))
            .children(self.conditions(&pane.load, w, cx));
        if let Some(problem) = &pane.composer.problem {
            bottom = bottom.child(self.issue_problem("composer", problem));
        }
        let mut composer = col().flex_none();
        if let Some(to) = self.recipient(&pane.composer, w, cx) {
            composer = composer.child(row().child(to));
        }
        composer = composer.child(self.note(&pane.composer));
        let editor = self.with_mentions(
            grow().relative().child(fit_log(log, width)),
            &field,
            &pane.composer,
            w,
            cx,
        );
        grow()
            .relative()
            .id(SharedString::from(format!("chat-{key}")))
            .role(Role::Region)
            .aria_label(if stream == "room" {
                self.tr("Messages", "메시지")
            } else {
                self.tr("Work log", "작업 로그")
            })
            .children(self.earlier_for(&pane.load, stream, w, cx))
            .child(editor)
            .child(bottom.child(composer).probe("v-foot"))
            .into_any_element()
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
        let draft = field.read(cx).value(cx);
        let editor_height = composer::editor_height(&draft);
        let chat = AgentChat::new(
            SharedString::from(key),
            self.chat_theme(&pane.composer, &field, cx),
        )
        .height(editor_height);
        let composer = self.attach_composer(chat, &field, &pane.composer, "comments", cx);
        let mut body = col().relative().flex_none();
        if let Some(problem) = &pane.composer.problem {
            body = body.child(self.issue_problem("composer", problem));
        }
        body = body.child(composer);
        let body = self
            .with_mentions(body, &field, &pane.composer, w, cx)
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
struct Selectable {
    text: SharedString,
    highlights: Vec<(std::ops::Range<usize>, HighlightStyle)>,
}

pub(crate) fn selectable(text: SharedString) -> impl IntoElement {
    Selectable {
        text,
        highlights: vec![],
    }
}

pub(super) fn rich_text(parts: &[TextPart]) -> impl IntoElement {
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
        let text = probe::inline_mentions(text, &self.text, self.highlights);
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
