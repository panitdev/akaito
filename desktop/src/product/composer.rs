use super::*;
use charlotte_gpui::{
    ButtonStyle, DropdownMenu, MenuRow, TextareaState,
    labs::{AgentChat, ComposerStyle},
};
use icu_normalizer::ComposingNormalizer;
use regex::Regex;
use std::sync::LazyLock;

gpui::actions!(akaito, [AcceptMention]);

pub(crate) fn bind_mentions(cx: &mut App) {
    cx.bind_keys([KeyBinding::new(
        "tab",
        AcceptMention,
        Some("AkaitoMentions"),
    )]);
}

#[derive(Default)]
pub(super) struct Mentions {
    cursor: Option<(EntityId, usize)>,
    selected: usize,
    dismissed: bool,
    scroll: ScrollHandle,
}

fn normalized(name: &str) -> String {
    static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
    let value = ComposingNormalizer::new_nfkc()
        .normalize(name)
        .to_lowercase();
    SPACES.replace_all(&value, " ").into_owned()
}
pub(super) fn token(name: &str) -> String {
    static PLAIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\p{L}\p{M}\p{N}]+$").unwrap());
    if PLAIN.is_match(&ComposingNormalizer::new_nfkc().normalize(name)) {
        format!("@{name}")
    } else {
        format!("@\"{}\"", name.replace('\\', r"\\").replace('"', r#"\""#))
    }
}

fn suggestions<'a>(
    draft: &str,
    cursor: usize,
    choices: &'a [MentionTarget],
) -> Option<(usize, Vec<&'a MentionTarget>)> {
    static BOUNDARY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?:^|[\s,;，、；،؛(\[{<“‘「『【（《]|(?:^|\s)["'])$"#).unwrap()
    });
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"\\(["\\])"#).unwrap());
    let prefix = draft.get(..cursor)?;
    let start = prefix.rfind('@')?;
    if !BOUNDARY.is_match(&prefix[..start]) {
        return None;
    }
    let query = &prefix[start + 1..];
    if query.contains(['\r', '\n']) {
        return None;
    }
    let search = normalized(&ESCAPE.replace_all(query.strip_prefix('"').unwrap_or(query), "$1"));
    let items: Vec<_> = choices
        .iter()
        .filter(|p| normalized(&p.name).starts_with(&search))
        .collect();
    (!items.is_empty()).then_some((start, items))
}

fn insert(
    field: &Entity<TextareaState>,
    start: usize,
    cursor: usize,
    name: &str,
    w: &mut Window,
    cx: &mut Cx,
) {
    let state = field.read(cx);
    if state.is_composing(cx) || state.selected_range(cx) != (cursor..cursor) {
        return;
    }
    let value = state.value(cx);
    let (Some(_), Some(rest)) = (value.get(..start), value.get(cursor..)) else {
        return;
    };
    let space = if rest.starts_with(char::is_whitespace) {
        ""
    } else {
        " "
    };
    let text = format!("{}{space}", token(name));
    let caret = start + text.len() + usize::from(rest.starts_with(' '));
    field.update(cx, |field, cx| {
        if !field.set_selected_range(start..cursor, cx) || !field.insert(text, w, cx) {
            return;
        }
        field.set_selected_range(caret..caret, cx);
        field.focus_handle(cx).focus(w, cx);
    });
    cx.notify();
}

pub(super) fn style(c: Palette, w: &Window, recipient: bool, standalone: bool) -> ComposerStyle {
    let phone = issue::phone(w);
    let size = if phone { 44. } else { 36. };
    let gutter = if standalone {
        0.
    } else if phone {
        S3
    } else {
        S5
    };
    let pad = if phone { 4. } else { 7. };
    ComposerStyle {
        outer: Edges {
            left: px(gutter),
            right: px(gutter),
            ..Default::default()
        },
        max_width: px(760.),
        insets: Edges {
            left: px(if recipient { pad } else { pad + S2 }),
            ..px(pad).into()
        },
        gap: px(S2),
        corners: px(26.).into(),
        text_size: px(if phone { INPUT_SIZE } else { BODY.0 }),
        line_height: px(BODY.1),
        min_height: px(size),
        max_height: px(200.).min(w.viewport_size().height * 0.25),
        editor_padding: Some(Edges {
            top: px(7.),
            bottom: px(7.),
            ..Default::default()
        }),
        send: ButtonStyle {
            height: Some(px(size)),
            disabled_background: Some(c.muted.into()),
            disabled_foreground: Some(c.sub.into()),
            disabled_opacity: Some(1.),
            ..Default::default()
        },
    }
}

impl Desktop {
    pub(crate) fn draft_for(&self, stream: &str, cx: &Cx) -> String {
        let route = self.view.route;
        let id = if stream == "room" {
            route.department
        } else {
            route.issue
        };
        id.and_then(|id| self.view.product.chat.drafts.get(&format!("{stream}:{id}")))
            .map(|(_, field)| field.read(cx).value(cx).to_string())
            .unwrap_or_default()
    }

    pub(super) fn chat_field(
        &mut self,
        key: &str,
        props: &ComposerProps,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Entity<TextareaState> {
        let hint = match &props.to {
            Some(p) if self.ko => format!("{}에게 메시지", p.name),
            Some(p) => format!("Message {}", p.name),
            None if key.starts_with("room:") => self.tr("Message", "메시지").to_owned(),
            None => self.tr("Write a comment", "댓글 쓰기").to_owned(),
        };
        let drafts = &mut self.view.product.chat.drafts;
        let mut value = props.draft.clone();
        if let Some((old, field)) = drafts.get(key) {
            let state = field.read(cx);
            if *old == hint || state.is_composing(cx) || state.focus_handle(cx).is_focused(w) {
                return field.clone();
            }
            value = state.value(cx).to_string();
        }
        let input = cx.new(|cx| {
            TextareaState::builder()
                .placeholder(hint.clone())
                .submit_on_enter(true)
                .max_rows(10)
                .default_value(value)
                .build(w, cx)
        });
        cx.observe(&input, |_, _, cx| cx.notify()).detach();
        drafts.insert(key.to_owned(), (hint, input.clone()));
        input
    }

    pub(super) fn attach_composer(
        &self,
        log: AgentChat,
        field: &Entity<TextareaState>,
        props: &ComposerProps,
        stream: &'static str,
        cx: &Cx,
    ) -> AgentChat {
        let draft = field.clone();
        let send = cx.listener(move |a, text: &SharedString, w, cx| {
            // AgentChat clears before its callback. Keep the exact submitted text
            // editable until the receipt arrives and only clear an unchanged draft.
            draft.update(cx, |input, cx| input.set_value(text.clone(), w, cx));
            a.send_message(stream, text.clone(), draft.clone(), w, cx);
            cx.notify();
        });
        let mut chat = log
            .composer(field, move |text, w, cx| send(&text, w, cx))
            .sending(props.state != "ready");
        if props.on_stop {
            let stop = cx.listener(move |a, _: &(), _, cx| a.reply(stream, "stop", cx));
            chat = chat.on_stop(move |w, cx| stop(&(), w, cx));
        }
        chat
    }

    fn move_to_worker(&mut self, worker: &str, w: &mut Window, cx: &mut Cx) {
        if self.busy {
            return;
        }
        let Some(dep) = self.view.route.department else {
            return;
        };
        let Some(issue) = self.view.data.index.issues.iter().find(|i| {
            i.department_id == dep
                && i.worker
                    .as_ref()
                    .is_some_and(|p| p.id.to_string() == worker)
        }) else {
            return;
        };
        let id = issue.id;
        let draft = self.draft_for("room", cx);
        if !draft.is_empty() {
            let source = format!("room:{dep}");
            let target = format!("log:{id}");
            let Some((_, from)) = self.view.product.chat.drafts.get(&source).cloned() else {
                return;
            };
            if from.read(cx).is_composing(cx) {
                return;
            }
            let worker = issue.worker.as_ref().unwrap();
            let props = ComposerProps {
                to: Some(Person {
                    id: worker.id.to_string(),
                    name: worker.name.clone(),
                    kind: worker.kind.clone(),
                }),
                ..Default::default()
            };
            let destination = self.chat_field(&target, &props, w, cx);
            if destination.read(cx).is_composing(cx) {
                return;
            }
            let previous = destination.read(cx).value(cx);
            let text = if previous.is_empty() {
                draft
            } else {
                format!("{previous}\n{draft}")
            };
            destination.update(cx, |d, cx| d.set_value(text, w, cx));
            from.update(cx, |d, cx| d.set_value("", w, cx));
        }
        self.navigate(Route {
            department: Some(dep),
            issue: Some(id),
            page: Page::Home,
        });
    }

    pub(super) fn recipient(
        &self,
        props: &ComposerProps,
        w: &Window,
        cx: &Cx,
    ) -> Option<AnyElement> {
        let to = props.to.as_ref()?;
        if props.recipients.len() <= 1 {
            return None;
        }
        let c = self.palette();
        let label = format!("{} {}", self.tr("To", "받는 사람"), to.name);
        let trigger = row()
            .flex_none()
            .h(px(if issue::phone(w) { 44. } else { 36. }))
            .px(px(S2))
            .rounded(px(PILL))
            .bg(c.muted)
            .text_color(c.ink)
            .ty((13., 20., 500.))
            .child(avatar(to, 20., c))
            .child(to.name.clone())
            .child(vector(icons::CHEVRON_DOWN, 24., 2., 16., c.ink).probe("icon"))
            .probe("v-to");
        let mut menu = DropdownMenu::new("recipient", self.stack.clone())
            .theme(self.theme())
            .aria_label(label)
            .trigger(trigger);
        #[cfg(feature = "specimen")]
        {
            let theme = self.theme();
            menu = menu.observe_bounds(&charlotte_gpui::BoundsObserver::new(move |part, b| {
                use charlotte_gpui::Part;
                use probe::capture::observed;
                match part {
                    Part::MenuSurface => {
                        observed("dropdown-menu-content", b, menu_surface(theme), None)
                    }
                    Part::MenuItem(_) => observed(
                        "dropdown-menu-radio-item",
                        b,
                        StyleRefinement::default().rounded(px(charlotte_gpui::theme::RADIUS_MD)),
                        None,
                    ),
                    _ => {}
                }
            }));
        }
        for person in &props.recipients {
            let id = person.id.clone();
            let select = cx.listener(move |app, _: &(), w, cx| {
                app.move_to_worker(&id, w, cx);
                cx.notify()
            });
            let p = person.clone();
            menu = menu.radio_item(
                MenuRow::new(person.name.clone())
                    .leading(move || avatar(&p, 24., c))
                    .secondary(role(self.ko, person)),
                person.id == to.id,
                move |w, cx| select(&(), w, cx),
            );
        }
        Some(div().flex_none().mr(px(S1)).child(menu).into_any_element())
    }

    pub(super) fn note(&self, props: &ComposerProps) -> AnyElement {
        let note = if props.state == "sending" {
            Some(self.tr("Sending…", "보내는 중…"))
        } else {
            props.note.as_deref()
        };
        let d = div()
            .flex_none()
            .min_h(px(22.))
            .pt(px(2.))
            .px(px(S4))
            .ty(QUIET)
            .text_color(self.palette().sub);
        if let Some(text) = note {
            d.words("v-note", text.to_owned())
        } else {
            d.probe("v-note")
        }
    }

    pub(super) fn with_mentions(
        &mut self,
        container: Div,
        origin: std::rc::Rc<std::cell::Cell<Point<Pixels>>>,
        field: &Entity<TextareaState>,
        props: &ComposerProps,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let input = field.read(cx);
        if props.mentions.is_empty()
            || !input.focus_handle(cx).is_focused(w)
            || input.is_composing(cx)
        {
            return container;
        }
        let cursor = input.selected_range(cx);
        let state = &mut self.view.product.chat.mentions;
        if !cursor.is_empty() {
            state.cursor = None;
            return container;
        }
        let cursor = cursor.start;
        let who = Some((field.entity_id(), cursor));
        if state.cursor != who {
            *state = Mentions {
                cursor: who,
                ..Default::default()
            };
        }
        if state.dismissed {
            return container;
        }
        let Some((start, items)) = suggestions(&input.value(cx), cursor, &props.mentions) else {
            return container;
        };
        let count = items.len();
        let index = state.selected % count;
        let scroll = state.scroll.clone();
        let c = self.palette();
        let selected = items[index].name.clone();
        let mut menu = col()
            .min_w(px(240.))
            .max_w_full()
            .max_h(w.viewport_size().height * 0.4)
            .p(px(S1))
            .border_1()
            .border_color(c.border)
            .rounded(px(R2))
            .bg(c.card)
            .id("mention-list")
            .role(Role::ListBox)
            .aria_label(self.tr("Mentions", "멘션"))
            .overflow_y_scroll()
            .track_scroll(&scroll);
        for (i, p) in items.into_iter().enumerate() {
            let field = field.clone();
            let name = p.name.clone();
            let kind = if p.kind == "department" {
                self.tr("department", "부서")
            } else {
                role(self.ko, p)
            };
            let face = if p.kind == "department" {
                avatar(
                    &Person {
                        kind: "coordinator".into(),
                        ..p.clone()
                    },
                    24.,
                    c,
                )
            } else {
                avatar(p, 24., c)
            };
            menu = menu.child(
                row()
                    .flex_none()
                    .min_h(px(if issue::phone(w) { 44. } else { 40. }))
                    .px(px(S3))
                    .rounded(px(R1))
                    .when(i == index, |d| d.bg(c.muted))
                    .id(("mention", i))
                    .role(Role::ListBoxOption)
                    .aria_selected(i == index)
                    .when(i == index, |d| d.aria_active_descendant())
                    .aria_label(format!("{name} {kind}"))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(cx.listener(move |a, _, w, cx| {
                        a.view.product.chat.mentions.dismissed = true;
                        insert(&field, start, cursor, &name, w, cx)
                    }))
                    .child(face)
                    .child(p.name.clone())
                    .child(div().ty(QUIET).text_color(c.sub).words("v-quiet", kind))
                    .probe("button"),
            );
        }
        let field = field.clone();
        // Inputs dispatch bound actions before raw key events. Only override
        // navigation while the focused editor has an open suggestion list.
        let tab_field = field.clone();
        let tab = selected.clone();
        container
            .key_context("AkaitoMentions")
            .capture_action(cx.listener(move |_, _: &AcceptMention, w, cx| {
                cx.stop_propagation();
                insert(&tab_field, start, cursor, &tab, w, cx);
            }))
            .capture_action(
                cx.listener(move |a, _: &gpui_component::input::MoveUp, _, cx| {
                    cx.stop_propagation();
                    let state = &mut a.view.product.chat.mentions;
                    state.selected = (index + count - 1) % count;
                    state.scroll.scroll_to_item(state.selected);
                    cx.notify();
                }),
            )
            .capture_action(
                cx.listener(move |a, _: &gpui_component::input::MoveDown, _, cx| {
                    cx.stop_propagation();
                    let state = &mut a.view.product.chat.mentions;
                    state.selected = (index + 1) % count;
                    state.scroll.scroll_to_item(state.selected);
                    cx.notify();
                }),
            )
            .capture_action(
                cx.listener(move |_, ev: &gpui_component::input::Enter, w, cx| {
                    if ev.shift || field.read(cx).is_composing(cx) {
                        return;
                    }
                    cx.stop_propagation();
                    insert(&field, start, cursor, &selected, w, cx);
                }),
            )
            .capture_key_down(cx.listener(move |a, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape"
                    && e.keystroke.modifiers == Modifiers::none()
                    && !e.keystroke.is_ime_in_progress()
                {
                    a.view.product.chat.mentions.dismissed = true;
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(
                canvas(
                    move |bounds, w, cx| {
                        // Anchor above the actual form, including soft-wrapped drafts.
                        let mut popup = menu.probe("v-mentions");
                        let space = size(
                            AvailableSpace::Definite(bounds.size.width),
                            AvailableSpace::MinContent,
                        );
                        let measured = popup.layout_as_root(space, w, cx);
                        popup.prepaint_at(
                            origin.get() - point(px(0.), measured.height + px(S1)),
                            w,
                            cx,
                        );
                        popup
                    },
                    |_, mut popup, w, cx| popup.paint(w, cx),
                )
                .absolute()
                .inset_0(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{MentionTarget, suggestions, token};
    #[test]
    fn matches_only_server_boundaries_and_normalized_prefixes() {
        let people = [
            MentionTarget {
                name: "한 글".into(),
                ..Default::default()
            },
            MentionTarget {
                name: "Ｍina".into(),
                ..Default::default()
            },
        ];
        for prefix in ["", " ", ",", "；", "【", "「", "‘", " '"] {
            let q = format!("{prefix}@\"한  글");
            let (at, r) = suggestions(&q, q.len(), &people).unwrap();
            assert_eq!(at, prefix.len());
            assert_eq!(r[0].name, "한 글");
        }
        assert_eq!(suggestions("@mi", 3, &people).unwrap().1[0].name, "Ｍina");
        for q in ["a@mi", "a'@mi", "@mi\n"] {
            assert!(suggestions(q, q.len(), &people).is_none());
        }
    }
    #[test]
    fn escapes_quoted_mentions() {
        assert_eq!(token("작업자42"), "@작업자42");
        assert_eq!(token("한"), "@한");
        assert_eq!(token("a \"b\\c"), r#"@"a \"b\\c""#);
    }
}
