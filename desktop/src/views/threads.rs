use super::*;

fn issue_state(issue: &Issue) -> &str {
    if let Some(run) = &issue.latest_run
        && (run.active()
            || matches!(
                run.status.as_str(),
                "failed" | "unknown" | "interrupted" | "canceled"
            ))
        && !matches!(issue.status.as_str(), "done" | "canceled")
    {
        &run.status
    } else {
        &issue.status
    }
}
fn group(issue: &Issue) -> usize {
    match issue_state(issue) {
        "waiting_approval" | "in_review" => 0,
        "done" => 2,
        _ => 1,
    }
}

impl Desktop {
    pub(super) fn mark(&self, actor: &Actor) -> Div {
        let hue = tint(actor.department_id.unwrap_or_default());
        let c = self.c();
        let mark = row()
            .justify_center()
            .size(px(22.))
            .flex_shrink_0()
            .rounded_full()
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(actor.name.chars().next().unwrap_or('?').to_string());
        match actor.kind.as_str() {
            "worker" => mark.border_1().border_color(hue).bg(hue.opacity(0.1)),
            "coordinator" => mark.rounded(px(6.)).bg(hue).text_color(rgb(0xffffff)),
            "human" => mark.bg(c.ink).text_color(c.bg),
            _ => mark.bg(c.line),
        }
    }
    fn actor(&self, actor: &Actor) -> Div {
        let role = match actor.kind.as_str() {
            "worker" => self.tr("worker", "작업자"),
            "coordinator" => self.tr("coordinator", "코디네이터"),
            "human" => self.tr("person", "사람"),
            _ => self.tr("system", "시스템"),
        };
        row()
            .child(self.mark(actor))
            .child(clip(&actor.name).font_weight(FontWeight::MEDIUM))
            .child(self.small(role))
    }
    pub(super) fn status(&self, status: &str) -> &'static str {
        match status {
            "open" => self.tr("Open", "열림"),
            "in_progress" => self.tr("In progress", "진행 중"),
            "in_review" => self.tr("In review", "검토 중"),
            "done" => self.tr("Done", "완료"),
            "queued" => self.tr("Queued", "대기 중"),
            "starting" => self.tr("Starting", "시작 중"),
            "running" => self.tr("Running", "실행 중"),
            "waiting_approval" => self.tr("Needs approval", "승인 필요"),
            "canceling" => self.tr("Stopping", "중지 중"),
            "succeeded" => self.tr("Succeeded", "성공"),
            "canceled" => self.tr("Stopped", "중지됨"),
            "failed" => self.tr("Failed", "실패"),
            "interrupted" => self.tr("Interrupted", "중단됨"),
            "online" => self.tr("Online", "온라인"),
            "offline" => self.tr("Offline", "오프라인"),
            "revoked" => self.tr("Revoked", "연결 해제됨"),
            _ => self.tr("Unknown · reserved", "알 수 없음 · 점유 유지"),
        }
    }
    pub(super) fn status_icon(&self, status: &str) -> Div {
        let c = self.c();
        let (symbol, color) = match status {
            "running" => ("∿", c.thread),
            "in_review" => ("◎", c.attention),
            "waiting_approval" => ("!", c.attention),
            "succeeded" | "done" => ("✓", c.done),
            "online" => ("●", c.done),
            "queued" => ("◌", c.sub),
            "starting" => ("▷", c.sub),
            "canceling" => ("◧", c.sub),
            "canceled" => ("■", c.sub),
            "failed" => ("×", c.sub),
            "unknown" => ("?", c.sub),
            "interrupted" => ("Ⅱ", c.sub),
            "revoked" => ("⊘", c.sub),
            "in_progress" => ("◐", c.sub),
            _ => ("○", c.sub),
        };
        let glyph = div()
            .text_color(color)
            .text_size(px(17.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(symbol);
        if status == "running" {
            div().child(glyph.with_animation(
                "pulse",
                Animation::new(Duration::from_millis(1200)).repeat_synced(),
                |v, t| v.opacity(0.72 + 0.28 * (std::f32::consts::TAU * t).cos()),
            ))
        } else {
            glyph
        }
    }
    fn transition_status(&self, id: Uuid, current: &str) -> Div {
        let (old, t) = self.view.motion.status(id, current, false);
        let line = |state: &str| {
            row()
                .child(self.status_icon(state))
                .child(clip(self.status(state)))
        };
        div()
            .relative()
            .child(line(current).opacity(t))
            .when(t < 1., |v| {
                v.child(line(&old).absolute().inset_0().opacity(1. - t))
            })
    }
    fn card(&self, issue: &Issue, cx: &Cx) -> Stateful<Div> {
        let id = issue.id;
        let dep = issue.department_id;
        let state = issue_state(issue);
        let (previous, t) = self.view.motion.status(id, state, true);
        let title = issue.title.clone();
        let mut facts = row()
            .gap_1()
            .child(self.small(format!("{} #{}", issue.department_name, issue.number)));
        if let Some(worker) = &issue.worker {
            facts = facts
                .child(self.mark(worker))
                .child(self.small(&worker.name).truncate());
        }
        let card = self
            .box_card()
            .flex_row()
            .items_start()
            .gap_2()
            .child(
                div()
                    .relative()
                    .child(self.status_icon(state).opacity(t))
                    .when(t < 1., |v| {
                        v.child(
                            self.status_icon(&previous)
                                .absolute()
                                .inset_0()
                                .opacity(1. - t),
                        )
                    }),
            )
            .child(
                col()
                    .flex_1()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .line_clamp(2)
                            .child(title.clone()),
                    )
                    .child(
                        facts.child(
                            div()
                                .relative()
                                .flex_shrink_0()
                                .child(self.small(self.status(state)).opacity(t))
                                .when(t < 1., |v| {
                                    v.child(
                                        self.small(self.status(&previous))
                                            .absolute()
                                            .inset_0()
                                            .opacity(1. - t),
                                    )
                                }),
                        ),
                    ),
            );
        self.hit(card, format!("card-{id}"), cx, move |a, e, _, _| {
            let motion = &mut a.view.motion;
            motion.card_x = f32::from(e.position().x);
            motion.card_y = f32::from(e.position().y);
            motion.card = Some((id, title.clone()));
            a.navigate(Route {
                department: Some(dep),
                issue: Some(id),
                page: Page::Home,
            });
        })
    }
    pub(super) fn board(&self, all: bool, cx: &Cx) -> Div {
        let r = self.view.route;
        let inbox = r.page == Page::Inbox;
        let index = &self.view.data.index;
        let heading = if inbox {
            self.tr("Needs you", "확인 필요")
        } else if all {
            self.tr("All issues", "전체 이슈")
        } else {
            self.tr("Issues", "이슈")
        };
        let mut header = self.bar().child(title(heading));
        if !all {
            header = header.child(self.button(
                self.tr("＋ New issue", "＋ 새 이슈"),
                cx,
                |a, _, _| {
                    a.navigate(Route {
                        page: Page::NewIssue,
                        ..a.view.route
                    })
                },
            ));
        }
        let mut contents = column().gap(px(9.)).px(px(14.));
        let mut empty = true;
        if inbox {
            for approval in &index.approvals {
                let dep = approval.department_id;
                let issue = approval.issue_id;
                let name = index
                    .departments
                    .iter()
                    .find(|d| d.id == dep)
                    .map_or("", |d| &d.name);
                let line = self
                    .box_card()
                    .child(title(name))
                    .child(clip(&approval.summary))
                    .child(self.small(self.tr("Open to review", "열어서 검토")));
                contents = contents.child(self.hit(
                    line,
                    approval.id.to_string(),
                    cx,
                    move |a, _, _, _| {
                        a.navigate(Route {
                            department: Some(dep),
                            issue,
                            page: Page::Home,
                        })
                    },
                ));
                empty = false;
            }
        }
        for (n, label) in [
            self.tr("Needs you", "확인 필요"),
            self.tr("Working", "작업 중"),
            self.tr("Done", "완료"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut first = true;
            for issue in index.issues.iter().filter(|i| {
                (all || Some(i.department_id) == r.department)
                    && group(i) == n
                    && (!inbox || i.status == "in_review")
            }) {
                if first && !inbox {
                    contents = contents.child(self.small(label).mt_2());
                }
                first = false;
                empty = false;
                contents = contents.child(self.card(issue, cx));
            }
        }
        if empty {
            contents = contents.child(self.small(if inbox {
                self.tr("Nothing needs you right now.", "확인할 항목이 없습니다.")
            } else {
                self.tr("No issues yet.", "아직 이슈가 없습니다.")
            }));
        }
        pane().child(header).child(scroll("issues").child(contents))
    }
    fn approval(&self, a: &Approval, run: &Run, cx: &Cx) -> Div {
        let id = a.id;
        let pending = a.decision.is_none()
            && a.expires_at > now()
            && run.status == "waiting_approval"
            && a.actor_id == run.actor.id;
        let mut card = self
            .box_card()
            .when(pending, |v| {
                v.bg(self.c().attention.opacity(0.10))
                    .border_color(self.c().attention)
            })
            .child(
                row()
                    .child(self.actor(&run.actor))
                    .child(self.small(&a.kind)),
            )
            .child(
                div()
                    .bg(self.c().card)
                    .rounded_lg()
                    .p_2()
                    .child(a.summary.clone()),
            );
        let t = self
            .view
            .motion
            .toggle(&format!("decision-{id}"), pending, 160., pending);
        if t > 0. {
            let mut buttons = row().h(px(34. * t)).overflow_hidden().opacity(t);
            let retry = self.view.decisions.get(&id);
            if pending && retry != Some(&false) {
                buttons = buttons.child(self.primary(self.button(
                    self.tr("Allow once", "한 번 허용"),
                    cx,
                    move |app, _, cx| app.decide(id, true, cx),
                )));
            }
            if pending && retry != Some(&true) {
                buttons =
                    buttons.child(self.button(self.tr("Deny", "거부"), cx, move |app, _, cx| {
                        app.decide(id, false, cx)
                    }));
            }
            card = card.child(buttons);
        }
        if !pending {
            let label = match a.decision.as_deref() {
                Some("allow_once") if a.allowed == Some(false) => {
                    self.tr("Allowed · not applied", "허용됨 · 적용되지 않음")
                }
                Some("allow_once") if a.allowed.is_none() => {
                    self.tr("Allowed · awaiting machine", "허용됨 · 기기 응답 대기 중")
                }
                Some("allow_once") => self.tr("Allowed once", "한 번 허용함"),
                Some("deny") => self.tr("Denied", "거부함"),
                Some("expired") => self.tr("Expired", "만료됨"),
                _ if a.expires_at <= now() => self.tr("Expired", "만료됨"),
                _ => self.tr("Closed", "종료됨"),
            };
            let name = if a.decided_by == self.view.client.as_ref().map(|o| o.workspace().actor_id)
            {
                &self.session.as_ref().unwrap().account().name
            } else {
                self.tr("System", "시스템")
            };
            card = card.child(self.small(format!("{name} · {label}")).opacity(1. - t));
        }
        self.view.motion.arrival(id, card)
    }
    fn run(&self, run: &Run, cx: &Cx) -> Div {
        let id = run.id;
        let expanded = self.view.expanded.contains(&id);

        let summary = row()
            .py_1()
            .child(if expanded { "⌄" } else { "›" })
            .child(self.actor(&run.actor))
            .child(self.transition_status(id, &run.status));
        let mut view =
            col().gap_1().child(
                self.hit(summary, format!("run-{id}"), cx, move |app, _, _, _| {
                    if !app.view.expanded.remove(&id) {
                        app.view.expanded.insert(id);
                    }
                    app.refresh_at = Instant::now();
                }),
            );
        if let Some(progress) = self.view.data.progress.get(&id) {
            if progress.history_lost {
                view = view.child(self.small(self.tr(
                    "Session history lost. Started from recent messages.",
                    "세션 기록을 복구할 수 없어 최근 메시지로 다시 시작했습니다.",
                )));
            }
            let t = self
                .view
                .motion
                .toggle(&format!("detail-{id}"), expanded, 160., false);
            if t > 0. {
                let mut steps = col()
                    .pl_3()
                    .ml_2()
                    .gap_1()
                    .border_l_1()
                    .border_color(self.c().line)
                    .opacity(t)
                    .child(self.small(format!(
                        "{} · {}",
                        self.tr("Initiated by", "시작한 사람"),
                        run.initiated_by.name
                    )));
                if progress.truncated {
                    steps = steps.child(
                        self.small(self.tr("Showing recent steps.", "최근 단계만 표시됩니다.")),
                    );
                }
                for e in &progress.events {
                    let line = match &e.event {
                        Step::ToolStarted { summary }
                        | Step::ToolUpdated { summary }
                        | Step::ToolFinished { summary } => summary.clone(),
                        Step::Usage {
                            input_tokens,
                            output_tokens,
                        } => format!(
                            "{} · {input_tokens} ↑ {output_tokens} ↓",
                            self.tr("Tokens", "토큰")
                        ),
                        Step::TurnFinished { outcome } => self.status(outcome).into(),
                        Step::RuntimeDisconnected { .. } => {
                            self.tr("Runtime disconnected", "런타임 연결 끊김").into()
                        }
                        _ => continue,
                    };
                    steps =
                        steps.child(self.small(line).opacity(self.view.motion.stream(id, e.seq)));
                }
                view = view.child(steps.when(t < 1., |v| v.max_h(px(240. * t)).overflow_hidden()));
            }
            if expanded || run.active() {
                let mut text = String::new();
                let mut highlights = Vec::new();
                for e in &progress.events {
                    if let Step::TextDelta { text: delta } = &e.event {
                        let start = text.len();
                        text.push_str(delta);
                        let alpha = self.view.motion.stream(id, e.seq);
                        if alpha < 1. {
                            highlights.push((
                                start..text.len(),
                                HighlightStyle {
                                    color: Some(self.c().ink.opacity(alpha).into()),
                                    ..Default::default()
                                },
                            ));
                        }
                    }
                }
                if !text.is_empty() {
                    view = view.child(StyledText::new(text).with_highlights(highlights));
                }
            }
            for a in &progress.approvals {
                view = view.child(
                    div()
                        .id(SharedString::from(a.id.to_string()))
                        .child(self.approval(a, run, cx)),
                );
            }
        }
        self.view.motion.arrival(id, view)
    }
    fn conversation(&self, id: Uuid, t: &Thread, issue: bool, cx: &Cx) -> Div {
        let mut log = col().gap(px(16.)).w_full().flex_shrink_0();
        if has_older(t) {
            if self.view.depth.get(&id).copied().unwrap_or_default() < 5 {
                log = log.child(self.button(
                    self.tr("Load earlier", "이전 기록 보기"),
                    cx,
                    move |a, _, _| {
                        *a.view.depth.entry(id).or_default() += 1;
                        a.refresh_at = Instant::now();
                    },
                ));
            } else {
                log = log.child(self.small(self.tr(
                    "Showing the latest 300 entries.",
                    "최근 300개 항목만 표시됩니다.",
                )));
            }
        }
        let mut items = vec![];
        for m in &t.messages.items {
            let me = m.actor.kind == "human";
            let mut entry = col()
                .gap_1()
                .max_w(relative(0.9))
                .when(me, |v| v.self_end().items_end())
                .when(!me, |v| v.self_start())
                .child(self.actor(&m.actor))
                .child(
                    div()
                        .px(px(14.))
                        .py(px(10.))
                        .rounded(px(18.))
                        .bg(if me { self.c().me } else { self.c().muted })
                        .child(if m.body.is_empty() && m.linked_issue_id.is_some() {
                            self.tr("Issue update", "이슈 업데이트").to_string()
                        } else {
                            m.text()
                        }),
                );
            if m.delivery != "none" {
                entry = entry.child(self.small(match m.delivery.as_str() {
                    "delivered" => self.tr("Delivered", "전달됨"),
                    "queued" => self.tr("Queued", "대기 중"),
                    _ => self.tr("Awaiting delivery", "전달 확인 중"),
                }));
            }
            if !issue {
                for linked in self.view.data.index.issues.iter().filter(|i| {
                    Some(i.id) == m.linked_issue_id || i.origin_message_id == Some(m.id)
                }) {
                    entry = entry.child(self.card(linked, cx));
                }
            }
            items.push((
                m.created_at,
                m.id,
                self.view.motion.arrival(
                    m.id,
                    col()
                        .when(me, |v| v.items_end())
                        .when(!me, |v| v.items_start())
                        .child(entry),
                ),
            ));
        }
        for run in &t.attempts.items {
            items.push((run.created_at, run.id, self.run(run, cx)));
        }
        for a in &t.activity.items {
            let description = match a.action.as_str() {
                "status_changed" => format!(
                    "{} {}",
                    self.tr("changed status to", "상태 변경 ·"),
                    self.status(a.after.as_deref().unwrap_or_default())
                ),
                "worker_assigned" => self.tr("assigned a worker", "작업자 배정").into(),
                "worker_retired" => self.tr("retired a worker", "작업자 교체").into(),
                "run_stopping" => self.tr("requested stop", "중지 요청").into(),
                "run_queued" => self.tr("queued a run", "실행 대기열에 추가").into(),
                "machine_revoked" => self.tr("revoked machine access", "기기 연결 해제").into(),
                _ => continue,
            };
            let line = row()
                .flex_wrap()
                .child(self.actor(&a.actor))
                .child(self.small(description));
            items.push((a.created_at, a.id, self.view.motion.arrival(a.id, line)));
        }
        if items.is_empty() {
            log = log.child(self.small(if issue {
                self.tr(
                    "No worker yet. Start this issue to assign one.",
                    "아직 작업자가 없습니다. 이슈를 시작해 배정하세요.",
                )
            } else {
                self.tr(
                    "Send a message to your coordinator.",
                    "코디네이터에게 메시지를 보내세요.",
                )
            }));
        }
        items.sort_by_key(|i| i.0);
        for (_, key, entry) in items {
            log = log.child(div().id(SharedString::from(key.to_string())).child(entry));
        }
        log
    }
    fn composer(
        &mut self,
        id: Uuid,
        issue: bool,
        hint: String,
        w: &mut Window,
        cx: &mut Cx,
    ) -> Div {
        let input = self
            .view
            .drafts
            .entry(id)
            .or_insert_with(|| {
                let input = cx.new(|cx| {
                    TextareaState::new(w, cx)
                        .auto_grow(1, 5)
                        .submit_on_enter(true)
                });
                cx.subscribe(
                    &input,
                    move |app, _, event: &gpui_component::input::InputEvent, cx| {
                        if let gpui_component::input::InputEvent::PressEnter {
                            shift: false, ..
                        } = event
                        {
                            if app.view.drafts.contains_key(&id) {
                                app.send(id, issue, cx);
                            }
                            cx.notify();
                        }
                    },
                )
                .detach();
                input
            })
            .clone();
        let mut panel = col()
            .mx_auto()
            .w_full()
            .max_w(px(740.))
            .gap_1()
            .px(px(16.))
            .pb(px(12.))
            .flex_shrink_0();
        if self.view.mentions == Some(id) {
            let mut menu = row().flex_wrap();
            let coordinator = self
                .view
                .data
                .home
                .as_ref()
                .map(|h| &h.department.coordinator);
            let worker = self
                .view
                .data
                .detail
                .as_ref()
                .and_then(|d| d.issue.worker.as_ref());
            for actor in coordinator.into_iter().chain(worker) {
                let name = actor.name.clone();
                menu = menu.child(self.button(format!("@{name}"), cx, move |a, w, cx| {
                    let quoted = serde_json::to_string(&name).unwrap();
                    a.view.drafts[&id].update(cx, |input, cx| {
                        input.set_value(format!("{} @{quoted} ", input.value()), w, cx);
                        input.focus(w, cx);
                    });
                    a.view.mentions = None;
                }));
            }
            panel = panel.child(menu.with_animation(
                "mentions",
                Animation::new(Duration::from_millis(160)),
                |v, t| v.opacity(t),
            ));
        }
        let mut line = row()
            .border_1()
            .border_color(self.c().line)
            .bg(self.c().card)
            .rounded(px(20.))
            .p(px(6.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Textarea::new(&input).bordered(false)),
            );
        if issue {
            line = line.child(self.button("@", cx, move |a, _, _| {
                a.view.mentions = if a.view.mentions == Some(id) {
                    None
                } else {
                    Some(id)
                }
            }));
        }
        panel
            .child(self.small(hint))
            .child(
                line.child(
                    self.primary(self.button("↑", cx, move |a, _, cx| a.send(id, issue, cx))),
                ),
            )
    }
    fn stop(&self, id: Uuid, cx: &Cx) -> Stateful<Div> {
        self.button(self.tr("Stop", "중지"), cx, move |a, _, cx| {
            a.submit(json!({"action":"stop_run","target_run_id":id}), cx)
        })
    }
    fn machine_state(&self, repo: &Repository) -> Option<Div> {
        self.view
            .data
            .index
            .machines
            .iter()
            .find(|m| m.id == repo.daemon_id && m.status != "online")
            .map(|m| self.small(format!("○ {} · {}", m.name, self.status(&m.status))))
    }
    pub(super) fn chat(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let Some(home) = &self.view.data.home else {
            return pane().child(self.small(self.tr("Loading chat…", "대화 불러오는 중…")));
        };
        let d = &home.department;
        let id = d.id;
        let hint = format!("{} {}", self.tr("Message", "메시지 ·"), d.coordinator.name);
        let mut header = self
            .bar()
            .child(self.mark(&d.coordinator))
            .child(
                col().child(title(&d.name)).child(
                    self.small(format!(
                        "{} · {} · {}",
                        d.coordinator.name,
                        if d.runtime == "fake" {
                            self.tr("Simulation", "시뮬레이션")
                        } else {
                            &d.runtime
                        },
                        d.repository.daemon_name
                    ))
                    .truncate(),
                ),
            )
            .child(space());
        if let Some(run) = home
            .thread
            .attempts
            .items
            .iter()
            .find(|r| r.active() && r.status != "canceling")
        {
            header = header.child(self.stop(run.id, cx));
        }
        let page = pane()
            .child(
                header.child(self.button(self.tr("Settings", "설정"), cx, |a, _, _| a.edit(true))),
            )
            .children(self.machine_state(&d.repository))
            .child(
                scroll("chat").track_scroll(&self.view.scroll[&id]).child(
                    column()
                        .mt_auto()
                        .child(self.conversation(id, &home.thread, false, cx)),
                ),
            );
        page.child(self.composer(id, false, hint, w, cx))
    }
    pub(super) fn issue(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let mut bar = self.bar().child(self.button("‹", cx, |a, _, _| a.back()));
        let Some(detail) = &self.view.data.detail else {
            return pane()
                .child(bar.child(self.small(self.tr("Loading issue…", "이슈 불러오는 중…"))));
        };
        let issue = &detail.issue;
        let id = issue.id;
        let latest = issue.latest_run.as_ref();
        let mut hint = self.tr(
            "Mention a worker or coordinator to start work.",
            "작업자 또는 코디네이터를 멘션하면 작업이 시작됩니다.",
        );
        bar = bar.child(title(format!(
            "{} #{}",
            issue.department_name, issue.number
        )));
        if let Some(run) = latest.filter(|r| r.active()) {
            if run.status != "canceling" {
                bar = bar.child(self.stop(run.id, cx));
            }
            hint = if self
                .view
                .data
                .progress
                .get(&run.id)
                .is_some_and(|p| p.can_steer == Some(true))
            {
                self.tr("Send to the worker now.", "작업자에게 지금 보냅니다.")
            } else {
                self.tr("Queues for the next turn.", "다음 차례에 전달됩니다.")
            };
        } else if latest.is_none_or(|r| r.status != "unknown") {
            let start = if latest.is_some() {
                self.tr("Continue", "계속")
            } else {
                self.tr("Start", "시작")
            };
            bar = bar.child(self.primary(self.button(start, cx, move |a, _, cx| {
                a.submit(json!({"action":"start_issue","issue_id":id}), cx)
            })));
            if latest.is_some() {
                bar = bar.child(self.button(
                    self.tr("Start fresh", "새로 시작"),
                    cx,
                    move |a, _, cx| {
                        a.submit(
                            json!({"action":"start_issue","issue_id":id,"fresh":true}),
                            cx,
                        )
                    },
                ));
            }
        }
        let mut facts = row()
            .flex_wrap()
            .child(self.transition_status(issue.id, &issue.status))
            .child(self.small(self.tr("Opened by", "생성자")))
            .child(self.actor(&issue.opened_by));
        if let Some(worker) = &issue.worker {
            facts = facts.child(self.actor(worker));
        }
        if issue.initiated_by.id != issue.opened_by.id {
            facts = facts
                .child(self.small(self.tr("Initiated by", "시작한 사람")))
                .child(self.actor(&issue.initiated_by));
        }
        if issue.status != "done" {
            facts = facts.child(self.button(
                self.tr("Mark done", "완료 처리"),
                cx,
                move |a, _, cx| {
                    a.submit(
                        json!({"action":"set_status","issue_id":id,"status":"done"}),
                        cx,
                    )
                },
            ));
        } else {
            facts = facts.child(self.button(
                self.tr("Reopen", "다시 열기"),
                cx,
                move |a, _, cx| {
                    a.submit(
                        json!({"action":"set_status","issue_id":id,"status":"open"}),
                        cx,
                    )
                },
            ));
        }
        let mut body = column()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(21.))
                    .line_height(px(28.))
                    .child(issue.title.clone()),
            )
            .child(facts)
            .child(self.small(format!(
                "{} · {}",
                detail.repository.name,
                detail.branch.as_deref().unwrap_or("—")
            )))
            .children(self.machine_state(&detail.repository));
        if latest.is_some_and(|run| run.status == "unknown") {
            body = body.child(self.small(self.tr(
                "The previous run may still own this checkout. Check the machine before resuming.",
                "이전 실행이 저장소를 사용 중일 수 있습니다. 계속하기 전에 기기를 확인하세요.",
            )));
        }
        if !detail.body.is_empty() {
            body = body.child(detail.body.clone());
        }
        let page = pane().child(bar).child(
            scroll("detail")
                .track_scroll(&self.view.scroll[&id])
                .child(body.child(self.conversation(id, &detail.thread, true, cx))),
        );
        page.child(self.composer(id, true, hint.into(), w, cx))
    }
}
