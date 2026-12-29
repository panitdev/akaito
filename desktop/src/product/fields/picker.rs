//! Related issues use the live index until the user types a query.
use super::*;
use akaito_desktop::model::{Issue, Page as Matches};
use charlotte_gpui::{DialogHandle, dialog_picture};
use std::time::Duration;

pub(super) struct Picker {
    pub handle: DialogHandle,
    pub input: Entity<InputState>,
    term: String,
    task: Option<Task<()>>,
    result: Option<akaito_desktop::Result<Matches<Issue>>>,
}

impl Desktop {
    pub(super) fn open_picker(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(id) = self.view.route.issue else {
            return;
        };
        let generation = self.auth.generation;
        let restore = w.focused(cx).unwrap_or_else(|| self.focus.clone());
        let handle = DialogHandle::default();
        let find = self.tr("Find an issue", "이슈 찾기");
        let input = cx.new(|cx| InputState::new(w, cx).placeholder(find));
        let focus = input.read(cx).focus_handle(cx);
        cx.subscribe(&input, |app, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                app.search_issues(&field, false, cx);
            }
        })
        .detach();
        let edits = &mut self.view.product.issue.edits;
        edits.errors.remove("link");
        edits.picker = Some(Picker {
            handle: handle.clone(),
            input,
            term: String::new(),
            task: None,
            result: None,
        });
        let view = cx.weak_entity();
        dialog(self.tr("Add a related issue", "관련 이슈 더하기"))
            .theme(self.theme())
            .controlled(&handle)
            .initial_focus(&focus)
            .show_close_button(false)
            .cancel_label(self.tr("Cancel", "취소"))
            .body(move |w, cx| {
                view.update(cx, |app, cx| {
                    if app.auth.generation == generation && app.view.route.issue == Some(id) {
                        app.picker_body(id, find, w, cx)
                    } else {
                        col()
                    }
                })
                .unwrap_or_else(|_| col())
            })
            .open(&self.stack, restore, w, cx);
    }

    fn search_issues(&mut self, input: &Entity<InputState>, retry: bool, cx: &mut Cx) {
        let Some(id) = self.view.route.issue else {
            return;
        };
        let edits = &mut self.view.product.issue.edits;
        let Some(picker) = edits.picker.as_mut().filter(|p| p.input == *input) else {
            return;
        };
        edits.errors.remove("link");
        let term = input.read(cx).value().trim().to_owned();
        if !retry && picker.term == term {
            return;
        }
        // Dropping the foreground task cancels both the debounce and
        // delivery of an older result, including a repeated query A-B-A.
        picker.task = None;
        picker.result = None;
        picker.term.clone_from(&term);
        cx.notify();
        if term.is_empty() {
            if retry {
                self.refresh(cx);
            }
            return;
        }
        let owner = self.view.client.clone();
        picker.task = Some(cx.spawn(async move |this, cx| {
            if !retry {
                cx.background_executor()
                    .timer(Duration::from_millis(220))
                    .await;
            }
            let result = cx
                .background_executor()
                .spawn(async move { owner.ok_or(Error::Offline)?.candidates(id, &term) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if matches!(result, Err(Error::Ended)) {
                    app.failure(Error::Ended);
                } else if let Some(picker) = &mut app.view.product.issue.edits.picker {
                    picker.result = Some(result);
                }
                cx.notify();
            });
        }));
    }

    fn picker_body(&self, id: Uuid, find: &'static str, w: &mut Window, cx: &Cx) -> Div {
        let edits = &self.view.product.issue.edits;
        let Some(picker) = &edits.picker else {
            return col();
        };
        let Some(detail) = self.view.data.details.get(&id) else {
            return col();
        };
        let index = &self.view.data.index;
        let (items, partial, loading, error) = if picker.term.is_empty() {
            (
                index.issues.as_slice(),
                index.issues_partial,
                false,
                self.poll_error,
            )
        } else {
            match &picker.result {
                Some(Ok(page)) => (
                    page.items.as_slice(),
                    page.next_before.is_some(),
                    false,
                    None,
                ),
                Some(Err(e)) => (&[][..], false, false, Some(*e)),
                None => (&[][..], false, true, None),
            }
        };
        let (found, partial) = self
            .view
            .adapter(self.ko, false)
            .issue_candidates(detail, items, partial);
        let c = self.palette();
        let narrow = phone(w);
        let input = &picker.input;
        let value = input.read(cx).value();
        let focused = input.read(cx).focus_handle(cx).is_focused(w);
        let editor = Input::new(input)
            .appearance(false)
            .bordered(false)
            .aria_label(find)
            .p_0()
            .size_full()
            .ty(if narrow {
                (INPUT_SIZE, 20., 400.)
            } else {
                QUIET
            })
            .text_color(c.ink);
        let search = move || {
            row()
                .flex_none()
                .h(px(if narrow { 44. } else { 38. }))
                .px(px(S3))
                .rounded_full()
                .bg(c.press)
                .text_color(c.sub)
                .when(focused, |d| {
                    d.shadow(vec![
                        BoxShadow::new(px(0.), px(0.), c.ink.into()).spread_radius(px(2.)),
                    ])
                })
                .child(icon(icons::SEARCH, 16., c.sub))
        };
        let search = charlotte_gpui::dialog_preview(
            search().child(div().flex_1().min_w_0().h_full().child(editor.measure(
                "input",
                Some(value.clone()),
                None,
            ))),
            move || {
                search().child(
                    div()
                        .ty(if narrow {
                            (INPUT_SIZE, 20., 400.)
                        } else {
                            QUIET
                        })
                        .text_color(if value.is_empty() { c.sub } else { c.ink })
                        .truncate()
                        .child(if value.is_empty() {
                            find.into()
                        } else {
                            value.clone()
                        }),
                )
            },
        )
        .probe("v-search");
        let mut body = col().gap(px(S4)).child(search);
        let problem = edits.errors.get("link").copied().or_else(|| {
            error.map(|_| {
                self.tr(
                    "Couldn’t load the latest data. Try again.",
                    "최신 데이터를 불러올 수 없습니다. 다시 시도해 주세요.",
                )
            })
        });
        if let Some(problem) = problem {
            let input = input.clone();
            let color = self.theme().destructive;
            let notice = dialog_picture(move || {
                row()
                    .min_h(px(48.))
                    .py(px(6.))
                    .pl(px(S4))
                    .pr(px(S2))
                    .rounded(px(R3))
                    .bg(c.muted)
                    .ty(QUIET)
                    .child(
                        row()
                            .items_start()
                            .flex_1()
                            .text_color(color)
                            .child(icon(icons::CIRCLE_ALERT, 16., color.to_rgb()))
                            .child(div().flex_1().words("problem", problem)),
                    )
            })
            .id("link-error")
            .role(Role::Alert)
            .when(error.is_some(), |d| {
                d.child(
                    Button::new("retry-search")
                        .theme(self.theme())
                        .size(small_size(w))
                        .variant(ButtonVariant::Outline)
                        .label(self.tr("Try again", "다시 시도"))
                        .on_click(
                            cx.listener(move |a, _, _, cx| a.search_issues(&input, true, cx)),
                        ),
                )
            });
            body = body.child(notice);
        }
        let status = if loading {
            Some(self.tr("Loading issues…", "이슈를 불러오고 있어요…"))
        } else if found.is_empty() && problem.is_none() {
            Some(self.tr("No issues found.", "찾은 이슈가 없어요."))
        } else if partial {
            Some(self.tr(
                "Type to find more issues.",
                "이슈가 더 있어요. 검색해서 찾아 주세요.",
            ))
        } else {
            None
        };
        let disabled = edits.saving.contains_key("link")
            || matches!(detail.issue.status.as_str(), "done" | "canceled");
        let mut picks = col()
            .flex_none()
            .mx(px(-S2))
            .h((w.viewport_size().height * 0.4).min(px(312.)))
            .id("related-picks")
            .overflow_y_scroll();
        for item in found {
            let Ok(other) = Uuid::parse_str(&item.id) else {
                continue;
            };
            let name = format!("#{} {} {}", item.number, item.title, item.state);
            let choice =
                charlotte_gpui::dialog_preview(issue_lines(&item, c).w_full(), move || {
                    issue_lines_with_motion(&item, c, false).w_full()
                })
                .id(SharedString::from(other.to_string()))
                .role(Role::Button)
                .aria_label(name)
                .when(!disabled, |d| {
                    d.focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .hover(move |s| s.bg(c.muted))
                        .focus_visible(move |s| s.bg(c.press))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            a.save_edit(IssueEdit::AddRelation(other), cx)
                        }))
                })
                .probe("v-issue");
            picks = picks.child(choice);
        }
        body.child(
            picks
                .when_some(status, |d, text| {
                    d.child(
                        dialog_picture(move || {
                            div()
                                .ty(QUIET)
                                .text_color(c.sub)
                                .py(px(S2))
                                .px(px(S3))
                                .child(text)
                        })
                        .id("picker-status")
                        .role(Role::Status),
                    )
                })
                .probe("v-picks"),
        )
    }
}
