use super::*;
use akaito_desktop::{Error, IssueEdit};
use charlotte_gpui::{DropdownMenu, MenuRow, Select};
use gpui_component::{
    Sizable, Size,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
};
use issue::{icon_size, phone, small_size};
use std::collections::HashMap;
use std::time::Instant;

use uuid::Uuid;

mod picker;

// Charlotte keeps the callback that opened the menu. A poll can replace
// the result under review before the user chooses Done.
#[derive(PartialEq)]
struct ChoiceContext {
    generation: u64,
    route: Route,
    review: Option<(String, Option<Uuid>)>,
}

fn choice_context(generation: u64, view: &crate::WorkspaceView) -> ChoiceContext {
    let route = view.route;
    let review = route
        .issue
        .and_then(|id| view.data.details.get(&id))
        .map(|detail| {
            let issue = &detail.issue;
            (
                issue.status.clone(),
                issue.latest_run.as_ref().map(|run| run.id),
            )
        });
    ChoiceContext {
        generation,
        route,
        review,
    }
}

// Only drafts and pending saves leave the page. Controls belong to the
// visible issue, and a late response must still update its original issue.
#[derive(Default)]
pub(crate) struct Drafts(HashMap<Uuid, Edits>);

impl Drafts {
    pub(super) fn store(&mut self, id: Uuid, mut edits: Edits) {
        if !edits.drafts.is_empty() || !edits.saving.is_empty() {
            edits.title = None;
            edits.description = None;
            edits.label = None;
            edits.picker = None;
            self.0.insert(id, edits);
        }
    }

    pub(super) fn take(&mut self, id: Uuid) -> Edits {
        self.0.remove(&id).unwrap_or_default()
    }

    pub(crate) fn leave_workspace(&mut self) {
        // Workspace changes invalidate callbacks from the old generation.
        self.0.retain(|_, edits| {
            edits.saving.clear();
            edits.queued.clear();
            !edits.drafts.is_empty()
        });
    }
}

impl crate::WorkspaceView {
    fn edits_for(&mut self, id: Uuid) -> &mut Edits {
        if self.route.issue == Some(id) {
            &mut self.product.issue.edits
        } else {
            self.product.drafts.0.entry(id).or_default()
        }
    }
}

#[derive(Default)]
pub(super) struct Edits {
    title: Option<Editor>,
    description: Option<Editor>,
    label: Option<Entity<InputState>>,
    drafts: HashMap<&'static str, String>,
    queued: HashMap<&'static str, IssueEdit>,
    saving: HashMap<&'static str, Uuid>,
    errors: HashMap<&'static str, &'static str>,
    picker: Option<picker::Picker>,
}
struct Editor {
    input: Entity<TextareaState>,
    saved: String,
}

impl Edits {
    fn queue_if_saving(&mut self, field: &'static str, edit: &IssueEdit) -> bool {
        if !self.saving.contains_key(field) {
            return false;
        }
        if matches!(edit, IssueEdit::Title(_) | IssueEdit::Description(_)) {
            self.queued.insert(field, edit.clone());
        }
        true
    }

    fn discard(&mut self, field: &'static str) {
        self.drafts.remove(field);
        self.queued.remove(field);
        self.errors.remove(field);
    }

    fn finish(&mut self, field: &'static str, success: Option<&IssueEdit>) -> Option<IssueEdit> {
        self.saving.remove(field);
        self.queued
            .remove(field)
            .filter(|next| Some(next) != success)
    }

    fn clear_saved(&mut self, field: &'static str, saved: &str) -> bool {
        let Some(current) = self.drafts.get(field) else {
            return false;
        };
        let value = if field == "description" {
            current.trim_end()
        } else {
            current.trim()
        };
        if value != saved {
            return false;
        }
        self.drafts.remove(field);
        true
    }

    fn get(&mut self, multiline: bool) -> &mut Option<Editor> {
        if multiline {
            &mut self.description
        } else {
            &mut self.title
        }
    }
}

fn prop(label: &str, content: AnyElement, c: Palette, narrow: bool) -> AnyElement {
    row()
        .gap_0()
        .flex_none()
        .min_h(px(if narrow { 44. } else { 40. }))
        .child(
            div()
                .ty(QUIET)
                .text_color(c.sub)
                .flex_none()
                .w(px(84.))
                .words("v-quiet", label.to_owned()),
        )
        .child(col().flex_1().child(content).probe("dd"))
        .probe("v-prop")
}
#[derive(IntoElement)]
struct ChoiceArrow {
    open: bool,
    color: Rgba,
}

impl RenderOnce for ChoiceArrow {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let target = f32::from(self.open);
        let now = std::time::Instant::now();
        let state = w.use_keyed_state("choice-arrow", cx, |_, _| motion::Travel::new(target, now));
        let angle = state.update(cx, |track, cx| {
            track.chevron(target, now, cx.reduce_motion())
        });
        if angle != target {
            w.request_animation_frame();
        }
        vector(icons::CHEVRON_DOWN, 24., 2., 16., self.color)
            .with_transformation(Transformation::rotate(radians(
                angle * std::f32::consts::PI,
            )))
            .probe("icon")
    }
}

fn value() -> Div {
    row().px(px(S3)).ty((14., 20., 500.))
}
fn single_line(text: &str) -> String {
    let mut breaks = false;
    text.chars()
        .filter_map(|ch| {
            let found = matches!(ch, '\n' | '\r');
            let keep = !(breaks && found);
            breaks = found;
            keep.then_some(if found { ' ' } else { ch })
        })
        .collect()
}
impl Desktop {
    pub(super) fn editable(
        &mut self,
        f: &Field<String>,
        multiline: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let narrow = phone(w);
        let c = self.palette();
        let key = if multiline { "description" } else { "title" };
        let name = if multiline {
            "v-description"
        } else {
            "v-title"
        };
        let label = if multiline {
            self.tr("Description", "설명")
        } else {
            self.tr("Title", "제목")
        };
        let placeholder = if multiline {
            self.tr("Add a description", "설명 쓰기")
        } else {
            ""
        };
        let ty = match (multiline, narrow) {
            (true, true) => (INPUT_SIZE, 22., 400.),
            (true, false) => BODY,
            (false, true) => (22., 30., 600.),
            (false, false) => (24., 32., 600.),
        };
        let mut outer = col().flex_none().ty(ty);
        if !f.on_change {
            if multiline {
                outer = outer.ty(BODY);
            }
            return if f.value.is_empty() {
                outer.probe(name)
            } else {
                let text = SharedString::from(f.value.clone());
                outer
                    .id(key)
                    .when(!multiline, |d| {
                        d.role(Role::Heading).aria_label(text.clone())
                    })
                    .child(conversation::selectable(text.clone()))
                    .measure(name, Some(text), None)
            };
        }
        let edits = &mut self.view.product.issue.edits;
        let draft = edits.drafts.get(key);
        let slot = if multiline {
            &mut edits.description
        } else {
            &mut edits.title
        };
        let editor = slot.get_or_insert_with(|| {
            let input = cx.new(|cx| {
                TextareaState::new(w, cx)
                    .auto_grow(1, usize::MAX)
                    .soft_wrap(true)
                    .submit_on_enter(!multiline)
                    .default_value(draft.unwrap_or(&f.value).clone())
                    .placeholder(placeholder)
            });
            cx.subscribe_in(&input, w, move |a, input, event: &InputEvent, w, cx| {
                let edits = &mut a.view.product.issue.edits;
                let saving = edits.saving.contains_key(key);
                let dirty = edits.drafts.contains_key(key);
                let Some(editor) = edits.get(multiline).as_mut().filter(|e| e.input == *input)
                else {
                    return;
                };
                let v = input.read(cx).value();
                let composing = input.read(cx).is_composing();
                match event {
                    InputEvent::Change => {
                        if !multiline && !composing && v.contains(['\r', '\n']) {
                            input.update(cx, |state, cx| state.set_value(single_line(&v), w, cx));
                        }
                        if (saving && dirty) || v.as_ref() != editor.saved {
                            edits.drafts.insert(key, input.read(cx).value().to_string());
                        } else {
                            edits.drafts.remove(key);
                        }
                    }
                    InputEvent::Blur if dirty && !composing => {
                        let next = if multiline { v.trim_end() } else { v.trim() };
                        if (!saving && next == editor.saved) || (!multiline && next.is_empty()) {
                            input.update(cx, |state, cx| {
                                state.set_value(editor.saved.clone(), w, cx)
                            });
                            edits.discard(key);
                        } else {
                            a.save_edit(
                                if multiline {
                                    IssueEdit::Description(next.into())
                                } else {
                                    IssueEdit::Title(next.into())
                                },
                                cx,
                            );
                        }
                    }
                    _ => {}
                }
                cx.notify();
            })
            .detach();
            Editor {
                input,
                saved: f.value.clone(),
            }
        });
        if editor.saved != f.value {
            editor.saved.clone_from(&f.value);
            if draft.is_none() {
                editor
                    .input
                    .update(cx, |input, cx| input.set_value(f.value.clone(), w, cx));
            }
        }
        let input = editor.input.clone();
        let text = input.read(cx).value();
        let focused = input.read(cx).focus_handle(cx).is_focused(w);
        let editor = Textarea::new(&input)
            .with_size(Size::Small)
            .appearance(false)
            .bordered(false)
            .aria_label(label)
            .ty(ty)
            .text_color(c.ink)
            // Small Textarea includes two pixels of inset on each side of the line.
            .py(px(if narrow && !multiline { 7. } else { S1 } - 2.))
            .rounded(px(R1));
        let field = col()
            .mx(px(-S2))
            .my(px(-S1))
            .rounded(px(R1))
            .when(focused, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset(px(-2.))
                        .rounded(px(R1 + 2.))
                        .border_2()
                        .border_color(c.ink),
                )
            })
            .id(key)
            .when(!focused, |d| d.hover(move |s| s.bg(c.muted)))
            .capture_key_down(cx.listener(move |a, e: &KeyDownEvent, w, cx| {
                if input.read(cx).is_composing() {
                    return;
                }
                let pressed = e.keystroke.key.as_str();
                let leave = pressed == "escape"
                    || pressed == "enter"
                        && (!multiline
                            || e.keystroke.modifiers.platform
                            || e.keystroke.modifiers.control);
                if !leave {
                    return;
                }
                let edits = &mut a.view.product.issue.edits;
                if pressed == "escape"
                    && let Some(editor) = edits.get(multiline)
                    && editor.input == input
                {
                    input.update(cx, |state, cx| state.set_value(editor.saved.clone(), w, cx));
                    edits.discard(key);
                }
                cx.stop_propagation();
                w.prevent_default();
                a.focus.focus(w, cx);
                cx.notify();
            }))
            .child(editor.measure(
                "v-edit",
                Some(if text.is_empty() {
                    placeholder.into()
                } else {
                    text
                }),
                None,
            ));
        outer
            .child(field)
            .when_some(
                f.problem
                    .as_deref()
                    .or(self.view.product.issue.edits.errors.get(key).copied()),
                |d, message| d.child(self.issue_problem(key, message)),
            )
            .probe(name)
    }

    fn choice(
        &self,
        field: &Field<String>,
        key: &'static str,
        narrow: bool,
        cx: &Cx,
    ) -> AnyElement {
        let c = self.palette();
        let state = key == "status";
        let display = |v: &str| {
            if state {
                status_label(self.ko, v)
            } else {
                akaito_desktop::adapt::priority_label(v, self.ko)
            }
        };
        if !field.on_change {
            return value()
                .when(state, |d| d.child(status(&field.value, c, false)))
                .words("v-value", display(&field.value));
        }
        let options = if state {
            ["open", "in_progress", "in_review", "done", "canceled"]
        } else {
            ["none", "urgent", "high", "medium", "low"]
        };
        let opened = choice_context(self.auth.generation, &self.view);
        let handle = cx.listener(move |a, next: &SharedString, _, cx| {
            if a.auth.generation == opened.generation
                && a.view.route == opened.route
                && (!state || choice_context(a.auth.generation, &a.view) == opened)
            {
                if state {
                    if let Some(issue) = opened
                        .route
                        .issue
                        .and_then(|id| a.view.data.details.get(&id))
                    {
                        a.submit(live::status_action(&issue.issue, next), cx);
                    }
                } else {
                    a.save_edit(IssueEdit::Priority(next.to_string()), cx);
                }
            }
        });
        let chosen = value()
            .when(state, |d| {
                d.child(status(&field.value, Palette { ink: c.sub, ..c }, false))
            })
            .words("v-value", display(&field.value));
        let trigger = move |open| {
            let arrow = div()
                .flex_none()
                .opacity(0.6)
                .child(ChoiceArrow { open, color: c.sub });
            row()
                .w_full()
                .min_h(px(if narrow { 44. } else { 36. }))
                .border_1()
                .border_color(transparent_black())
                .pr(px(S2))
                .rounded_full()
                .hover(move |d| d.bg(c.muted))
                .child(row().flex_1().child(chosen).probe("select-value"))
                .child(arrow)
                .probe("v-choice")
        };
        let theme = self.theme();
        let mut select = Select::new(key, self.stack.clone())
            .aria_label(if state {
                self.tr("Status", "상태")
            } else {
                self.tr("Priority", "우선순위")
            })
            .trigger_with(trigger)
            .style(charlotte_gpui::MenuStyle {
                trigger_outline_radius: Some(px(PILL)),
                keep_leading: true,
                min_width: Some(px(128.)),
                shadows: Some(overlay_shadows()),
                row_height: Some(px(if narrow { 44. } else { 32. })),
                font_family: Some(SANS.into()),
                text_weight: Some(FontWeight::MEDIUM),
                line_height: Some(px(20.)),
                indicator_size: Some(px(16.)),
                indicator_color: Some(c.sub.into()),
                ..Default::default()
            })
            .theme(theme)
            .disabled(if state {
                self.busy
            } else {
                self.view.product.issue.edits.saving.contains_key(key)
            })
            .value(field.value.clone())
            .on_change(move |v, w, cx| handle(&v, w, cx));
        for option in options {
            let row = MenuRow::new(display(option));
            let row = if state {
                row.leading_with(move |closing| {
                    status_icon(option, Palette { ink: c.sub, ..c }, false, !closing)
                })
            } else {
                row
            };
            select = select.option_row(option, row);
        }
        #[cfg(feature = "specimen")]
        let select = select.observe_bounds(&menu_observer(
            theme,
            MenuContent::Choices(options.into_iter().map(display).collect()),
        ));
        col()
            .child(select)
            .when_some(
                field
                    .problem
                    .as_deref()
                    .or(self.view.product.issue.edits.errors.get(key).copied()),
                |d, problem| d.child(self.issue_problem(key, problem)),
            )
            .into_any_element()
    }

    fn labels(&mut self, l: &Labels, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let c = self.palette();
        let field = &l.field;
        let mut tags = row().gap(px(6.)).flex_wrap().py(px(S1)).px(px(S2));
        for name in &field.value {
            tags = tags.child(
                div()
                    .py(px(2.))
                    .px(px(10.))
                    .ty(QUIET)
                    .bg(c.muted)
                    .rounded(px(PILL))
                    .words("v-tag", name.clone()),
            );
        }
        if !field.on_change && field.value.is_empty() {
            tags = tags.child(self.tr("None", "없음"));
        }
        let saving = self.view.product.issue.edits.saving.contains_key("labels");
        let label = self.tr("New label", "새 라벨");
        if field.on_change && self.view.product.issue.edits.label.is_none() {
            let trigger = row()
                .justify_center()
                .size(px(if phone(w) { 44. } else { 36. }))
                .rounded_full()
                .hover(move |d| d.bg(c.muted))
                .child(icon(icons::PLUS, 16., c.sub))
                .probe("dropdown-menu-trigger");
            let mut menu = DropdownMenu::new("change-labels", self.stack.clone())
                .style(dropdown_style(w, c))
                .aria_label(self.tr("Change labels", "라벨 바꾸기"))
                .theme(self.theme())
                .disabled(saving)
                .trigger(trigger);
            let mut all = std::collections::HashSet::new();
            for name in l.known.iter().chain(&field.value) {
                if !all.insert(name) {
                    continue;
                }
                // Capture the name and direction shown to the user. A poll
                // can add other labels before this menu is dismissed.
                let selected = field.value.contains(name);
                let edit = if selected {
                    IssueEdit::RemoveLabel(name.clone())
                } else {
                    IssueEdit::AddLabel(name.clone())
                };
                let issue = self.view.route.issue;
                let generation = self.auth.generation;
                menu = menu.checkbox_item(
                    MenuRow::new(name.clone()),
                    selected,
                    Self::action(cx, move |a, _, cx| {
                        if a.auth.generation == generation && issue == a.view.route.issue {
                            a.save_edit(edit.clone(), cx);
                        }
                    }),
                );
            }
            menu = menu.item(
                label,
                Self::action(cx, move |a, w, cx| {
                    let input = cx.new(|cx| InputState::new(w, cx).placeholder(label));
                    input.read(cx).focus_handle(cx).focus(w, cx);
                    a.view.product.issue.edits.label = Some(input);
                }),
            );
            tags = tags.child(menu);
        }
        let mut out = col().child(tags.probe("v-tags"));
        if field.on_change
            && let Some(input) = self.view.product.issue.edits.label.clone()
        {
            let values = field.value.clone();
            let submit = move |a: &mut Desktop, cx: &mut Cx| {
                if !saving && let Some(input) = &a.view.product.issue.edits.label {
                    let name = input.read(cx).value().trim().to_owned();
                    if name.is_empty() || values.contains(&name) {
                        a.view.product.issue.edits.label = None;
                    } else {
                        a.save_edit(IssueEdit::AddLabel(name), cx);
                    }
                }
                cx.notify();
            };
            let click = submit.clone();
            let add = Button::new("add-label")
                .size(small_size(w))
                .label(self.tr("Add", "더하기"))
                .disabled(saving)
                .on_click(cx.listener(move |a, _, _, cx| click(a, cx)));
            let text = input.read(cx).value();
            let editor = Input::new(&input)
                .appearance(false)
                .bordered(false)
                .aria_label(label)
                .disabled(saving)
                .ty(if phone(w) { (16., 20., 400.) } else { QUIET })
                .h(px(if phone(w) { 44. } else { 32. }))
                .rounded(px(PILL))
                .border_1()
                .border_color(c.line);
            let form = row()
                .px(px(S2))
                .pb(px(S2))
                .capture_key_down(cx.listener(move |a, e: &KeyDownEvent, w, cx| {
                    if input.read(cx).is_composing() {
                        return;
                    }
                    match e.keystroke.key.as_str() {
                        "escape" => {
                            a.view.product.issue.edits.label = None;
                            cx.notify();
                        }
                        "enter" => submit(a, cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                    w.prevent_default();
                }))
                .child(div().flex_1().min_w_0().child(editor.measure(
                    "input",
                    Some(if text.is_empty() { label.into() } else { text }),
                    None,
                )))
                .child(control(
                    add,
                    self.theme().customize(|t| t.card = t.muted),
                    ButtonVariant::Outline,
                    "button",
                ))
                .probe("v-new-label");
            out = out.child(form);
        }
        out.when_some(
            field.problem.as_deref().or(self
                .view
                .product
                .issue
                .edits
                .errors
                .get("labels")
                .copied()),
            |d, problem| d.child(self.issue_problem("labels", problem)),
        )
        .into_any_element()
    }

    pub(super) fn property_list(
        &mut self,
        p: &Properties,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Vec<AnyElement> {
        let narrow = phone(w);
        let c = self.palette();
        let mut dl = col().flex_none().child(prop(
            self.tr("Status", "상태"),
            self.choice(&p.status, "status", narrow, cx),
            c,
            narrow,
        ));
        if let Some(priority) = &p.priority {
            dl = dl.child(prop(
                self.tr("Priority", "우선순위"),
                self.choice(priority, "priority", narrow, cx),
                c,
                narrow,
            ));
        }
        let worker = if let Some(person) = &p.worker {
            value()
                .child(avatar(person, 22., c))
                .child(person.name.clone())
                .probe("v-value")
        } else {
            value().words("v-value", self.tr("Nobody yet", "아직 없음"))
        };
        dl = dl.child(prop(self.tr("Worker", "작업자"), worker, c, narrow));
        if let Some(labels) = &p.labels {
            dl = dl.child(prop(
                self.tr("Labels", "라벨"),
                self.labels(labels, w, cx),
                c,
                narrow,
            ));
        }
        let room = link(
            value().underline().text_decoration_color(c.line),
            &p.room.href,
            "property-room",
            cx,
        )
        .hover(|s| s.underline())
        .when(narrow, |d| {
            d.min_h(px(44.))
                .min_w(px(44.))
                .justify_center()
                .self_start()
        })
        .child(p.room.name.clone())
        .probe("v-value");
        dl = dl.child(prop(self.tr("Room", "대화방"), room, c, narrow));
        for fact in &p.facts {
            dl = dl.child(prop(
                &fact.label,
                value().child(fact.value.clone()).probe("v-value"),
                c,
                narrow,
            ));
        }
        let mut content = vec![dl.probe("v-props")];
        if let Some(related) = &p.related
            && (!related.items.is_empty() || related.on_add)
        {
            let mut header = row().child(
                div()
                    .flex_1()
                    .pr(px(S3))
                    .pb(px(S1))
                    .ty(TINY)
                    .text_color(c.sub)
                    .words("h3", self.tr("Related issues", "관련 이슈")),
            );
            if related.on_add {
                let btn = Button::new("add-related")
                    .theme(self.theme())
                    .variant(ButtonVariant::Ghost)
                    .size(icon_size(w))
                    .icon(icon(icons::PLUS, 16., c.sub))
                    .aria_label(self.tr("Add a related issue", "관련 이슈 더하기"))
                    .on_click(cx.listener(|a, _, w, cx| a.open_picker(w, cx)));
                header = header.child(div().flex_none().rounded_full().child(btn).probe("button"));
            }
            let mut section = col().flex_none().child(header.probe("v-line"));
            for i in &related.items {
                let mut line = row().child(issue_link(i, "related", c, cx));
                if related.on_remove && !self.view.product.issue.edits.saving.contains_key("unlink")
                {
                    let id = i.id.clone();
                    let label = if self.ko {
                        format!("관련 이슈에서 #{} 빼기", i.number)
                    } else {
                        format!("Remove #{} from related issues", i.number)
                    };
                    let remove = Button::new(SharedString::from(format!("remove-{id}")))
                        .theme(self.theme())
                        .variant(ButtonVariant::Ghost)
                        .size(icon_size(w))
                        .icon(icon(icons::X, 16., c.sub))
                        .aria_label(label)
                        .on_click(cx.listener(move |a, _, _, cx| {
                            if let Ok(id) = id.parse() {
                                a.save_edit(IssueEdit::RemoveRelation(id), cx);
                            }
                        }));
                    line = line.child(
                        div()
                            .flex_none()
                            .rounded_full()
                            .child(remove)
                            .probe("button"),
                    );
                }
                section = section.child(line.probe("v-line"));
            }
            if let Some(message) = self.view.product.issue.edits.errors.get("unlink") {
                section = section.child(self.issue_problem("unlink", message));
            }
            content.push(section.probe("v-related"));
        }
        content
    }
}

impl Desktop {
    fn edit_error(&self, error: Error) -> &'static str {
        match error {
            Error::LabelLimit => self.tr(
                "Remove a label first. Each issue can have 16 labels and each workspace can have 256.",
                "라벨을 먼저 빼 주세요. 이슈당 16개, 작업 공간당 256개까지 사용할 수 있어요.",
            ),
            Error::RelationLimit => self.tr(
                "Each issue can have up to 50 related issues. Remove a link first.",
                "이슈당 관련 이슈를 50개까지 연결할 수 있어요. 먼저 연결을 하나 빼 주세요.",
            ),
            Error::Status(403) => self.tr("This action isn’t available.", "이 작업을 할 수 없습니다."),
            Error::Status(404) => self.tr("This item is no longer available.", "이 항목을 더 이상 사용할 수 없습니다."),
            Error::Status(409) => self.tr("This request has changed. Check its current status.", "요청이 변경되었습니다. 현재 상태를 확인해 주세요."),
            Error::Status(400 | 413 | 415 | 422) => self.tr("Check the details and try again.", "입력 내용을 확인한 후 다시 시도해 주세요."),
            _ => self.tr("Couldn’t confirm the change. Check the current status before retrying.",
                "변경 결과를 확인할 수 없습니다. 현재 상태를 확인한 후 다시 시도해 주세요."),
        }
    }

    // Blurring one editor can focus another in the same event. Keep writes
    // independent, and share retry keys with the other workspace actions.
    fn save_edit(&mut self, edit: IssueEdit, cx: &mut Cx) {
        let Some(id) = self.view.route.issue else {
            return;
        };
        let Some(detail) = self.view.data.details.get(&id) else {
            return;
        };
        if matches!(detail.issue.status.as_str(), "done" | "canceled") {
            return;
        }
        self.send_edit(id, edit, cx);
    }

    fn send_edit(&mut self, id: Uuid, edit: IssueEdit, cx: &mut Cx) {
        let field = match edit {
            IssueEdit::Title(_) => "title",
            IssueEdit::Description(_) => "description",
            IssueEdit::Priority(_) => "priority",
            IssueEdit::AddLabel(_) | IssueEdit::RemoveLabel(_) => "labels",
            IssueEdit::AddRelation(_) => "link",
            IssueEdit::RemoveRelation(_) => "unlink",
        };
        if self.view.edits_for(id).queue_if_saving(field, &edit) {
            return;
        }
        let prepared = edit.action(id).and_then(|body| {
            let payload = body.to_string();
            let key = self.view.action_key(&payload)?;
            Ok((body, payload, key))
        });
        let (body, payload, key) = match prepared {
            Ok(values) => values,
            Err(error) => {
                let problem = self.edit_error(error);
                self.view.edits_for(id).errors.insert(field, problem);
                cx.notify();
                return;
            }
        };
        let owner = self.view.client.clone();
        let generation = self.auth.generation;
        let edits = self.view.edits_for(id);
        edits.errors.remove(field);
        edits.saving.insert(field, key);
        let picker_id = edits.picker.as_ref().map(|p| p.input.entity_id());
        let work = cx
            .background_executor()
            .spawn(async move { owner.ok_or(Error::Offline)?.action(key, &body) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |app, w, cx| {
                let Some(result) = app.auth.current(generation, result) else {
                    return;
                };
                if result.is_ok() {
                    app.view.succeeded(&payload);
                } else if result.as_ref().err().is_some_and(|e| e.rejected()) {
                    app.view.pending.remove(&payload);
                }
                app.view.revision = app.view.revision.wrapping_add(1);
                app.refresh_at = Instant::now();
                cx.notify();
                if matches!(result, Err(Error::Ended)) {
                    app.failure(Error::Ended);
                    return;
                }
                let problem = result.err().map(|e| app.edit_error(e));
                let edits = app.view.edits_for(id);
                if edits.saving.get(field) != Some(&key) {
                    return;
                }
                let queued = edits.finish(field, problem.is_none().then_some(&edit));
                if field == "link"
                    && picker_id != edits.picker.as_ref().map(|p| p.input.entity_id())
                {
                    return;
                }
                if let Some(problem) = problem {
                    if queued.is_none()
                        && (!matches!(field, "title" | "description")
                            || edits.drafts.contains_key(field))
                    {
                        edits.errors.insert(field, problem);
                    }
                } else {
                    match edit {
                        IssueEdit::AddLabel(_) => edits.label = None,
                        IssueEdit::AddRelation(_) => {
                            if let Some(picker) = edits.picker.take() {
                                picker.handle.close(w, cx);
                            }
                        }
                        IssueEdit::Title(ref saved) | IssueEdit::Description(ref saved) => {
                            let multiline = field == "description";
                            // Don't overwrite typing that followed the submitted draft.
                            if queued.is_none()
                                && edits
                                    .get(multiline)
                                    .as_ref()
                                    .is_none_or(|e| !e.input.read(cx).is_composing())
                                && edits.clear_saved(field, saved)
                                && let Some(editor) = edits.get(multiline)
                            {
                                editor.saved.clone_from(saved);
                                if editor.input.read(cx).value().as_ref() != saved {
                                    editor.input.update(cx, |input, cx| {
                                        input.set_value(saved.clone(), w, cx)
                                    });
                                }
                            }
                            if let Some(detail) = app.view.data.details.get_mut(&id) {
                                if multiline {
                                    detail.body.clone_from(saved)
                                } else {
                                    detail.issue.title.clone_from(saved)
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(next) = queued {
                    app.send_edit(id, next, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Edits, IssueEdit, Uuid, choice_context, single_line};

    #[test]
    fn latest_blurred_field_is_sent_after_pending_save() {
        let mut view = crate::WorkspaceView::default();
        let first = Uuid::new_v4();
        let other = Uuid::new_v4();
        view.route.issue = Some(first);
        let edits = view.edits_for(first);
        let key = Uuid::new_v4();
        edits.saving.insert("title", key);
        assert!(edits.queue_if_saving("title", &IssueEdit::Title("Second".into())));
        assert!(edits.queue_if_saving("title", &IssueEdit::Title("Third".into())));
        assert!(!edits.queue_if_saving("description", &IssueEdit::Description("Body".into())));
        view.product.reset_issue(Some(first), Some(other), false);
        view.route.issue = Some(other);
        assert!(view.edits_for(other).saving.is_empty());
        let original = view.edits_for(first);
        let next = original
            .finish("title", Some(&IssueEdit::Title("First".into())))
            .unwrap();
        assert_eq!(next, IssueEdit::Title("Third".into()));
        assert_eq!(next.action(first).unwrap()["issue_id"], first.to_string());
    }

    #[test]
    fn draft_and_error_survive_tabs_and_other_issues() {
        let mut view = crate::WorkspaceView::default();
        let first = Some(Uuid::new_v4());
        let other = Some(Uuid::new_v4());
        let edits = &mut view.product.issue.edits;
        edits.drafts.insert("title", "x".repeat(241));
        edits.errors.insert("title", "Rejected");
        edits.drafts.insert("description", "Unsaved".into());
        view.product.reset_issue(first, first, true);
        assert_eq!(view.product.issue.edits.drafts.len(), 2);
        view.product.reset_issue(first, other, false);
        assert!(view.product.issue.edits.drafts.is_empty());
        view.product.reset_issue(other, first, false);
        let edits = &view.product.issue.edits;
        assert_eq!(edits.drafts.get("title"), Some(&"x".repeat(241)));
        assert_eq!(edits.errors.get("title"), Some(&"Rejected"));
        assert_eq!(edits.drafts["description"], "Unsaved");
        assert!(
            crate::WorkspaceView::default()
                .product
                .issue
                .edits
                .drafts
                .is_empty()
        );
    }

    #[test]
    fn clearing_saved_discarded_and_signed_out_drafts() {
        let mut edits = Edits::default();
        edits.drafts.insert("title", "Second ".into());
        edits.drafts.insert("description", " unsaved".into());
        assert!(!edits.clear_saved("title", "First"));
        assert!(edits.clear_saved("title", "Second"));
        assert!(!edits.drafts.contains_key("title"));
        edits.saving.insert("description", Uuid::new_v4());
        assert!(edits.queue_if_saving("description", &IssueEdit::Description(" unsaved".into())));
        let id = Uuid::new_v4();
        let ws = Uuid::new_v4();
        let mut auth = crate::Auth::new(None);
        let drafts = auth.drafts.entry(ws).or_default();
        drafts.store(id, edits);
        drafts.leave_workspace();
        assert!(
            auth.drafts
                .entry(Uuid::new_v4())
                .or_default()
                .take(id)
                .drafts
                .is_empty()
        );
        let mut restored = auth.drafts.get_mut(&ws).unwrap().take(id);
        assert_eq!(restored.drafts["description"], " unsaved");
        assert!(restored.saving.is_empty() && restored.queued.is_empty());
        restored.discard("description");
        assert!(restored.drafts.is_empty());
        restored.drafts.insert("title", "Private".into());
        auth.drafts.get_mut(&ws).unwrap().store(id, restored);
        auth.forget();
        assert!(auth.drafts.is_empty());
    }

    #[test]
    fn later_success_retires_only_superseded_edit_keys() {
        use IssueEdit::*;
        let id = Uuid::new_v4();
        let other = Uuid::new_v4();
        let payload = |edit: IssueEdit| edit.action(id).unwrap().to_string();
        for (old, next, unrelated) in [
            (
                Title("First".into()),
                Title("Second".into()),
                Description("First".into()),
            ),
            (
                Description("First".into()),
                Description("Second".into()),
                Title("First".into()),
            ),
            (
                Priority("low".into()),
                Priority("high".into()),
                Title("First".into()),
            ),
            (
                AddLabel("Straße  Ｆix".into()),
                RemoveLabel("STRASSE fix".into()),
                AddLabel("Other".into()),
            ),
            (
                AddRelation(other),
                RemoveRelation(other),
                AddRelation(Uuid::new_v4()),
            ),
        ] {
            let mut view = crate::WorkspaceView::default();
            let old = payload(old);
            let unrelated = payload(unrelated);
            let key = view.action_key(&old).unwrap();
            assert_eq!(key, view.action_key(&old).unwrap());
            let separate = view.action_key(&unrelated).unwrap();
            let another = next.action(Uuid::new_v4()).unwrap().to_string();
            let third = view.action_key(&another).unwrap();
            let next = payload(next);
            view.action_key(&next).unwrap();
            view.succeeded(&next);
            assert_eq!(separate, view.action_key(&unrelated).unwrap());
            assert_eq!(third, view.action_key(&another).unwrap());
            assert_ne!(key, view.action_key(&old).unwrap());
        }
    }

    #[test]
    fn status_and_symmetric_links_retire_keys_in_submission_order() {
        let id = Uuid::new_v4();
        let other = Uuid::new_v4();
        let mut view = crate::WorkspaceView::default();
        for (first, second) in [
            (
                IssueEdit::AddRelation(other).action(id).unwrap(),
                IssueEdit::RemoveRelation(id).action(other).unwrap(),
            ),
            (
                serde_json::json!({"action":"mark_done","issue_id":id,"reviewed_run_id":null}),
                serde_json::json!({"action":"set_status","issue_id":id,"status":"open"}),
            ),
        ] {
            let first = first.to_string();
            let second = second.to_string();
            view.action_key(&first).unwrap();
            let later = view.action_key(&second).unwrap();
            view.succeeded(&first);
            assert_eq!(later, view.action_key(&second).unwrap());
            view.action_key(&first).unwrap();
            view.succeeded(&first);
            assert_ne!(later, view.action_key(&second).unwrap());
        }
    }

    #[test]
    fn editing_retries_are_bound_to_the_complete_payload() {
        let mut view = crate::WorkspaceView::default();
        let id = uuid::Uuid::new_v4();
        let body = |value: &str| {
            akaito_desktop::IssueEdit::Title(value.into())
                .action(id)
                .unwrap()
                .to_string()
        };
        let first = view.action_key(&body("First")).unwrap();
        let changed = view.action_key(&body("Changed")).unwrap();
        assert_ne!(first, changed);
        assert_eq!(first, view.action_key(&body("First")).unwrap());
        view.succeeded(&body("First"));
        assert_ne!(changed, view.action_key(&body("Changed")).unwrap());
    }

    #[test]
    fn an_open_status_menu_cannot_finish_a_newer_review() {
        #[derive(serde::Deserialize)]
        struct Sample {
            issues: Vec<akaito_desktop::model::Detail>,
        }
        let sample: Sample = serde_json::from_str(include_str!("adapt/sample.json")).unwrap();
        let detail = sample
            .issues
            .into_iter()
            .find(|d| d.issue.status == "in_review" && d.issue.latest_run.is_some())
            .unwrap();
        let mut view = crate::WorkspaceView::default();
        let id = detail.issue.id;
        view.route.issue = Some(id);
        view.data.details.insert(id, detail);
        let menu = choice_context(1, &view);
        assert!(menu == choice_context(1, &view));
        assert!(menu != choice_context(2, &view));
        view.data
            .details
            .get_mut(&id)
            .unwrap()
            .issue
            .latest_run
            .as_mut()
            .unwrap()
            .id = uuid::Uuid::new_v4();
        assert!(menu != choice_context(1, &view));
    }
    #[test]
    fn title_discards_line_breaks_but_keeps_other_whitespace() {
        assert_eq!(single_line("hello\r\n\n한  글"), "hello 한  글");
    }
}
