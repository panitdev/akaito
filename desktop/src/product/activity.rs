use super::*;

fn event_icon(e: &Event, c: Palette) -> AnyElement {
    if let Some(state) = &e.status {
        return status(state, Palette { ink: c.sub, ..c }, false);
    }
    let path = match e.kind.as_str() {
        "created" => icons::CIRCLE_PLUS,
        "started" => icons::PLAY,
        "stopped" => icons::SQUARE,
        "worker" => icons::USER_ROUND,
        "edited" => icons::PENCIL,
        "priority" => icons::SIGNAL_HIGH,
        "label" => icons::TAG,
        "relation" => icons::LINK_2,
        _ => icons::WAYPOINTS,
    };
    icon(path, 16., c.sub)
}

fn when(ko: bool, at: i64, now: i64, c: Palette) -> AnyElement {
    let mut label = clock(ko, at);
    let day = day_label(ko, at, now);
    if day != day_label(ko, now, now) {
        label = format!("{day} {label}");
    }
    div()
        .ty(QUIET)
        .text_color(c.sub)
        .h(px(15.))
        .flex()
        .items_center()
        .flex_none()
        .words("time", label)
}

impl Desktop {
    pub(super) fn activity(
        &mut self,
        p: &Pane,
        now: i64,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AnyElement {
        let c = self.palette();
        let font_id = cx.text_system().resolve_font(&font(SANS));
        let space = cx
            .text_system()
            .advance(font_id, px(QUIET.0), ' ')
            .map(|size| size.width)
            .unwrap_or(px(QUIET.0 / 4.));
        let ui = &mut self.view.product.issue;
        let first = ui.first.get_or_insert_with(|| {
            p.items
                .iter()
                .map(|i| match i {
                    TimelineItem::Event(e) => e.id.clone(),
                    TimelineItem::Message(m) => m.id.clone(),
                    TimelineItem::Exchange(x) => x.id.clone(),
                })
                .collect()
        });
        if let Some(TimelineItem::Message(m)) = p.items.last()
            && m.from.kind == "human"
            && !first.is_empty()
            && !first.contains(&m.id)
            && ui.followed.as_ref() != Some(&m.id)
        {
            ui.followed = Some(m.id.clone());
            ui.scroll.scroll_to_bottom();
        }
        let mut body = col()
            .flex_none()
            .pt(px(S5))
            .border_t_1()
            .border_color(c.border)
            .child(
                div()
                    .ty(HEADING)
                    .pb(px(S4))
                    .words("h2", self.tr("Activity", "활동")),
            )
            .children(self.earlier(&p.load, w, cx));
        if p.load.loading && p.items.is_empty() {
            body = body.children(self.load_indicator(
                "load-activity",
                self.tr("Loading activity…", "활동 불러오는 중…"),
                w,
                cx,
            ));
        }
        let mut rows = p
            .items
            .iter()
            .filter(|item| !matches!(item, TimelineItem::Exchange(_)))
            .peekable();
        while let Some(item) = rows.next() {
            let entry = div()
                .flex()
                .relative()
                .min_w_0()
                .gap(px(S3))
                .pb(px(S4))
                .when(rows.peek().is_some(), |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(if matches!(item, TimelineItem::Message(_)) {
                                40.
                            } else {
                                24.
                            }))
                            .bottom(px(S1))
                            .left(px(15.))
                            .border_l_2()
                            .border_color(c.line),
                    )
                });
            let line = match item {
                TimelineItem::Event(e) => entry
                    .id(SharedString::from(format!("change-{}", e.id)))
                    .ty(QUIET)
                    .text_color(c.sub)
                    .child(
                        row()
                            .flex_none()
                            .w(px(32.))
                            .h(px(20.))
                            .justify_center()
                            .child(event_icon(e, c))
                            .probe("v-knot"),
                    )
                    .child(
                        row()
                            .gap(space)
                            .flex_wrap()
                            .child(event_text(e, c, cx))
                            .child(div().w(inline_width("·", QUIET, w)).child("·"))
                            .child(when(self.ko, e.at, now, c)),
                    )
                    .probe("v-change"),
                TimelineItem::Message(m) => {
                    let by = row()
                        .gap_0()
                        .ty(QUIET)
                        .text_color(c.sub)
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c.ink)
                                .child(format!("{} ", m.from.name)),
                        )
                        .child(when(self.ko, m.at, now, c))
                        .probe("v-quiet");
                    let article = col()
                        .flex_1()
                        .items_start()
                        .gap(px(6.))
                        .pt(px(10.))
                        .px(px(S4))
                        .pb(px(S3))
                        .rounded(px(R2))
                        .border_1()
                        .border_color(c.border)
                        .id(SharedString::from(format!("comment-{}", m.id)))
                        .role(Role::Article)
                        .aria_label(format!("{} {}", m.from.name, role(self.ko, &m.from)))
                        .child(by)
                        .child(says(&m.body, c))
                        .children(self.details(m, w, cx));
                    entry
                        .child(div().mt(px(S1)).flex_none().child(avatar(&m.from, 32., c)))
                        .child(article)
                        .probe("v-comment")
                }
                TimelineItem::Exchange(_) => continue,
            };
            body = body.child(line);
        }
        body.probe("v-activity")
    }
}
