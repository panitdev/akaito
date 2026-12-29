use super::*;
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
pub fn time(ko: bool, at: i64, short: bool, now: i64, c: Palette) -> AnyElement {
    let label = if short && local(at).date() != local(now).date() {
        day_label(ko, at, now)
    } else {
        clock(ko, at)
    };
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
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .border(px(1.5))
                    .border_color(ink)
                    .rounded_full(),
            )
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
        .child(vector(
            &path,
            16.,
            if badge { 2. } else { 1.75 },
            if badge { 14. } else { 16. },
            stroke,
        ))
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
pub fn issue_link(i: &IssueItem, scope: &str, c: Palette, cx: &Cx) -> AnyElement {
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
    let title = row()
        .gap_0()
        .items_start()
        .ty((14., 20., 600.))
        .child(
            div()
                .flex_none()
                .mt(px(2.))
                .h(px(16.))
                .flex()
                .items_center()
                .text_color(c.sub)
                .font_weight(FontWeight::NORMAL)
                .words("v-quiet", format!("#{}", i.number)),
        )
        .child(div().min_w_0().flex_1().child(format!(" {}", i.title)))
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
    let el = row()
        .gap(px(S3))
        .min_h(px(52.))
        .flex_shrink_0()
        .px(px(S3))
        .py(px(6.))
        .rounded(px(R2))
        .when(scope == "related", |d| d.ml(px(-S3)).flex_1())
        .when(i.current, |d| d.bg(c.press))
        .child(badge.child(status(&i.status, c, true)).probe("v-badge"))
        .child(two);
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
    row()
        .gap_0()
        .flex_wrap()
        .text_color(c.sub)
        .child(before)
        .child(
            link(
                div()
                    .underline()
                    .text_decoration_color(c.line)
                    .h(px(15.))
                    .flex()
                    .items_center(),
                &issue.href,
                format!("event-{}", e.id),
                cx,
            )
            .words("a", label),
        )
        .child(after.to_owned())
        .into_any_element()
}
impl Desktop {
    pub(super) fn replies(&self, item: &str, replies: &[Reply], w: &Window, cx: &Cx) -> AnyElement {
        self.reply_list(item, replies, false, w, cx)
    }
    pub(super) fn waiting_replies(
        &self,
        item: &str,
        replies: &[Reply],
        w: &Window,
        cx: &Cx,
    ) -> AnyElement {
        self.reply_list(item, replies, true, w, cx)
    }
    fn reply_list(
        &self,
        item: &str,
        replies: &[Reply],
        waiting: bool,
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
                    let Some(confirm) = &confirm else {
                        return app.reply(&item, &id, cx);
                    };
                    let (item, id) = (item.clone(), id.clone());
                    let generation = app.auth.generation;
                    let route = app.view.route;
                    let focus = w.focused(cx).unwrap_or_else(|| app.focus.clone());
                    charlotte_gpui::Dialog::new(confirm.title.clone())
                        .description(confirm.body.clone())
                        .show_close_button(false)
                        .theme(app.theme())
                        .cancel_label(app.tr("Cancel", "취소"))
                        .confirm(
                            label.clone(),
                            Self::action(cx, move |a, _, cx| {
                                if a.auth.generation == generation && a.view.route == route {
                                    a.reply(&item, &id, cx)
                                }
                            }),
                        )
                        .open(&app.stack, focus, w, cx);
                }));
            list = list.child(control(
                button,
                theme,
                if primary {
                    ButtonVariant::Default
                } else {
                    ButtonVariant::Outline
                },
                "button",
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
    let child = button.theme(theme).variant(variant).into_any_element();
    #[cfg(feature = "specimen")]
    {
        let mut style = Style::default();
        let mut surface = StyleRefinement::default().rounded_full();
        surface = match variant {
            ButtonVariant::Outline => surface.bg(theme.card).border_1().border_color(theme.border),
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
