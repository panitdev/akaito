use super::*;
use std::{cell::Cell, collections::HashSet, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct IssueUi {
    pub open: bool,
    fold_height: Rc<Cell<Pixels>>,
    pub(super) first: Option<HashSet<String>>,
    pub(super) followed: Option<String>,
    pub(super) scroll: ScrollHandle,
    pub(super) edits: fields::Edits,
}

impl State {
    pub(crate) fn reset_issue(
        &mut self,
        old: Option<uuid::Uuid>,
        next: Option<uuid::Uuid>,
        keep_edits: bool,
    ) {
        let previous = std::mem::take(&mut self.issue);
        if keep_edits {
            self.issue.edits = previous.edits;
        } else {
            if let Some(id) = old {
                self.drafts.store(id, previous.edits);
            }
            if let Some(id) = next {
                self.issue.edits = self.drafts.take(id);
            }
        }
        self.travel.remove("properties");
    }
}

pub(super) fn phone(w: &Window) -> bool {
    w.viewport_size().width <= px(820.)
}

pub(super) fn icon_size(w: &Window) -> ButtonSize {
    if phone(w) {
        ButtonSize::IconLg
    } else {
        ButtonSize::IconSm
    }
}
pub(super) fn small_size(w: &Window) -> ButtonSize {
    if phone(w) {
        ButtonSize::Lg
    } else {
        ButtonSize::Sm
    }
}

pub(super) fn issue_scroll(phone: bool) -> Div {
    grow()
        .px(px(if phone { S4 } else { S5 }))
        .pt(px(S3))
        .pb(px(S5))
}

impl Desktop {
    fn issue_button_link(
        &self,
        id: &'static str,
        label: &'static str,
        path: &str,
        href: &str,
        w: &Window,
        cx: &Cx,
    ) -> AnyElement {
        let href = href.to_owned();
        let button = Button::new(id)
            .theme(self.theme())
            .variant(ButtonVariant::Ghost)
            .size(icon_size(w))
            .aria_label(label)
            .icon(icon(path, 16., self.palette().sub))
            .on_click(cx.listener(move |a, _, _, cx| a.follow(&href, cx)));
        div()
            .flex_none()
            .rounded_full()
            .child(button)
            .probe("button")
    }

    pub(super) fn quick_view(
        &mut self,
        loaded: Option<&QuickIssueProps>,
        close_href: &str,
        load: &Load,
        now: i64,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let c = self.palette();
        let id = loaded.map_or("loading", |p| p.issue.id.as_str());
        let title = loaded.map_or_else(|| self.tr("Issue", "이슈"), |p| p.issue.title.as_str());
        let heading = w.use_keyed_state(
            SharedString::from(format!("quick-title-{id}")),
            cx,
            |w, cx| {
                let focus = cx.focus_handle();
                if loaded.is_some() {
                    focus.focus(w, cx);
                }
                (focus, (!cx.reduce_motion()).then(std::time::Instant::now))
            },
        );
        let (focus, alpha) = heading.update(cx, |(focus, started), cx| {
            let alpha = if cx.reduce_motion() {
                1.
            } else {
                started.map_or(1., |start| {
                    motion::ease_out(start.elapsed().as_secs_f32() / 0.2)
                })
            };
            if alpha < 1. {
                w.request_animation_frame();
            } else {
                *started = None;
            }
            (focus.clone(), alpha)
        });
        let arrive = |d: Div| d.relative().top(px(6. * (1. - alpha))).opacity(alpha);
        let head = arrive(div())
            .id("quick-title")
            .role(Role::Heading)
            .aria_label(title.to_owned())
            .track_focus(&focus)
            .tab_stop(false)
            .ty(HEADING)
            .pr(px(S3))
            .child(title.to_owned())
            .probe("h2");
        let context = div().flex_1().ty(QUIET).text_color(c.sub);
        let mut line = row().child(if let Some(p) = loaded {
            context.words(
                "v-quiet",
                format!("#{} · {}", p.issue.number, p.issue.department_name),
            )
        } else {
            context.probe("v-quiet")
        });
        if let Some(p) = loaded {
            line = line.child(self.issue_button_link(
                "issue-full",
                self.tr("Open the full issue", "이슈 전체 보기"),
                icons::MAXIMIZE_2,
                &p.detail_href,
                w,
                cx,
            ));
        }
        line = line.child(self.issue_button_link(
            "issue-close",
            self.tr("Close issue", "이슈 닫기"),
            icons::X,
            close_href,
            w,
            cx,
        ));
        let mut panel = col()
            .flex_none()
            .gap(px(S2))
            .p(px(S3))
            .pl(px(S5))
            .border_b_1()
            .border_color(c.border)
            .child(line.probe("v-line"))
            .child(head);
        if let Some(p) = loaded {
            panel = panel
                .child(
                    arrive(row())
                        .child(faces(&p.people, 26., c))
                        .child(status(&p.issue.status, c, false))
                        .child(
                            div()
                                .ty(QUIET)
                                .text_color(c.sub)
                                .words("v-quiet", p.issue.state.clone()),
                        )
                        .probe("v-state"),
                )
                .when(!p.actions.is_empty(), |d| {
                    d.child(self.replies(id, &p.actions, w, cx))
                });
        }
        // Swap only the log. Notices and the active editor always belong
        // to the incoming issue, including its blocked loading state.
        let state = w.use_keyed_state("log-swap", cx, |_, _| {
            (
                String::new(),
                motion::Swap::<(String, Vec<TimelineItem>)>::default(),
            )
        });
        let (mut last, mut swap) = state.update(cx, |s, _| std::mem::take(s));
        let changed = last != id;
        last.clear();
        last.push_str(id);
        let ((scope, items), phase) = swap.present(
            (
                id.to_owned(),
                loaded.map(|p| p.items.clone()).unwrap_or_default(),
            ),
            changed,
            w,
            cx,
        );
        let pane = Pane {
            load: load.clone(),
            items: items.clone(),
            live: loaded.and_then(|p| p.live.clone()),
            composer: loaded.map_or_else(
                || ComposerProps {
                    state: "blocked".into(),
                    ..Default::default()
                },
                |p| p.composer.clone(),
            ),
            on_run_details: false,
        };
        let chat = &mut self.view.product.chat;
        let edge = chat.footer.clone();
        chat.rise = phase.rise;
        chat.editor_key = Some(format!("log:{id}"));
        let log = self.conversation(scope, &pane, now, w, cx);
        state.update(cx, |s, _| *s = (last, swap));
        let chat = &mut self.view.product.chat;
        chat.editor_key = None;
        chat.rise = 0.;
        let body = grow()
            .relative()
            .overflow_hidden()
            .pt(px(phase.rise))
            .child(log)
            .when(phase.opacity < 1., |d| {
                d.child(
                    canvas(
                        |_, _, _| {},
                        move |mut b, _, w, _| {
                            b.size.height = (edge.get() - b.top()).clamp(px(0.), b.size.height);
                            w.paint_quad(fill(b, c.bg.opacity(1. - phase.opacity)));
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
            });
        grow().child(panel.probe("v-quick-head")).child(body)
    }

    pub(super) fn segments(
        &self,
        page: Option<&IssuePageProps>,
        second: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let c = self.palette();
        let stretch = phone(w) && page.is_some();
        let label = if page.is_some() {
            self.tr("Issue views", "이슈 보기")
        } else {
            self.tr("Group by", "묶어 보기")
        };
        let labels = if page.is_some() {
            [
                self.tr("Comments", "댓글"),
                self.tr("Work log", "작업 로그"),
            ]
        } else {
            [self.tr("State", "상태"), self.tr("Room", "대화방")]
        };
        let (background, mut marker) = selection(
            if page.is_some() {
                "issue-tabs"
            } else {
                "issue-group"
            },
            PILL,
            c.bg,
            w,
            cx,
        );
        let mut group = row()
            .relative()
            .child(background)
            .flex_none()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(PILL))
            .bg(c.muted)
            .when(stretch, |d| d.w_full())
            .id("issue-segments")
            .role(Role::Group)
            .aria_label(label);
        for (idx, name) in labels.into_iter().enumerate() {
            let right = idx == 1;
            let on = second == right;
            let mut d = row()
                .relative()
                .justify_center()
                .gap(px(6.))
                .h(px(if phone(w) { 44. } else { 32. }))
                .px(px(14.))
                .rounded(px(PILL))
                .ty((13., 20., 500.))
                .text_color(if on { c.ink } else { c.sub })
                .when(stretch, |d| d.flex_1())
                .when(on, |d| d.children(marker.take()));
            let text = StyledText::new(name);
            let layout = text.layout().clone();
            d = d.child(
                div()
                    .whitespace_nowrap()
                    .w(inline_width(name, (13., 20., 500.), w))
                    .child(text),
            );
            let id = if right {
                "segment-second"
            } else {
                "segment-first"
            };
            let item = if let Some(p) = page {
                let mut caption = name.to_owned();
                if !right && p.comments > 0 {
                    caption.push_str(&p.comments.to_string());
                    d = d.child(
                        div()
                            .ty(QUIET)
                            .w(inline_width(&p.comments.to_string(), QUIET, w))
                            .text_color(c.sub)
                            .words("v-quiet", p.comments.to_string()),
                    );
                }
                if right && let Some(live) = &p.log.live {
                    d = d.child(
                        div()
                            .id("live-dot")
                            .role(Role::Image)
                            .aria_label(live.clone())
                            .size(px(7.))
                            .rounded_full()
                            .bg(c.thread)
                            .probe("v-live-dot"),
                    );
                }
                link(
                    d,
                    if right { &p.log_href } else { &p.activity_href },
                    id,
                    cx,
                )
                .aria_selected(on)
                .aria_label(caption.clone())
                .hover(move |s| s.text_color(c.ink))
                .measure("a", Some(caption.into()), Some(layout))
            } else {
                d.id(id)
                    .role(Role::Button)
                    .aria_selected(on)
                    .aria_label(name)
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .focus_visible(|s| s.border_2().border_color(c.ink))
                    .hover(move |s| s.text_color(c.ink))
                    .on_click(cx.listener(move |a, _, _, cx| {
                        a.view.product.by_room = Some(right);
                        cx.notify();
                    }))
                    .measure("button", Some(name.into()), Some(layout))
            };
            group = group.child(item);
        }
        group.probe("v-segments")
    }
    fn issue_header(&self, p: &IssuePageProps, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let c = self.palette();
        let narrow = phone(w);
        let log = p.tab == "log";
        let caption = col()
            .flex_1()
            .when(narrow, |d| d.min_h(px(44.)).justify_center())
            .when(log, |d| {
                d.child(
                    div()
                        .id("issue-log-title")
                        .role(Role::Heading)
                        .aria_label(p.issue.title.clone())
                        .ty(HEADING)
                        .truncate()
                        .child(p.issue.title.clone())
                        .probe("v-cut"),
                )
            })
            .child(div().ty(QUIET).text_color(c.sub).truncate().words(
                "v-quiet",
                format!("#{} · {}", p.issue.number, p.issue.department_name),
            ))
            .probe("v-two");
        let back = self.issue_button_link(
            "issue-back",
            self.tr("Back", "뒤로"),
            icons::CHEVRON_LEFT,
            &p.close_href,
            w,
            cx,
        );
        let mut top = row()
            .child(
                div()
                    .flex_none()
                    .when(narrow, |d| d.ml(px(-S3)))
                    .child(back),
            )
            .child(caption);
        if log && p.log.on_run_details {
            let id = p.issue.id.clone();
            let btn = Button::new("run-details")
                .theme(self.theme())
                .variant(ButtonVariant::Ghost)
                .size(small_size(w))
                .aria_label(self.tr("Run details", "실행 정보"))
                .child(
                    div()
                        .ty((13., 20., 500.))
                        .child(self.tr("Run details", "실행 정보")),
                )
                .on_click(cx.listener(move |a, _, _, cx| a.reply(&id, "run_details", cx)));
            top = top.child(control(btn, self.theme(), ButtonVariant::Ghost, "button"));
        }
        let segments = self.segments(Some(p), log, w, cx);
        if narrow {
            col()
                .gap(px(S2))
                .px(px(S4))
                .py(px(10.))
                .child(top)
                .child(segments)
        } else {
            top.h(px(64.)).px(px(S3)).child(segments)
        }
        .flex_none()
        .probe("v-bar")
    }

    fn folded(&mut self, p: &Properties, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let c = self.palette();
        let open = self.view.product.issue.open;
        let t = self.travel("properties", f32::from(open), w, cx);
        let title = self.tr("Properties", "속성");
        let state = status_label(self.ko, &p.status.value);
        let label = StyledText::new(state);
        let layout = label.layout().clone();
        let mut content = state.to_owned();
        let mut toggle = row()
            .w_full()
            .min_h(px(44.))
            .px(px(S3))
            .rounded(px(R1))
            .ty((13., 20., 500.))
            .child(status(&p.status.value, c, false))
            .child(label);
        if let Some(person) = &p.worker {
            content.push_str(person.name.graphemes(true).next().unwrap_or_default());
            content.push_str(&person.name);
            toggle = toggle.child(avatar(person, 22., c)).child(
                div()
                    .min_w_0()
                    .truncate()
                    .words("v-cut", person.name.clone()),
            );
        }
        content.push_str(title);
        let arrow = vector(icons::CHEVRON_DOWN, 24., 2., 16., c.ink)
            .with_transformation(Transformation::rotate(radians(t * std::f32::consts::PI)))
            .probe("icon");
        let more = row()
            .gap(px(2.))
            .flex_none()
            .ml_auto()
            .font_weight(FontWeight::SEMIBOLD)
            .child(title)
            .child(arrow)
            .measure("v-more", Some(title.into()), None);
        let button = toggle
            .child(more)
            .id("fold-properties")
            .role(Role::Button)
            .aria_label(title)
            .aria_expanded(open)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .focus_visible(|s| s.border_2().border_color(c.ink))
            .on_click(cx.listener(|app, _, _, cx| {
                let ui = &mut app.view.product.issue;
                ui.open = !ui.open;
                cx.notify();
            }))
            .measure("button", Some(content.into()), Some(layout));
        let mut folded = col()
            .p(px(S1))
            .border_1()
            .border_color(c.border)
            .rounded(px(R2))
            .child(button);
        if open || t > 0. {
            let height = self.view.product.issue.fold_height.clone();
            let body = col().flex_none().children(self.property_list(p, w, cx));
            let fold = col()
                .when(t < 1., |d| d.overflow_hidden())
                .px(px(S3))
                .opacity(t.clamp(0., 1.))
                .when(t < 1., |d| d.h(height.get() * t))
                .on_children_prepainted(move |bounds, _, _| {
                    if let Some(bounds) = bounds.first() {
                        height.set(bounds.size.height)
                    }
                })
                .child(body)
                .probe("v-fold");
            folded = folded.child(fold);
        }
        folded.probe("v-folded")
    }

    pub(super) fn issue_view(
        &mut self,
        p: &IssuePageProps,
        now: i64,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let c = self.palette();
        let wide = w.viewport_size().width > px(1180.);
        let narrow = phone(w);
        let mut main = grow()
            .id("issue-main")
            .role(Role::Region)
            .aria_label(p.issue.title.clone())
            .child(self.issue_header(p, w, cx));
        if p.tab == "log" {
            if !wide && !p.actions.is_empty() {
                main = main.child(
                    div()
                        .flex_none()
                        .pt(px(S1))
                        .pb(px(S3))
                        .px(px(if narrow { S4 } else { S5 }))
                        .child(self.replies(&p.issue.id, &p.actions, w, cx))
                        .probe("v-strip"),
                );
            }
            main = main.child(self.conversation(&p.issue.id, &p.log, now, w, cx));
        } else {
            let mut column = col()
                .flex_none()
                .w_full()
                .max_w(px(760.))
                .mx_auto()
                .gap(px(S4))
                .child(self.editable(&p.title, false, w, cx));
            if !wide {
                if !p.actions.is_empty() {
                    column = column.child(self.replies(&p.issue.id, &p.actions, w, cx));
                }
                column = column.child(self.folded(&p.properties, w, cx));
            }
            column = column
                .child(self.editable(&p.description, true, w, cx))
                .child(self.activity(&p.activity, now, w, cx));
            let scroll = issue_scroll(narrow)
                .id("issue-scroll")
                .overflow_y_scroll()
                .track_scroll(&self.view.product.issue.scroll)
                .child(column.probe("v-column"))
                .probe("v-scroll");
            main = main
                .child(scroll)
                .child(self.comment_foot(&p.issue.id, &p.activity, w, cx));
        }
        let mut page = div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(main.probe("v-main"));
        if wide {
            let side = col()
                .flex_none()
                .gap(px(S4))
                .w(px(320.))
                .pt(px(S4))
                .pr(px(S3))
                .pb(px(S5))
                .pl(px(S5))
                .border_l_1()
                .border_color(c.border)
                .id("issue-properties")
                .role(Role::Complementary)
                .aria_label(self.tr("Issue properties", "이슈 속성"))
                .overflow_y_scroll()
                .when(!p.actions.is_empty(), |d| {
                    d.child(self.replies(&p.issue.id, &p.actions, w, cx))
                })
                .children(self.property_list(&p.properties, w, cx))
                .probe("v-beside");
            page = page.child(side);
        }
        page.probe("v-page")
    }
}

impl Desktop {
    pub(super) fn unloaded_view(
        &mut self,
        p: &UnloadedIssueProps,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let title = self.tr("Issue", "이슈");
        let header = row()
            .flex_none()
            .h(px(64.))
            .px(px(S3))
            .when(phone(w), |d| d.pl(px(S4 - S3)).pr(px(S4)))
            .child(self.issue_button_link(
                "issue-back",
                self.tr("Back", "뒤로"),
                icons::CHEVRON_LEFT,
                &p.close_href,
                w,
                cx,
            ))
            .child(div().flex_1().ty(HEADING).words("h1", title));
        let content = col()
            .gap(px(S3))
            .py(px(S4))
            .px(px(S5))
            .when(p.load.loading && p.load.problem.is_none(), |d| {
                d.children(self.load_indicator(
                    "load-issue",
                    self.tr("Loading issue…", "이슈 불러오는 중…"),
                    w,
                    cx,
                ))
            })
            .children(self.conditions(&p.load, w, cx))
            .probe("v-unloaded");
        let main = grow().child(header.probe("v-bar")).child(content);
        grow().child(grow().child(main.probe("v-main")).probe("v-page"))
    }
}

impl Desktop {
    pub(super) fn load_indicator(
        &self,
        key: impl Into<SharedString>,
        message: &'static str,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Option<AnyElement> {
        use std::time::Duration;
        let key = key.into();
        // The keyed entity disappears with the loading state, so a completed request
        // never shows a stale indicator when another one starts.
        let visible = w.use_keyed_state((ElementId::from(key.clone()), "delayed"), cx, |_, cx| {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let _ = this.update(cx, |visible, cx| {
                    *visible = true;
                    cx.notify()
                });
            })
            .detach();
            false
        });
        if !*visible.read(cx) {
            return None;
        }
        let c = self.palette();
        let loader = vector(icons::LOADER_CIRCLE, 24., 2., 16., c.sub)
            .when(!cx.reduce_motion(), |s| {
                s.with_timed_transformation(TimedTransformation::rotation(
                    Duration::from_secs(1),
                    Transformation::default(),
                ))
            })
            .probe("icon");
        Some(
            row()
                .id(key)
                .role(Role::Status)
                .text_color(c.sub)
                .child(loader)
                .child(message)
                .into_any_element(),
        )
    }
    pub(super) fn issue_problem(&self, key: &'static str, problem: &str) -> AnyElement {
        let color = self.theme().destructive;
        row()
            .items_start()
            .id((ElementId::from(key), "problem"))
            .role(Role::Alert)
            .text_color(color)
            .child(icon(icons::CIRCLE_ALERT, 16., color.to_rgb()))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .whitespace_normal()
                    .words("problem", problem.to_owned()),
            )
            .into_any_element()
    }
}
