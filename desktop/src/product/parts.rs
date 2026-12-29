use super::*;
use charlotte_gpui::{ButtonStyle, Dialog, DialogHandle, DialogStyle};
use jiff::{Timestamp, Zoned};
use unicode_segmentation::UnicodeSegmentation;

fn local(at: i64) -> Zoned {
    Timestamp::from_millisecond(at)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned(jiff::tz::TimeZone::system())
}
pub fn day_label(ko: bool, at: i64, now: i64) -> String {
    let date = local(at).date();
    let today = local(now).date();
    if date == today {
        return if ko { "오늘" } else { "today" }.into();
    }
    if date.tomorrow().ok() == Some(today) {
        return if ko { "어제" } else { "yesterday" }.into();
    }
    date.strftime(if ko { "%-m월 %-d일" } else { "%B %-d" })
        .to_string()
}
pub fn clock(ko: bool, at: i64) -> String {
    let t = local(at);
    if ko {
        format!(
            "{} {}",
            if t.hour() < 12 { "오전" } else { "오후" },
            t.strftime("%-I:%M")
        )
    } else {
        t.strftime("%-I:%M %p").to_string()
    }
}
pub(super) fn time_label(ko: bool, at: i64, short: bool, now: i64) -> String {
    if short && local(at).date() != local(now).date() {
        day_label(ko, at, now)
    } else {
        clock(ko, at)
    }
}
pub fn time(ko: bool, at: i64, short: bool, now: i64, c: Palette) -> AnyElement {
    time_text(time_label(ko, at, short, now), c)
}
pub(super) fn time_text(label: String, c: Palette) -> AnyElement {
    div()
        .ty(QUIET)
        .flex_none()
        .text_color(c.sub)
        .h(px(15.))
        .flex()
        .items_center()
        .words("time", label)
}
pub fn avatar(p: &Person, size: f32, c: Palette) -> AnyElement {
    let hash =
        p.id.chars()
            .fold(0u32, |h, ch| h.wrapping_mul(31).wrapping_add(ch as u32));
    let hue = [
        265., 165., 60., 305., 195., 235., 330., 130., 25., 95., 285., 215.,
    ][(hash % 12) as usize];
    let ink = oklch(c.mark_l, 0.12, hue);
    let (radius, bg, fg) = match p.kind.as_str() {
        "coordinator" | "department" => (size * 0.3, ink, rgb(0xffffff)),
        "worker" => (size / 2., oklch(c.tint_l, c.tint_c, hue), c.ink),
        "system" => (0., c.sub, c.bg),
        _ => (size / 2., c.ink, c.bg),
    };
    let font_size = (size * 43.).round() / 100.;
    div()
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px(radius))
        .bg(bg)
        .text_color(fg)
        .when(p.kind == "worker", |d| {
            // The web uses a 1.5px inset ring. Native borders snap to whole
            // pixels, so stroke the circle at the middle of that ring.
            let r = size / 2.;
            let path = format!(r#"<circle cx="{r}" cy="{r}" r="{}"/>"#, r - 0.75);
            d.child(vector(&path, size, 1.5, size, ink).absolute().inset_0())
        })
        .ty((font_size, font_size, 600.))
        .words(
            "v-avatar",
            p.name.graphemes(true).next().unwrap_or_default().to_owned(),
        )
}
pub(super) fn vector(path: &str, view: f32, stroke: f32, size: f32, color: Rgba) -> Svg {
    let data = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{view}" height="{view}" viewBox="0 0 {view} {view}" fill="none" stroke="black" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round">{path}</svg>"#
    );
    svg()
        .data(data.as_bytes())
        .size(px(size))
        .flex_none()
        .text_color(color)
}
pub fn icon(path: &str, size: f32, color: Rgba) -> AnyElement {
    vector(path, 24., if size == 22. { 1.7 } else { 2. }, size, color).probe("icon")
}
pub fn status(state: &str, c: Palette, badge: bool) -> AnyElement {
    status_icon(state, c, badge, true)
}

pub(super) fn status_icon(state: &str, c: Palette, badge: bool, animate: bool) -> AnyElement {
    let ring = r#"<circle cx="8" cy="8" r="5.5"/>"#;
    let d = match state {
        "in_progress" => "M8 5v3l2 1",
        "done" => "m3 8.5 3.2 3.2L13 5",
        "canceled" => "M4.1 11.9 11.9 4.1",
        "starting" => "m5 3 7 5-7 5z",
        "running" => "M1.5 9.5C3 3.5 6 3.5 8 8s5 4.5 6.5-1.5",
        "waiting_approval" => "M8 2.5v6M8 12.5v.1",
        "waiting_machine" => "M6 14h4",
        "canceling" => "M6.5 6.5h3v3h-3z",
        "succeeded" => "m5.3 8 1.8 1.9 3.6-3.7",
        "failed" => "m4 4 8 8M4 12l8-8",
        "interrupted" => "M5.5 3v10m5-10v10",
        "unknown" => "M5 5a3 3 0 1 1 4.5 2.6Q8 8.4 8 9.5M8 13v.1",
        _ => "",
    };
    let mut path = match state {
        "open" | "in_progress" | "canceled" | "canceling" | "succeeded" => ring.into(),
        "in_review" => format!(r#"{ring}<circle cx="8" cy="8" r="1.5"/>"#),
        "queued" => r#"<circle cx="8" cy="8" r="5.5" stroke-dasharray="2.5 3"/>"#.into(),
        "waiting_machine" => r#"<rect x="2" y="3" width="12" height="8" rx="1.5"/>"#.into(),
        "stopped" => r#"<rect x="3.5" y="3.5" width="9" height="9" rx="1.5"/>"#.into(),
        _ => String::new(),
    };
    if !d.is_empty() {
        path.push_str(&format!(r#"<path d="{d}"/>"#));
    }
    let stroke = match state {
        "running" => c.thread,
        "waiting_approval" | "in_review" => c.attention,
        "done" | "succeeded" => c.done,
        "failed" => {
            if c.bg.r < 0.5 {
                rgb(0xff6467)
            } else {
                rgb(0xe7000b)
            }
        }
        _ => c.sub,
    };
    let svg = vector(
        &path,
        16.,
        if badge { 2. } else { 1.75 },
        if badge { 14. } else { 16. },
        stroke,
    );
    // A closing picture is mounted in a fresh tree. Do not restart the
    // glyph's entrance while fading the enclosing surface out.
    let icon = if animate {
        svg.with_animation(
            SharedString::from(format!("status-{state}")),
            Animation::new(std::time::Duration::from_millis(140)),
            |svg, t| {
                svg.opacity(motion::spring(std::time::Duration::from_millis(
                    (t * 280.).round() as u64,
                )))
            },
        )
        .into_any_element()
    } else {
        svg.into_any_element()
    };
    div()
        .flex_none()
        .text_color(c.ink)
        .when(badge, |d| {
            d.absolute()
                .right(px(-5.))
                .bottom(px(-4.))
                .rounded_full()
                .bg(c.bg)
                .p(px(2.))
        })
        .size(px(if badge { 18. } else { 16. }))
        .child(icon)
        .probe("icon")
}
pub fn count(value: usize, partial: bool, c: Palette) -> Option<AnyElement> {
    (value > 0 || partial).then(|| {
        div()
            .flex_none()
            .min_w(px(20.))
            .h(px(20.))
            .px(px(6.))
            .rounded(px(PILL))
            .bg(c.attention_bg)
            .text_color(c.attention)
            .ty((12., 20., 600.))
            .text_center()
            .words(
                "v-count",
                format!("{value}{}", if partial { "+" } else { "" }),
            )
    })
}
pub fn link(mut d: Div, href: &str, id: impl Into<SharedString>, cx: &Cx) -> Stateful<Div> {
    let target = href.to_string();
    let colors = &gpui_component::Theme::global(cx).colors;
    let ink = colors.foreground;
    let bg = colors.background;
    let clear = d.style().background.is_none();
    d.id(id.into())
        .role(Role::Link)
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .focus_visible(move |s| {
            // Fill the inside of the focus ring on transparent links.
            (if clear { s.bg(bg) } else { s }).shadow(vec![
                BoxShadow::new(px(0.), px(0.), ink).spread_radius(px(2.)),
            ])
        })
        .on_click(cx.listener(move |app, _, _, cx| {
            app.follow(&target, cx);
        }))
}

pub(super) fn text_link(d: Div, href: &str, id: String, c: Palette, cx: &Cx) -> Stateful<Div> {
    link(d.underline().text_decoration_color(c.line), href, id, cx).hover(|s| s.underline())
}

pub fn role(ko: bool, p: &Person) -> &'static str {
    let (en, kr) = match p.kind.as_str() {
        "human" => ("person", "사용자"),
        "coordinator" => ("coordinator", "코디네이터"),
        "worker" => ("worker", "작업자"),
        "department" => ("department", "부서"),
        _ => ("system", "시스템"),
    };
    if ko { kr } else { en }
}
pub fn faces(people: &[Person], size: f32, c: Palette) -> AnyElement {
    row()
        .flex_none()
        .gap_0()
        .children(people.iter().take(4).enumerate().map(|(i, p)| {
            div()
                .relative()
                .flex_none()
                .when(i > 0, |d| d.ml(px(-7.)))
                .child(
                    div()
                        .absolute()
                        .inset(px(-2.))
                        .rounded(px(if p.kind == "coordinator" {
                            size * 0.3 + 2.
                        } else {
                            PILL
                        }))
                        .bg(c.bg),
                )
                .child(avatar(p, size, c))
        }))
        .probe("v-faces")
}
fn quiet_run(value: SharedString, len: usize, c: Palette) -> AnyElement {
    let quiet = HighlightStyle {
        color: Some(c.sub.into()),
        font_weight: Some(FontWeight::NORMAL),
        ..Default::default()
    };
    let text = StyledText::new(value.clone()).with_highlights([(0..len, quiet)]);
    probe::inline_mentions("v-quiet", text, &value, vec![(0..len, quiet)])
}

pub(super) fn issue_lines(i: &IssueItem, c: Palette) -> Div {
    issue_lines_with_motion(i, c, true)
}

pub(super) fn issue_lines_with_motion(i: &IssueItem, c: Palette, animate: bool) -> Div {
    let mut badge = div().flex().relative().flex_none();
    badge = if let Some(p) = &i.worker {
        badge.child(avatar(p, 32., c))
    } else {
        badge.child(
            div()
                .size(px(32.))
                .border_1()
                .border_color(c.line)
                .rounded_full()
                .probe("v-nobody"),
        )
    };
    // The number and title share a paragraph, including its wrap origin.
    let number = format!("#{}", i.number);
    let title = div()
        .min_w_0()
        .ty(STRONG)
        .child(quiet_run(
            format!("{number} {}", i.title).into(),
            number.len(),
            c,
        ))
        .probe("v-issue-title");
    let two = col()
        .flex_1()
        .child(title)
        .child(
            div()
                .ty(QUIET)
                .text_color(c.sub)
                .truncate()
                .words("v-quiet", i.state.clone()),
        )
        .probe("v-two");
    row()
        .gap(px(S3))
        .min_h(px(52.))
        .flex_shrink_0()
        .px(px(S3))
        .py(px(6.))
        .rounded(px(R2))
        .when(i.current, |d| d.bg(c.press))
        .child(
            badge
                .child(status_icon(&i.status, c, true, animate))
                .probe("v-badge"),
        )
        .child(two)
}
pub fn issue_link(i: &IssueItem, scope: &str, c: Palette, cx: &Cx) -> AnyElement {
    let el = issue_lines(i, c).when(scope == "related", |d| d.ml(px(-S3)).flex_1());
    link(el, &i.href, format!("{scope}-{}", i.id), cx)
        .aria_label(format!("#{} {} {}", i.number, i.title, i.state))
        .hover(move |d| d.bg(c.muted))
        .probe("v-issue")
}
pub fn says(parts: &[TextPart], c: Palette) -> AnyElement {
    div()
        .min_w_0()
        .text_color(c.ink)
        .child(conversation::rich_text(parts))
        .into_any_element()
}
// Inline fragments share one line in the browser. Keep their fractional
// advances through flex layout instead of rounding every fragment up.
fn inline_line(text: &str, ty: Type, w: &Window) -> ShapedLine {
    let style = TextStyle {
        font_family: SANS.into(),
        font_weight: FontWeight(ty.2),
        ..Default::default()
    };
    w.text_system().shape_line(
        text.to_owned().into(),
        px(ty.0),
        &[style.to_run(text.len())],
        None,
    )
}
pub(super) fn inline_width(text: &str, ty: Type, w: &Window) -> Pixels {
    inline_line(text, ty, w).width
}

// CSS text-overflow fits the shaped prefix, including kerning and trailing
// spaces. GPUI's truncate() adds isolated advances and trims punctuation.
pub(super) fn cut(
    key: &'static str,
    source: &str,
    ty: Type,
    color: Rgba,
    w: &Window,
) -> impl IntoElement + Styled + use<> {
    let source = source
        .split_ascii_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let line = inline_line(&source, ty, w);
    let width = line.width.ceil();
    canvas(
        move |bounds, w, cx| {
            let available = bounds.size.width;
            let display = if line.width > available {
                let limit = available - inline_width("…", ty, w);
                let end = line.index_for_x(limit).unwrap_or(line.len());
                let cut = line
                    .text
                    .grapheme_indices(true)
                    .rev()
                    .find(|(i, _)| *i <= end)
                    .map_or(0, |(i, _)| i);
                format!("{}…", &line.text[..cut]).into()
            } else {
                line.text.clone()
            };
            let label = StyledText::new(display);
            let layout = label.layout().clone();
            let mut child = div()
                .w(available)
                .ty(ty)
                .text_color(color)
                .whitespace_nowrap()
                .overflow_hidden()
                .child(label)
                .measure(key, Some(line.text), Some(layout));
            child.prepaint_as_root(
                bounds.origin,
                bounds.size.map(AvailableSpace::Definite),
                w,
                cx,
            );
            child
        },
        |_, mut label, w, cx| label.paint(w, cx),
    )
    .min_w_0()
    .w(width)
    .h(px(ty.1))
}
pub fn event_text(e: &akaito_desktop::types::Event, c: Palette, cx: &Cx) -> AnyElement {
    let Some(issue) = &e.issue else {
        return conversation::selectable(e.text.clone().into()).into_any_element();
    };
    let number = format!("#{}", issue.number);
    let pos = e
        .text
        .match_indices(&number)
        .find(|(i, _)| !e.text[i + number.len()..].starts_with(|c: char| c.is_ascii_digit()));
    let (before, label, after) = if let Some((i, _)) = pos {
        (
            e.text[..i].to_string(),
            number.clone(),
            &e.text[i + number.len()..],
        )
    } else {
        (
            format!("{} · ", e.text),
            format!("{number} {}", issue.title),
            "",
        )
    };
    let fragment = |text: String| {
        div()
            .max_w_full()
            .child(conversation::selectable(text.into()))
    };
    row()
        .gap_0()
        .flex_wrap()
        .text_color(c.sub)
        .child(fragment(before))
        .child(
            text_link(
                div().h(px(15.)).flex().items_center(),
                &issue.href,
                format!("event-{}", e.id),
                c,
                cx,
            )
            .words("a", label),
        )
        .child(fragment(after.to_owned()))
        .into_any_element()
}
impl Desktop {
    pub(super) fn replies(&self, item: &str, replies: &[Reply], w: &Window, cx: &Cx) -> AnyElement {
        self.reply_list(item, replies, false, false, w, cx)
    }
    pub(super) fn waiting_replies(
        &self,
        item: &str,
        replies: &[Reply],
        w: &Window,
        cx: &Cx,
    ) -> AnyElement {
        self.reply_list(item, replies, true, false, w, cx)
    }
    // As in Answer, a decision is visible on its first frame. Only the
    // old controls leave, clipped to their measured (possibly wrapped) height.
    pub(super) fn answer(
        &self,
        item: &str,
        replies: &[Reply],
        feedback: Option<&str>,
        waiting: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Option<AnyElement> {
        use std::{cell::Cell, rc::Rc, time::Instant};
        let state = w.use_keyed_state(
            SharedString::from(format!("answer-{waiting}-{item}")),
            cx,
            |_, _| {
                (
                    Vec::<Reply>::new(),
                    Rc::new(Cell::new(px(0.))),
                    None::<Instant>,
                )
            },
        );
        let leaving = replies.is_empty();
        let (buttons, height, shown) = state.update(cx, |(last, height, start), cx| {
            let mut shown = 1.;
            if !leaving {
                replies.clone_into(last);
                *start = None;
            } else if !last.is_empty() {
                let elapsed = start.get_or_insert_with(Instant::now).elapsed();
                shown = if cx.reduce_motion() {
                    0.
                } else {
                    1. - motion::spring(elapsed)
                };
                if shown <= 0. {
                    last.clear();
                } else {
                    w.request_animation_frame();
                }
            }
            (last.clone(), height.clone(), shown)
        });
        if buttons.is_empty() && feedback.is_none() {
            return None;
        }
        let mut answer = col().max_w_full().flex_none();
        if !buttons.is_empty() {
            let controls = self.reply_list(item, &buttons, waiting, leaving, w, cx);
            let content = col()
                .flex_none()
                .child(controls)
                .when(feedback.is_some() && !leaving, |d| {
                    d.pb(px(if waiting { S3 } else { 6. }))
                });
            answer = answer.child(
                col()
                    .when(leaving, |d| {
                        d.h(height.get() * shown).overflow_hidden().opacity(shown)
                    })
                    .on_children_prepainted(move |bounds, _, _| {
                        if !leaving && let Some(b) = bounds.first() {
                            height.set(b.size.height);
                        }
                    })
                    .child(content),
            );
        }
        if let Some(feedback) = feedback {
            // The status is an inline span. Its ink box sits in a body line.
            let status = div()
                .min_w_0()
                .ty(QUIET)
                .text_color(self.palette().sub)
                .id("answer-status")
                .role(Role::Status)
                .child(quiet_run(
                    feedback.to_owned().into(),
                    feedback.len(),
                    self.palette(),
                ));
            answer = answer.child(row().min_h(px(BODY.1)).child(status));
        }
        Some(answer.probe("v-answer"))
    }
    fn reply_list(
        &self,
        item: &str,
        replies: &[Reply],
        waiting: bool,
        leaving: bool,
        w: &Window,
        cx: &Cx,
    ) -> AnyElement {
        let phone = w.viewport_size().width <= px(820.);
        let mut list = row().flex_wrap();
        for r in replies {
            let key = SharedString::from(format!("reply-{item}-{}", r.id));
            let item = item.to_string();
            let id = r.id.clone();
            let confirm = r.confirm.clone();
            let slot = if confirm.is_some() {
                "dialog-trigger"
            } else {
                "button"
            };
            let label = r.label.clone();
            let primary = r.primary;
            let theme = self
                .theme()
                .customize(|t| t.card = if waiting { t.background } else { t.muted });
            let button = Button::new(key)
                .size(if phone {
                    ButtonSize::Lg
                } else {
                    ButtonSize::Sm
                })
                .theme(theme)
                .variant(if primary {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Outline
                })
                .aria_label(label.clone())
                .child(div().ty((13., 20., 500.)).child(label.clone()))
                .disabled(r.busy || r.disabled || self.busy)
                .on_click(cx.listener(move |app, _, w, cx| {
                    if leaving {
                        return;
                    }
                    let Some(confirm) = &confirm else {
                        return app.reply(&item, &id, cx);
                    };
                    let (item, id) = (item.clone(), id.clone());
                    let generation = app.auth.generation;
                    let route = app.view.route;
                    let focus = w.focused(cx).unwrap_or_else(|| app.focus.clone());
                    let handle = DialogHandle::default();
                    let action_handle = handle.clone();
                    let action = std::rc::Rc::new(Self::action(cx, move |a, w, cx| {
                        if a.auth.generation == generation && a.view.route == route && !a.busy {
                            a.reply(&item, &id, cx);
                            a.track_dialog(&action_handle, w, cx);
                        }
                    }));
                    let confirm_text = label.clone();
                    let cancel = app.tr("Cancel", "취소");
                    let theme = app.theme().customize(|t| t.card = t.muted);
                    let title = confirm.title.clone();
                    let description = confirm.body.clone();
                    let close = handle.clone();
                    let dialog = dialog(title.clone())
                        .show_close_button(false)
                        .theme(theme)
                        .controlled(&handle)
                        .style(DialogStyle {
                            width: Some(px(512.)),
                            gap: Some(px(S4)),
                            padding: Some(px(S5).into()),
                            ..Default::default()
                        })
                        .heading(move |_, _| {
                            let title = title.clone();
                            let description = description.clone();
                            charlotte_gpui::dialog_picture(move || {
                                col()
                                    .flex_none()
                                    .gap(px(S4))
                                    .child(
                                        div()
                                            .ty(TITLE)
                                            .text_color(theme.foreground)
                                            .words("dialog-title", title.clone()),
                                    )
                                    .child(
                                        div()
                                            .ty((14., 20., 400.))
                                            .text_color(theme.muted_foreground)
                                            .words("dialog-description", description.clone()),
                                    )
                            })
                        })
                        .footer(move |w, _| {
                            let cancel_handle = close.clone();
                            let run = action.clone();
                            let button = |key, text: String| {
                                Button::new(key)
                                    .aria_label(text.clone())
                                    .disabled(close.is_busy())
                                    .full_width(w.viewport_size().width < px(640.))
                                    .child(charlotte_gpui::dialog_picture(move || {
                                        div().ty((13., 20., 500.)).child(text.clone())
                                    }))
                            };
                            let cancel = button("cancel", cancel.to_owned())
                                .on_click(move |_, w, cx| cancel_handle.close(w, cx));
                            let confirm = button("confirm", confirm_text.clone())
                                .on_click(move |_, w, cx| run(w, cx));
                            div()
                                .flex()
                                .flex_none()
                                .gap(px(S2))
                                .justify_end()
                                .when(w.viewport_size().width < px(640.), |d| d.flex_col_reverse())
                                .child(styled_button(
                                    cancel,
                                    theme,
                                    ButtonVariant::Outline,
                                    "dialog-close",
                                    20.,
                                    w.viewport_size().width <= px(820.),
                                ))
                                .child(styled_button(
                                    confirm,
                                    theme,
                                    ButtonVariant::Default,
                                    "button",
                                    20.,
                                    w.viewport_size().width <= px(820.),
                                ))
                                .probe("dialog-footer")
                        });
                    #[cfg(feature = "specimen")]
                    let dialog = dialog.observe_bounds(&charlotte_gpui::BoundsObserver::new(
                        move |part, bounds| {
                            if part == charlotte_gpui::Part::DialogSurface {
                                let surface = StyleRefinement::default()
                                    .rounded(px(36.))
                                    .bg(theme.background)
                                    .border_1()
                                    .border_color(theme.border);
                                probe::capture::observed("dialog-content", bounds, surface, None);
                            }
                        },
                    ));
                    if let Some(problem) = &confirm.problem {
                        handle.set_error(Some(problem.clone().into()), w);
                    }
                    dialog.open(&app.stack, focus, w, cx);
                }));
            list = list.child(control(
                button,
                theme,
                if primary {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Outline
                },
                slot,
            ));
        }
        list.probe("v-replies")
    }
}
pub fn status_label(ko: bool, state: &str) -> &'static str {
    akaito_desktop::adapt::status_label(state, ko)
}

// Charlotte renders the button surface internally. Observe the Button itself
// and use the same theme and variant passed to it (button.rs, Button::render).
pub fn control(
    button: Button,
    theme: charlotte_gpui::Theme,
    variant: ButtonVariant,
    name: &'static str,
) -> AnyElement {
    styled_button(button, theme, variant, name, 16., false)
}

pub(super) fn button_shadows(variant: ButtonVariant) -> Vec<BoxShadow> {
    // CSS blur radius 2px corresponds to a Gaussian sigma of 1px.
    let shadow =
        |opacity| BoxShadow::new(px(0.), px(1.), black().opacity(opacity)).blur_radius(px(1.));
    match variant {
        ButtonVariant::Default | ButtonVariant::Destructive => {
            let opacity = if variant == ButtonVariant::Default {
                0.15
            } else {
                0.12
            };
            vec![
                shadow(0.1),
                BoxShadow::new(px(0.), px(1.), white().opacity(opacity)).inset(),
            ]
        }
        ButtonVariant::Outline => vec![shadow(0.04)],
        _ => Vec::new(),
    }
}

fn styled_button(
    button: Button,
    theme: charlotte_gpui::Theme,
    variant: ButtonVariant,
    name: &'static str,
    padding: f32,
    tall: bool,
) -> AnyElement {
    let child = button
        .theme(theme)
        .variant(variant)
        .shadows(button_shadows(variant))
        .style(ButtonStyle {
            borderless: true,
            padding: Some(Edges {
                left: px(padding),
                right: px(padding),
                ..Default::default()
            }),
            height: tall.then_some(px(44.)),
            ..Default::default()
        })
        .into_any_element();
    #[cfg(feature = "specimen")]
    {
        let mut style = Style::default();
        let mut surface = StyleRefinement::default().rounded_full();
        surface = match variant {
            ButtonVariant::Outline => surface.bg(theme.card),
            ButtonVariant::Default => surface.bg(theme.primary),
            _ => surface,
        };
        style.refine(&surface);
        probe::capture::Measured {
            child,
            name,
            style: Box::new(style),
            value: None,
            layout: None,
            range: None,
        }
        .into_any_element()
    }
    #[cfg(not(feature = "specimen"))]
    {
        let _ = name;
        child
    }
}

// Tailwind shadow-lg. GPUI takes the Gaussian sigma in logical pixels.
pub(super) fn overlay_shadows() -> Vec<BoxShadow> {
    [(10., 7.5, -3.), (4., 3., -4.)]
        .map(|(y, blur, spread)| {
            BoxShadow::new(px(0.), px(y), black().opacity(0.1))
                .blur_radius(px(blur))
                .spread_radius(px(spread))
        })
        .into()
}

pub(crate) fn dialog(title: impl Into<SharedString>) -> Dialog {
    Dialog::new(title)
        .preview_content(true)
        .corner_radius(px(36.))
        .squircle(true)
        .shadows(overlay_shadows())
}

pub(super) fn dropdown_style(w: &Window, c: Palette) -> charlotte_gpui::MenuStyle {
    charlotte_gpui::MenuStyle {
        trigger_outline_radius: Some(px(PILL)),
        keep_leading: true,
        min_width: Some(px(192.)),
        max_width: Some(w.viewport_size().width - px(S5)),
        edge_margin: Some(px(0.)),
        overlay_border: true,
        shadows: Some(overlay_shadows()),
        defer_pointer_highlight: true,
        row_height: issue::phone(w).then_some(px(44.)),
        font_family: Some(SANS.into()),
        line_height: Some(px(20.)),
        text_weight: Some(FontWeight::NORMAL),
        secondary_size: Some(px(QUIET.0)),
        heading_color: Some(Hsla::from(c.ink).opacity(0.8)),
        heading_line_height: Some(px(TINY.1)),
        indicator_color: Some(c.sub.into()),
        indicator_size: Some(px(16.)),
        ..Default::default()
    }
}

#[cfg(feature = "specimen")]
pub(super) enum MenuContent {
    Commands(Vec<String>),
    Recipients(Vec<&'static str>),
    Choices(Vec<&'static str>),
}

#[cfg(feature = "specimen")]
pub(super) fn menu_observer(
    theme: charlotte_gpui::Theme,
    content: MenuContent,
) -> charlotte_gpui::BoundsObserver {
    use MenuContent::*;
    use charlotte_gpui::Part;
    let active = std::cell::Cell::new(None);
    charlotte_gpui::BoundsObserver::new(move |part, b| {
        let plain = StyleRefinement::default();
        let radius = px(charlotte_gpui::theme::RADIUS_LG);
        let highlighted = |i| active.get() == Some(i);
        let ink = |i| {
            if highlighted(i) {
                theme.accent_foreground
            } else {
                theme.popover_foreground
            }
        };
        let item = |i| {
            let row = StyleRefinement::default().rounded(px(charlotte_gpui::theme::RADIUS_MD));
            if highlighted(i) {
                row.bg(theme.accent)
            } else {
                row
            }
        };
        let (name, style, text) = match (&content, part) {
            (_, Part::MenuSurface) => {
                active.set(None);
                ("dropdown-menu-content", plain.rounded(radius), None)
            }
            (_, Part::MenuSkin) => ("dropdown-menu-surface", plain, None),
            (_, Part::MenuPanel) => ("dropdown-menu-panel", plain, None),
            (_, Part::MenuRadioGroup) => ("dropdown-menu-radio-group", plain, None),
            (_, Part::MenuHighlight(i)) => {
                active.set(Some(i));
                return;
            }
            (_, Part::MenuIndicator(_)) => ("icon", plain.text_color(theme.muted_foreground), None),
            (Recipients(_), Part::MenuItem(i)) => ("dropdown-menu-radio-item", item(i), None),
            (Recipients(roles), Part::MenuSecondary(i)) => (
                "v-quiet",
                plain.ty(QUIET).text_color(theme.muted_foreground),
                Some(roles[i].into()),
            ),
            (Commands(labels), Part::MenuLabel(i)) => (
                "dropdown-menu-label",
                plain
                    .ty(TINY)
                    .whitespace_nowrap()
                    .text_color(theme.foreground.opacity(0.8)),
                Some(labels[i].clone()),
            ),
            (Commands(labels), Part::MenuItem(i)) => (
                "dropdown-menu-item",
                item(i)
                    .ty((14., 20., 400.))
                    .whitespace_nowrap()
                    .text_color(ink(i)),
                Some(labels[i].clone()),
            ),
            (Choices(_), Part::SelectSurface) => {
                active.set(None);
                (
                    "v-choices",
                    plain
                        .rounded(radius)
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.popover),
                    None,
                )
            }
            (Choices(_), Part::SelectItem(i)) => ("select-item", item(i), None),
            (Choices(labels), Part::MenuValue(i)) => (
                "v-value",
                plain.ty((14., 20., 500.)).text_color(ink(i)),
                Some(labels[i].into()),
            ),
            _ => return,
        };
        probe::capture::observed(name, b, style, text);
    })
}
