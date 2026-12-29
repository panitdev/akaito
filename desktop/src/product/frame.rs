use super::*;
use std::{cell::Cell, rc::Rc};

#[derive(Default)]
pub(super) struct Navigation {
    page: Option<(Page, String)>,
    swap: motion::Swap<Screen>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl Screen {
    pub(super) fn room_id(&self) -> Option<&str> {
        self.frame
            .rooms
            .iter()
            .find(|r| r.current)
            .map(|r| r.id.as_str())
    }

    fn page_key(&self, route: Route) -> (Page, String) {
        if self.room.is_some() {
            (
                Page::Home,
                self.room_id()
                    .map(str::to_string)
                    .or_else(|| route.department.map(|id| id.to_string()))
                    .unwrap_or_default(),
            )
        } else if self.page.is_some() || self.unloaded.is_some() {
            (Page::Activity, String::new())
        } else if self.issues.is_some() {
            (Page::All, String::new())
        } else {
            (route.page, String::new())
        }
    }
}

impl Desktop {
    pub(crate) fn frame(&mut self, mut s: Screen, w: &mut Window, cx: &mut Cx) -> Div {
        let width = f32::from(w.viewport_size().width);
        let phone = width <= 820.;
        let f = &s.frame;
        let c = self.palette();
        let rooms = f.tab.as_deref() == Some("rooms");
        let in_room = rooms && f.rooms.iter().any(|r| r.current);
        let rail = !phone || (!in_room && s.page.is_none());
        let mut root = div()
            .flex()
            .size_full()
            .overflow_hidden()
            .ty(BODY)
            .text_color(c.ink)
            .when(phone, |d| d.flex_col_reverse());
        if rail {
            let radius = if phone { PILL } else { R2 };
            let (background, mut marker) = selection("rail-selection", radius, c.press, w, cx);
            let mut nav = div()
                .relative()
                .child(background)
                .flex()
                .items_center()
                .flex_none()
                .bg(c.side)
                .when(phone, |d| {
                    d.gap(px(S1))
                        .mx(px(S4))
                        .mt(px(S2))
                        .mb(px(S4))
                        .p(px(5.))
                        .border_1()
                        .border_color(c.border)
                        .rounded(px(PILL))
                })
                .when(!phone, |d| d.flex_col().gap(px(S2)).py(px(S3)).px(px(S2)));
            for (id, label, href, glyph) in [
                (
                    "rooms",
                    self.tr("Rooms", "대화"),
                    &f.rooms_href,
                    icons::MESSAGE_SQUARE,
                ),
                (
                    "issues",
                    self.tr("Issues", "이슈"),
                    &f.issues_href,
                    icons::LIST_TODO,
                ),
            ] {
                let on = f.tab.as_deref() == Some(id);
                let fg = if on { c.ink } else { c.sub };
                let mut tab = row()
                    .relative()
                    .justify_center()
                    .rounded(px(radius))
                    .text_color(fg)
                    .when(phone, |d| d.ty(STRONG).flex_1().h(px(48.)))
                    .when(!phone, |d| {
                        d.ty(TINY).flex_col().gap(px(2.)).w(px(60.)).h(px(56.))
                    })
                    .when(on, |d| d.children(marker.take()))
                    .child(icon(glyph, 22., fg))
                    .child(label);
                if id == "issues"
                    && let Some(badge) = count(f.needs_you, f.needs_you_partial, c)
                {
                    tab = if phone {
                        tab.child(badge)
                    } else {
                        tab.child(div().absolute().top(px(2.)).right(px(4.)).child(badge))
                    };
                }
                nav = nav.child(
                    link(tab, href, id, cx)
                        .aria_label(label)
                        .hover(move |d| d.text_color(c.ink))
                        .probe("a"),
                );
            }
            if !phone {
                nav = nav.child(
                    div()
                        .mt_auto()
                        .child(self.account_trigger(&f.account, cx))
                        .probe("v-wide"),
                );
            }
            root = root.child(nav.probe("v-rail"));
        }
        if rooms && (!phone || !in_room) {
            root = root.child(self.room_list(&s, width, w, cx));
        }
        if !phone || !rooms || in_room {
            let mut content = grow().bg(c.bg);
            if let Some(message) = &f.warning {
                content = content.child(
                    div()
                        .px(px(S5))
                        .py(px(S2))
                        .bg(c.attention_bg)
                        .ty(QUIET)
                        .words("v-warning", message.clone()),
                );
            }
            // The navigation remains live. Only the outgoing main content
            // is held, in its own measured box, until its text has left.
            let mut nav = std::mem::take(&mut self.view.product.navigation);
            let key = s.page_key(self.view.route);
            let changed = nav.page.as_ref() != Some(&key);
            nav.page = Some(key);
            if let Some(r) = &mut s.room {
                r.panel_open = self.view.product.panel.unwrap_or(r.panel_open);
            }
            let (shown, phase) = nav.swap.present(s, changed, w, cx);
            let bounds = nav.bounds.clone();
            let mut page = grow().relative().top(px(phase.rise)).opacity(phase.opacity);
            if let Some(room) = &shown.room {
                let previous = self.view.product.panel.replace(room.panel_open);
                page = page.child(self.room_view(shown, w, cx));
                self.view.product.panel = previous;
            } else if let Some(p) = &shown.page {
                page = page.child(self.issue_view(p, shown.now, w, cx));
            } else if let Some(p) = &shown.unloaded {
                page = page.child(self.unloaded_view(p, w, cx));
            } else if let Some(p) = &shown.issues {
                page = page.child(self.issues_view(p, shown.now, w, cx));
            } else if !phase.leaving && shown.frame.tab.is_none() {
                page = page.child(self.setup_view(w, cx));
            }
            let mut overlay = None;
            if phase.leaving {
                let b = bounds.get();
                if b.size.width > px(0.) {
                    page = page
                        .absolute()
                        .left(b.left())
                        .top(b.top())
                        .w(b.size.width)
                        .h(b.size.height);
                }
                page = page
                    .capture_key_down(|_, _, cx| cx.stop_propagation())
                    .child(div().absolute().inset_0().occlude());
                overlay = Some(page);
            } else {
                content = content.child(page.on_children_prepainted(move |children, _, _| {
                    if let Some(b) = children.first() {
                        bounds.set(*b);
                    }
                }));
            }
            self.view.product.navigation = nav;
            root = root.child(content.probe("v-content")).children(overlay);
        } else {
            self.view.product.navigation = Navigation::default();
        }
        div().size_full().bg(c.bg).child(root.probe("v-frame"))
    }
    fn account_trigger(&self, a: &Account, cx: &Cx) -> AnyElement {
        let c = self.palette();
        let me = Person {
            id: "me".into(),
            name: a.name.clone(),
            kind: "human".into(),
        };
        let label = format!("{}: {}", self.tr("Account", "계정"), a.name);
        let theme = self.theme();
        let heading = format!("{} · {}", a.name, a.workspace_name);
        let trigger = row()
            .justify_center()
            .size(px(44.))
            .rounded_full()
            .child(avatar(&me, 36., c))
            .probe("v-account");
        let mut menu = charlotte_gpui::DropdownMenu::new("account-menu", self.stack.clone())
            .theme(theme)
            .aria_label(label)
            .trigger(trigger)
            .group_label(heading.clone());
        let sign_out = self.tr("Sign out", "로그아웃");
        #[cfg(feature = "specimen")]
        {
            use charlotte_gpui::{BoundsObserver, Part};
            let labels: Vec<_> = std::iter::once(heading)
                .chain(a.links.iter().map(|l| l.label.clone()))
                .chain(std::iter::once(sign_out.into()))
                .collect();
            menu = menu.observe_bounds(&BoundsObserver::new(move |part, b| {
                let plain = StyleRefinement::default();
                let (name, style, text) = match part {
                    Part::MenuSurface => ("dropdown-menu-content", menu_surface(theme), None),
                    Part::MenuLabel(i) => (
                        "dropdown-menu-label",
                        plain
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.popover_foreground)
                            .rounded(px(charlotte_gpui::theme::RADIUS_MD)),
                        labels.get(i).cloned(),
                    ),
                    Part::MenuItem(i) => (
                        "dropdown-menu-item",
                        plain
                            .text_size(px(14.))
                            .text_color(theme.popover_foreground)
                            .rounded(px(charlotte_gpui::theme::RADIUS_MD)),
                        labels.get(i).cloned(),
                    ),
                    _ => return,
                };
                probe::capture::observed(name, b, style, text);
            }));
        }
        for link in &a.links {
            let href = link.href.clone();
            menu = menu.item(
                link.label.clone(),
                Self::action(cx, move |a, _, cx| a.follow(&href, cx)),
            );
        }
        menu.item(sign_out, Self::action(cx, |a, _, cx| a.sign_out(cx)))
            .into_any_element()
    }
    fn room_list(&mut self, s: &Screen, width: f32, w: &mut Window, cx: &mut Cx) -> AnyElement {
        let c = self.palette();
        let f = &s.frame;
        let phone = width <= 820.;
        let label = self.tr("Rooms", "대화");
        let add = self.tr("New room", "새 대화방");
        let target = f.new_room_href.clone();
        let button = Button::new("new-room")
            .aria_label(add)
            .theme(self.theme())
            .variant(ButtonVariant::Ghost)
            .size(if phone {
                ButtonSize::IconLg
            } else {
                ButtonSize::IconSm
            })
            .icon(icon(icons::PLUS, 16., c.sub))
            .on_click(cx.listener(move |a, _, _, cx| a.follow(&target, cx)));
        let mut header = row()
            .flex_none()
            .h(px(64.))
            .pl(px(if phone { S4 } else { S5 }))
            .pr(px(S3))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ty(if phone { (26., 36., 600.) } else { HEADING })
                    .words("h1", label),
            )
            .child(
                div()
                    .flex_none()
                    .rounded_full()
                    .child(button)
                    .probe("button"),
            );
        if phone {
            header = header.child(
                div()
                    .child(self.account_trigger(&f.account, cx))
                    .probe("v-phone"),
            );
        }
        let prompt = self.tr("Find a room or issue", "대화와 이슈 찾기");
        let field = self.view.product.search.get_or_insert_with(|| {
            let input =
                cx.new(|cx| gpui_component::input::InputState::new(w, cx).placeholder(prompt));
            cx.subscribe(&input, |_, _, _: &gpui_component::input::InputEvent, cx| {
                cx.notify()
            })
            .detach();
            input
        });
        let value = field.read(cx).value();
        let wanted = value.trim().to_lowercase();
        let has = |v: &str| v.to_lowercase().contains(&wanted);
        let editor = gpui_component::input::Input::new(field)
            .appearance(false)
            .bordered(false)
            .aria_label(prompt)
            .p_0()
            .size_full()
            .ty(if phone {
                (INPUT_SIZE, 20., 400.)
            } else {
                QUIET
            })
            .text_color(c.ink);
        let search = row()
            .flex_none()
            .h(px(if phone { 44. } else { 38. }))
            .mx(px(S4))
            .mb(px(S3))
            .px(px(S3))
            .rounded(px(PILL))
            .bg(c.press)
            .text_color(c.sub)
            .child(icon(icons::SEARCH, 16., c.sub))
            .child(div().flex_1().min_w_0().h_full().child(editor.measure(
                "input",
                Some(if value.is_empty() {
                    prompt.into()
                } else {
                    value
                }),
                None,
            )))
            .probe("v-search");
        let (background, mut marker) = selection("room-selection", R2, c.press, w, cx);
        let mut list = grow()
            .relative()
            .child(background)
            .px(px(S2))
            .pb(px(S4))
            .id("room-list")
            .overflow_y_scroll();
        let mut found = false;
        for r in &f.rooms {
            let all = has(&r.name) || has(&r.person.name);
            let issues: Vec<_> = r
                .issues
                .iter()
                .filter(|i| all || has(&i.title) || has(&format!("#{}", i.number)))
                .collect();
            if !all && issues.is_empty() {
                continue;
            }
            found = true;
            let mut line = row().child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .words("v-name", r.name.clone()),
            );
            if let Some(at) = r.at {
                line = line.child(
                    row()
                        .h(px(20.))
                        .flex_none()
                        .child(time(self.ko, at, true, s.now, c))
                        .probe("v-quiet"),
                );
            }
            let preview = div()
                .flex_1()
                .min_w_0()
                .ty(QUIET)
                .text_color(c.sub)
                .truncate();
            let preview = if let Some(p) = &r.preview {
                preview.words("v-quiet", p.clone())
            } else {
                preview.probe("v-quiet")
            };
            let text = col()
                .flex_1()
                .child(line.probe("v-line"))
                .child(
                    row()
                        .child(preview)
                        .children(count(r.needs_you, f.needs_you_partial, c))
                        .probe("v-line"),
                )
                .probe("v-two");
            let room = row()
                .relative()
                .flex_none()
                .gap(px(S3))
                .py(px(S2))
                .px(px(S3))
                .rounded(px(R2))
                .when(r.current, |d| d.children(marker.take()))
                .child(avatar(&r.person, 44., c))
                .child(text);
            list = list.child(
                link(room, &r.href, format!("room-{}", r.id), cx)
                    .hover(move |d| d.bg(c.muted))
                    .probe("v-roomlink"),
            );
            if !issues.is_empty() {
                let mut threads = col().flex_none().ml(px(33.)).pt(px(2.)).pb(px(S2));
                let height = if phone { 44. } else { 38. };
                for (index, i) in issues.iter().enumerate() {
                    let branch = div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(px(13.))
                        .h(px(height / 2.))
                        .border_l_2()
                        .border_b_2()
                        .rounded_bl(px(10.))
                        .border_color(if i.status == "running" {
                            c.thread
                        } else {
                            c.line
                        });
                    let anchor = row()
                        .h(px(height))
                        .px(px(S2))
                        .rounded(px(PILL))
                        .ty((14., 22., if i.group == "needs_you" { 600. } else { 400. }))
                        .when(i.current, |d| d.bg(c.press))
                        .child(status(&i.status, c, false))
                        .child(div().min_w_0().truncate().words("v-cut", i.title.clone()));
                    threads = threads.child(
                        div()
                            .relative()
                            .flex_none()
                            .pl(px(18.))
                            .when(index + 1 < issues.len(), |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .bottom_0()
                                        .border_l_2()
                                        .border_color(c.line),
                                )
                            })
                            .child(branch)
                            .child(
                                link(anchor, &i.href, format!("thread-{}", i.id), cx)
                                    .hover(move |d| d.bg(c.press))
                                    .probe("a"),
                            ),
                    );
                }
                list = list.child(threads.probe("v-threads"));
            }
        }
        if !found {
            list = list.child(div().ty(QUIET).text_color(c.sub).text_center().words(
                "v-empty",
                if wanted.is_empty() {
                    self.tr("No rooms yet.", "아직 대화방이 없습니다.")
                } else {
                    self.tr("Nothing found.", "찾는 대화나 이슈가 없습니다.")
                },
            ));
        }
        col()
            .min_h_0()
            .when(phone, |d| d.flex_1().bg(c.bg))
            .when(!phone, |d| {
                d.flex_none()
                    .w(px(if width <= 1180. { 264. } else { 304. }))
                    .bg(c.side)
                    .border_r_1()
                    .border_color(c.border)
            })
            .child(header.probe("v-bar"))
            .child(search)
            .child(list.probe("v-list"))
            .probe("v-rooms")
    }
}
