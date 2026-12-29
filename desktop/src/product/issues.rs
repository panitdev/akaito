use super::*;
use issue::{icon_size, issue_scroll, phone, small_size};

impl Desktop {
    fn issue_row(
        &self,
        i: &IssueItem,
        room: bool,
        narrow: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let c = self.palette();
        let quiet = || div().ty(QUIET).text_color(c.sub).min_w_0().truncate();
        let name = div().min_w_0().font_weight(FontWeight::SEMIBOLD).truncate();
        let hover = w.use_keyed_state(SharedString::from(format!("hover-{}", i.id)), cx, |_, _| {
            (false, 0f32, 0f32, std::time::Instant::now())
        });
        let tint = hover.update(cx, |(over, from, shown, start), cx| {
            let target = f32::from(*over || i.current);
            let t = if cx.reduce_motion() {
                1.
            } else {
                charlotte_gpui::motion::cubic_bezier(
                    start.elapsed().as_secs_f32() / 0.09,
                    [0.25, 0.1, 0.25, 1.],
                )
            };
            *shown = *from + (target - *from) * t;
            if t < 1. && *from != target {
                w.request_animation_frame();
            }
            *shown
        });
        let mut d = row()
            .gap(px(S3))
            .px(px(S3))
            .rounded(px(R2))
            .when(tint > 0., |d| d.bg(c.muted.opacity(tint)))
            .child(status(&i.status, c, false));
        if narrow {
            // [aria-hidden]:last-child wins over .v-avatar, keeping the worker
            // in grid column six. Columns three through five remain empty.
            d = d.min_h(px(60.)).py(px(S2)).child(
                col()
                    .flex_1()
                    .mr(px(26. + 3. * S3))
                    .child(name.words("v-name", i.title.clone()))
                    .child(quiet().words("v-quiet", i.state.clone())),
            );
        } else {
            d = d
                .min_h(px(46.))
                .child(
                    quiet()
                        .w(px(40.))
                        .flex_none()
                        .words("v-quiet", format!("#{}", i.number)),
                )
                .child(
                    name.flex_1()
                        .flex_grow(1.2)
                        .words("v-name", i.title.clone()),
                )
                .child(quiet().flex_1().words("v-quiet", i.state.clone()));
            let place = quiet().flex_none().w(px(110.));
            d = if room {
                d.child(place.child(i.department_name.clone()).probe("v-quiet"))
            } else {
                d.child(place)
            };
        }
        let worker = if let Some(person) = &i.worker {
            avatar(person, 26., c)
        } else {
            div()
                .w(px(if narrow { 0. } else { 26. }))
                .flex_none()
                .into_any_element()
        };
        let child = link(d.child(worker), &i.href, format!("all-issue-{}", i.id), cx)
            .aria_selected(i.current)
            .aria_label(format!("#{} {} {}", i.number, i.title, i.state))
            .on_hover(move |on, _, cx| {
                hover.update(cx, |(over, from, shown, start), cx| {
                    *over = *on;
                    *from = *shown;
                    *start = std::time::Instant::now();
                    cx.notify();
                });
            })
            .probe("v-row");
        motion::Position {
            key: format!("row-{}", i.id).into(),
            child,
        }
        .into_any_element()
    }

    fn ask(&self, item: &Waiting, now: i64, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let c = self.palette();
        let quiet = || div().ty(QUIET).text_color(c.sub).min_w_0().truncate();
        let mut head = row().w_full().gap(px(S3));
        let mut sender = row().ty(QUIET).text_color(c.sub).gap_0().overflow_hidden();
        if let Some(p) = &item.from {
            head = head.child(avatar(p, 40., c));
            sender = sender
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c.ink)
                        .child(p.name.clone()),
                )
                .child(" ");
        }
        let title = match &item.issue {
            Some(i) => format!("#{} {}", i.number, i.title),
            None => self.tr("Open the conversation", "대화 열기").into(),
        };
        let target = quiet().when(phone(w), |d| d.min_w(px(44.)).py(px(S3)).my(px(-S3)));
        let line = col()
            .flex_1()
            .h(px(2. * QUIET.1))
            .child(
                sender
                    .h(px(20.))
                    .child(time(self.ko, item.at, true, now, c))
                    .probe("v-quiet"),
            )
            .child(
                link(target, &item.href, format!("ask-{}", item.id), cx).words("v-quiet", title),
            );
        let mut card = col()
            .items_start()
            .gap(px(S3))
            .p(px(S4))
            .rounded(px(R3))
            .bg(c.muted)
            .id(SharedString::from(format!("request-{}", item.id)))
            .role(Role::Article)
            .when_some(item.from.as_ref(), |d, p| {
                d.aria_label(format!("{} {}", p.name, role(self.ko, p)))
            })
            .child(head.child(line.probe("v-two")).probe("v-line"));
        if item.loading {
            card = card.children(self.load_indicator(
                format!("load-request-{}", item.id),
                self.tr("Loading request…", "요청 불러오는 중…"),
                w,
                cx,
            ));
        } else if !item.says.is_empty() {
            card = card.child(div().flex_grow_1().max_w_full().child(says(&item.says, c)));
        }
        if let Some(code) = &item.code {
            let pre = div()
                .max_w_full()
                .py(px(10.))
                .px(px(S4))
                .border_1()
                .border_color(c.border)
                .rounded(px(R2))
                .bg(c.bg)
                .ty(TINY)
                .font_family(MONO)
                .whitespace_normal()
                .id("code")
                .focusable()
                .tab_stop(true)
                .child(conversation::selectable(code.clone().into()))
                .probe("v-code");
            card = card.child(pre);
        }
        if let Some(problem) = &item.problem {
            card = card.child(self.issue_problem("request", problem));
        }
        if item.on_retry {
            let id = item.id.clone();
            let retry = Button::new("retry")
                .size(small_size(w))
                .aria_label(self.tr("Retry", "다시 시도"))
                .child(
                    div()
                        .ty((13., 20., 500.))
                        .child(self.tr("Retry", "다시 시도")),
                )
                .on_click(cx.listener(move |a, _, _, cx| a.reply(&id, "retry", cx)));
            card = card.child(control(
                retry,
                self.theme().customize(|t| t.card = t.background),
                ButtonVariant::Outline,
                "button",
            ));
        }
        card = card.children(self.answer(
            &item.id,
            &item.replies,
            item.feedback.as_deref(),
            true,
            w,
            cx,
        ));
        card.probe("v-ask")
    }

    fn pages(&self, p: &WaitingPage, w: &Window, cx: &Cx) -> AnyElement {
        let c = self.palette();
        let button = |prev: bool| {
            let (id, icon_path, label, disabled, page) = if prev {
                (
                    "waiting-prev",
                    icons::CHEVRON_LEFT,
                    self.tr("Previous page", "이전 페이지"),
                    p.current <= 1,
                    p.current.saturating_sub(1),
                )
            } else {
                (
                    "waiting-next",
                    icons::CHEVRON_RIGHT,
                    self.tr("Next page", "다음 페이지"),
                    p.current >= p.total,
                    p.current + 1,
                )
            };
            let btn = Button::new(id)
                .theme(self.theme())
                .variant(ButtonVariant::Ghost)
                .size(icon_size(w))
                .icon(icon(icon_path, 16., c.sub))
                .aria_label(label)
                .disabled(disabled)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.view.product.waiting_page = page;
                    app.refresh(cx);
                    cx.notify();
                }));
            div().flex_none().rounded_full().child(btn).probe("button")
        };
        let counter = format!("{} / {}", p.current, p.total);
        let text = StyledText::new(counter.clone());
        let layout = text.layout().clone();
        row()
            .gap_0()
            .ty(QUIET)
            .text_color(c.sub)
            .child(button(true))
            .child(text)
            .child(button(false))
            .measure("v-pages", Some(counter.into()), Some(layout))
    }

    pub(super) fn issues_view(
        &mut self,
        p: &IssuesPageProps,
        now: i64,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let c = self.palette();
        let narrow = phone(w);
        let group_by_room = self.view.product.by_room.unwrap_or(p.group_by == "room");
        let idle = !p.load.loading && p.load.problem.is_none();
        let has_groups = p.groups.iter().any(|g| !g.items.is_empty());
        let add = Button::new("open-issue")
            .size(small_size(w))
            .icon(icon(icons::PLUS, 16., c.ink))
            .aria_label(self.tr("New issue", "새 이슈"))
            .child(
                div()
                    .ty((13., 20., 500.))
                    .child(self.tr("New issue", "새 이슈")),
            )
            .on_click(cx.listener(|a, _, _, cx| a.reply("", "new_issue", cx)));
        let bar = row()
            .flex_none()
            .h(px(64.))
            .pl(px(if narrow { S4 } else { S5 }))
            .pr(px(if narrow { S4 } else { S3 }))
            .child(
                div()
                    .flex_1()
                    .id("issues-title")
                    .role(Role::Heading)
                    .ty(if narrow { (26., 28., 600.) } else { HEADING })
                    .words("h1", self.tr("Issues", "이슈")),
            )
            .child(control(
                add,
                self.theme().customize(|t| t.card = t.muted),
                ButtonVariant::Outline,
                "button",
            ))
            .probe("v-bar");
        let mut column = col()
            .flex_none()
            .w_full()
            .max_w(px(1080.))
            .mx_auto()
            .gap(px(S6))
            .children(self.conditions(&p.load, w, cx));
        let quiet = |msg: &'static str| div().ty(QUIET).text_color(c.sub).words("v-quiet", msg);
        if p.load.loading && p.waiting.is_empty() && !has_groups {
            column = column.children(self.load_indicator(
                "load-issues",
                self.tr("Loading issues…", "이슈 불러오는 중…"),
                w,
                cx,
            ));
        }
        let title = |s: &'static str| div().flex_1().ty((17., 44., 600.)).words("h2", s);
        if idle || !p.waiting.is_empty() {
            let mut head = row().child(title(self.tr("Needs you", "확인 필요")));
            if let Some(page) = &p.waiting_page
                && page.total > 1
            {
                head = head.child(self.pages(page, w, cx));
            }
            let mut waiting = col().child(head.probe("v-line"));
            if !p.waiting.is_empty() {
                let inner = f32::from(w.viewport_size().width)
                    - if narrow { 2. * S4 } else { 76. + 2. * S5 };
                let count = ((inner.min(1080.) + S3) / (300. + S3)).floor().max(1.) as u16;
                let cards = div()
                    .grid()
                    .grid_cols(count)
                    .gap(px(S3))
                    .children(p.waiting.iter().map(|item| self.ask(item, now, w, cx)))
                    .probe("v-asks");
                waiting = waiting.child(cards);
            } else if !p.waiting_partial {
                waiting = waiting.child(quiet(
                    self.tr("Nothing needs you now.", "지금 확인할 일이 없습니다."),
                ));
            }
            if p.waiting_partial {
                waiting = waiting.child(quiet(self.tr(
                    "There may be more. Some requests did not load.",
                    "일부 요청을 불러오지 못해 더 있을 수 있습니다.",
                )));
            }
            column = column.child(waiting);
        }
        if idle || has_groups {
            let head = row()
                .child(title(self.tr("All issues", "모든 이슈")))
                .child(self.segments(None, group_by_room, w, cx))
                .probe("v-line");
            let mut all = col().child(head);
            let mut groups = col();
            for (i, g) in p.groups.iter().filter(|g| !g.items.is_empty()).enumerate() {
                let header = div()
                    .ty(TINY)
                    .text_color(c.sub)
                    .px(px(S3))
                    .pb(px(S1))
                    .words("h3", format!("{} {}", g.label, g.items.len()));
                groups = groups
                    .when(i > 0, |d| d.child(div().flex_none().h(px(S4))))
                    .child(motion::Position {
                        key: format!("group-{}", g.id).into(),
                        child: header,
                    })
                    .children(
                        g.items
                            .iter()
                            .map(|issue| self.issue_row(issue, !group_by_room, narrow, w, cx)),
                    );
            }
            if has_groups {
                all = all.child(groups.probe("v-groups"));
            }
            if !has_groups {
                all = all.child(quiet(self.tr("No issues yet.", "아직 이슈가 없습니다.")));
            }
            if p.issues_partial {
                all = all.child(quiet(
                    self.tr("Only recent issues are listed.", "최근 이슈만 표시합니다."),
                ));
            }
            column = column.child(all.children(self.earlier_for(&p.load, "issues", w, cx)));
        }
        let scroll = issue_scroll(narrow)
            .id("issues-scroll")
            .overflow_y_scroll()
            .child(column.probe("v-column"))
            .probe("v-scroll");
        grow()
            .overflow_hidden()
            .child(bar)
            .child(scroll)
            .probe("v-issues")
    }
}
