//! New issue fields and validation from product/lists-create.tsx.
use super::*;
use akaito_desktop::tokens::STRONG;
use charlotte_gpui::Dialog;

fn invalid_field(title: &str, body: &str) -> Option<&'static str> {
    let name = title.trim();
    if name.is_empty()
        || name.chars().count() > 240
        || title
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        Some("title")
    } else if body.chars().count() > 16_384
        || body
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
    {
        Some("body")
    } else {
        None
    }
}

impl Desktop {
    fn issue_choices(&self) -> impl Iterator<Item = &Department> {
        let departments = &self.view.data.index.departments;
        let origin = self
            .view
            .route
            .department
            .and_then(|id| self.view.data.homes.get(&id))
            .map(|h| &h.department)
            .filter(|d| !departments.iter().any(|indexed| indexed.id == d.id));
        origin.into_iter().chain(departments)
    }
    fn changed_issue(&mut self, cx: &mut Cx) {
        self.view.issue_invalid = None;
        self.error = None;
        cx.notify();
    }
    fn create_issue(&mut self, handle: &DialogHandle, w: &mut Window, cx: &mut Cx) {
        if self.busy {
            return;
        }
        let Some(id) = self.view.issue_department else {
            return;
        };
        if !self.issue_choices().any(|d| d.id == id) {
            return;
        }
        let Some(description) = &self.description else {
            return;
        };
        let title = self.value("title", cx);
        let body = description.read(cx).value(cx);
        self.view.issue_invalid = invalid_field(&title, &body);
        match self.view.issue_invalid {
            Some("title") => self.fields["title"].read(cx).focus_handle(cx).focus(w, cx),
            Some(_) => description.read(cx).focus_handle(cx).focus(w, cx),
            None => {
                self.submit(
                    json!({
                        "action": "create_issue",
                        "department_id": id,
                        "title": title.trim(),
                        "body": body.as_ref(),
                    }),
                    cx,
                );
                self.track_dialog(handle, w, cx);
            }
        }
        cx.notify();
    }
    pub(super) fn open_issue_dialog(&mut self, w: &mut Window, cx: &mut Cx) {
        let route = self.view.route;
        let generation = self.auth.generation;
        self.view.issue_department = route
            .department
            .or_else(|| self.issue_choices().next().map(|d| d.id));
        self.view.issue_invalid = None;
        self.error = None;
        let restore = w.focused(cx).unwrap_or_else(|| self.focus.clone());
        let handle = DialogHandle::default();
        let action = handle.clone();
        let input = cx.new(|cx| InputState::builder().build(w, cx));
        cx.subscribe_in(
            &input,
            w,
            move |a, _, event: &TextEvent, w, cx| match event {
                TextEvent::Change(_) => {
                    action.set_error(None, w);
                    a.changed_issue(cx);
                }
                TextEvent::Submit(_) => a.create_issue(&action, w, cx),
                _ => {}
            },
        )
        .detach();
        let title = input.read(cx).focus_handle(cx);
        self.fields.insert("title", input);
        let description = cx.new(|cx| TextareaState::builder().build(w, cx));
        let action = handle.clone();
        cx.subscribe_in(&description, w, move |a, _, event: &TextEvent, w, cx| {
            if matches!(event, TextEvent::Change(_)) {
                action.set_error(None, w);
                a.changed_issue(cx);
            }
        })
        .detach();
        self.description = Some(description);
        let view = cx.weak_entity();
        let footer = view.clone();
        let action = handle.clone();
        let body = handle.clone();
        Dialog::new(self.tr("New issue", "새 이슈"))
            .theme(self.theme())
            .controlled(&handle)
            .show_close_button(false)
            .initial_focus(&title)
            .body(move |w, cx| {
                view.update(cx, |a, cx| {
                    if a.auth.generation != generation || a.view.route != route {
                        return col();
                    }
                    a.issue_fields(&body, w, cx)
                })
                .unwrap_or_else(|_| col())
            })
            .footer(move |w, cx| {
                footer
                    .update(cx, |a, cx| {
                        if a.auth.generation != generation || a.view.route != route {
                            return row();
                        }
                        a.issue_footer(&action, w, cx)
                    })
                    .unwrap_or_else(|_| row())
            })
            .open(&self.stack, restore, w, cx);
    }
    fn issue_fields(&mut self, handle: &DialogHandle, w: &Window, cx: &Cx) -> Div {
        let input = self.fields["title"].clone();
        let description = self.description.as_ref().unwrap().clone();
        let theme = self.theme();
        let mut picker = Select::new("issue-department", self.stack.clone())
            .theme(theme)
            .aria_label(self.tr("Department", "부서"))
            .placeholder(self.tr("Choose a department", "부서 선택"))
            .disabled(self.busy);
        let mut selected = false;
        for d in self.issue_choices() {
            picker = picker.option(d.id.to_string(), d.name.clone());
            if Some(d.id) == self.view.issue_department {
                selected = true;
                picker = picker.value(d.id.to_string());
            }
        }
        let action = handle.clone();
        let picker = picker.on_change(cx.processor(move |a, value: SharedString, w, cx| {
            if !a.busy
                && let Ok(id) = Uuid::parse_str(&value)
            {
                a.view.issue_department = Some(id);
                action.set_error(None, w);
                a.changed_issue(cx);
            }
        }));
        let problem = |text: &'static str| {
            row().items_start().id(text).role(Role::Alert).text_color(theme.destructive)
            .child(svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round"><circle cx="12" cy="12" r="10"/><path d="M12 8v4m0 4h.01"/></svg>"#.as_slice())
                .size(px(16.)).flex_none().text_color(theme.destructive)).child(div().min_w_0().child(text))
        };
        let invalid = self.view.issue_invalid;
        let label = self.tr("Department", "부서");
        let department = col()
            .gap_2()
            .id("issue-department-field")
            .role(Role::Group)
            .aria_label(label)
            .child(div().ty(STRONG).child(label))
            .child(picker)
            .when(!selected, |d| {
                d.child(problem(self.tr(
                    "Choose an available department.",
                    "사용 가능한 부서를 선택하세요.",
                )))
            });
        let title = col()
            .gap_2()
            .child(
                Input::new("issue-title", &input)
                    .show_check(false)
                    .min_height(px(if w.viewport_size().width <= px(820.) {
                        44.
                    } else {
                        36.
                    }))
                    .theme(theme)
                    .label(self.tr("Title", "제목"))
                    .disabled(self.busy),
            )
            .when(invalid == Some("title"), |d| {
                d.child(problem(self.tr(
                    "Enter a title of 1–240 characters on one line without control characters.",
                    "제어 문자 없이 제목을 한 줄로 1~240자까지 입력하세요.",
                )))
            });
        let body=col().gap_2().child(charlotte_gpui::Textarea::new("issue-body",&description).min_height(px(108.))
            .theme(theme).label(self.tr("Description (optional)","설명 (선택 사항)"))
            .disabled(self.busy).invalid(invalid==Some("body")))
            .when(invalid==Some("body"), |d|d.child(problem(self.tr(
                "Use at most 16,384 characters. Only tabs and line breaks are allowed as control characters.",
                "설명은 16,384자까지 입력하세요. 제어 문자는 탭과 줄바꿈만 사용할 수 있습니다."))));
        col().flex_none().child(
            col()
                .id("new-issue-form")
                .role(Role::Form)
                .ty(TEXT)
                .flex_none()
                .gap(px(16.))
                .aria_description(self.tr(
                    "Create an open issue without starting work.",
                    "작업을 시작하지 않고 이슈를 만듭니다.",
                ))
                .child(department)
                .child(handle.reveal_on_focus(&input.read(cx).focus_handle(cx), title))
                .child(handle.reveal_on_focus(&description.read(cx).focus_handle(cx), body)),
        )
    }
    fn issue_footer(&self, handle: &DialogHandle, w: &Window, cx: &Cx) -> Div {
        let selected = self
            .issue_choices()
            .any(|d| Some(d.id) == self.view.issue_department);
        let sheet = w.viewport_size().width < px(640.);
        let theme = self.theme();
        let cancel_dialog = handle.clone();
        let action = handle.clone();
        let cancel = Button::new("issue-cancel")
            .theme(theme)
            .variant(ButtonVariant::Outline)
            .label(self.tr("Cancel", "취소"))
            .full_width(sheet)
            .disabled(self.busy)
            .on_click(move |_, w, cx| cancel_dialog.close(w, cx));
        let create = Button::new("issue-create")
            .theme(theme)
            .label(if self.busy {
                self.tr("Creating…", "만드는 중…")
            } else {
                self.tr("Create issue", "이슈 만들기")
            })
            .full_width(sheet)
            .disabled(self.busy || !selected)
            .on_click(cx.listener(move |a, _, w, cx| a.create_issue(&action, w, cx)));
        row()
            .flex_none()
            .justify_end()
            .when(sheet, |footer| footer.flex_col_reverse())
            .child(cancel)
            .child(create)
    }
}

#[cfg(test)]
mod tests {
    use super::invalid_field;
    #[test]
    fn issue_form_checks_scalar_lengths_and_control_characters() {
        assert_eq!(invalid_field("　 ", ""), Some("title"));
        assert_eq!(invalid_field("title\t", ""), Some("title"));
        assert_eq!(invalid_field("a\u{2028}b", ""), Some("title"));
        assert_eq!(invalid_field(&"🐛".repeat(241), ""), Some("title"));
        assert_eq!(invalid_field(&"🐛".repeat(240), &"🐛".repeat(16384)), None);
        assert_eq!(invalid_field("제목", "\t\n\r"), None);
        assert_eq!(invalid_field("제목", "\0"), Some("body"));
        assert_eq!(invalid_field("제목", &"가".repeat(16385)), Some("body"));
    }
}
