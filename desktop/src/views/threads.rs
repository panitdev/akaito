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

/// Finishing a review names the run on screen, so a newer result is refused.
fn status_action(issue: &Issue, status: &str) -> Value {
    if issue.status == "in_review" && status == "done" {
        let run = issue.latest_run.as_ref().map(|run| run.id);
        json!({"action":"mark_done","issue_id":issue.id,"reviewed_run_id":run})
    } else {
        json!({"action":"set_status","issue_id":issue.id,"status":status})
    }
}

/// English and Korean words for a message's delivery state.
fn delivery(value: &str) -> Option<(&'static str, &'static str)> {
    Some(match value {
        "none" => return None,
        "delivered" => ("Delivered", "전달됨"),
        "queued" => ("Queued", "대기 중"),
        "prompt" | "steer" => ("Awaiting delivery", "전달 확인 중"),
        "included" => ("Passed on with the next run", "다음 작업에 함께 전달됨"),
        "missed" => (
            "Not delivered. Continue the work to pass it on.",
            "전달되지 않았습니다. 작업을 계속하면 함께 전달됩니다.",
        ),
        // A newer server. Never guess whether the message arrived.
        _ => ("Delivery status unknown", "전달 상태를 알 수 없음"),
    })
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
        if status == "running" && !self.view.motion.reduced {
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

        let mut facts = row()
            .gap_1()
            .child(self.small(format!("{} #{}", issue.department_name, issue.number)));
        if let Some(worker) = &issue.worker {
            facts = facts
                .child(self.mark(worker))
                .child(self.small(&worker.name).truncate());
        }
        let origin = std::rc::Rc::new(std::cell::Cell::new(Point::<Pixels>::default()));
        let measured = origin.clone();
        let flying = self.view.motion.flying(id);
        let card = self
            .box_card()
            .py(px(11.))
            .when(self.view.route.issue == Some(id), |v| {
                v.border_color(self.c().thread)
            })
            .on_children_prepainted(move |bounds, _, _| measured.set(bounds[0].origin))
            .flex_row()
            .items_start()
            .gap_2()
            .child(
                div()
                    .relative()
                    .w(px(16.))
                    .opacity(if flying { 0. } else { 1. })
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
                            .opacity(if flying { 0. } else { 1. })
                            .line_clamp(2)
                            .child(issue.title.clone()),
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
        self.hit(card, format!("card-{id}"), cx, move |a, _, w, cx| {
            a.focus.focus(w, cx);
            let motion = &mut a.view.motion;
            motion.card_x = origin.get().x.into();
            motion.card_y = origin.get().y.into();
            motion.card = Some(id);
            a.navigate(Route {
                department: Some(dep),
                issue: Some(id),
                page: Page::Home,
            });
        })
    }
    /// A later mention of an issue: its state when that attempt ended, not now.
    fn update(&self, m: &Message, id: Uuid, cx: &Cx) -> Stateful<Div> {
        let issue = self.view.data.index.issues.iter().find(|i| i.id == id);
        let dep = self.view.route.department;
        let mut parts: Vec<String> = issue.iter().map(|i| format!("#{}", i.number)).collect();
        parts.extend(m.source_worker_name.clone());
        parts.push(match &m.source_status {
            Some(status) => self.status(status).into(),
            None => self.tr("Issue update", "이슈 업데이트").into(),
        });
        let line = row()
            .gap_2()
            .px_2()
            .rounded_md()
            .border_1()
            .border_color(gpui::transparent_black())
            .children(m.source_status.as_ref().map(|s| self.status_icon(s)))
            .child(self.small(parts.join(" · ")).truncate());
        self.hit(line, format!("update-{}", m.id), cx, move |a, _, w, cx| {
            a.focus.focus(w, cx);
            // There is no card here for the title to travel from.
            a.view.motion.card = None;
            a.navigate(Route {
                department: dep,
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
        // Keep the returning headline clear of the group heading.
        let p = self.view.motion.position;
        let contents = contents.when(self.view.motion.moving, |v| {
            v.relative()
                .left(px(16. * p))
                .opacity((1. - p * 4.).max(0.))
        });
        pane().child(header).child(scroll("issues").child(contents))
    }
    fn approval(&self, a: &Approval, run: &Run, cx: &Cx) -> Div {
        let id = a.id;
        let pending = a.decision.is_none()
            && a.expires_at > now()
            && run.status == "waiting_approval"
            && a.actor_id == run.actor.id;
        let t = self
            .view
            .motion
            .toggle(&format!("decision-{id}"), pending, 160., pending);
        let c = self.c();
        let card = self
            .box_card()
            .bg(c.card.blend(c.attention.opacity(0.10 * t)))
            .border_color(c.line.blend(c.attention.opacity(t)))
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
        let mut footer = div().relative().h(px(21. + 13. * t)).overflow_hidden();
        if t > 0. {
            let retry = self.view.decisions.get(&id);
            let allow = self.keyed_button(
                format!("allow-{id}"),
                self.tr("Allow once", "한 번 허용"),
                cx,
                move |a, _, cx| a.decide(id, true, cx),
            );
            let deny = self.keyed_button(
                format!("deny-{id}"),
                self.tr("Deny", "거부"),
                cx,
                move |a, _, cx| a.decide(id, false, cx),
            );
            footer = footer.child(
                row()
                    .absolute()
                    .opacity(t)
                    .child(
                        self.primary(allow)
                            .disabled(!pending || retry == Some(&false)),
                    )
                    .child(deny.disabled(!pending || retry == Some(&true))),
            );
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
            let name = if a.decided_by.is_some()
                && a.decided_by == self.view.client.as_ref().map(|o| o.workspace().actor_id)
            {
                &self.auth.session.as_ref().unwrap().account().name
            } else {
                self.tr("System", "시스템")
            };
            footer = footer.child(
                self.small(format!("{name} · {label}"))
                    .truncate()
                    .opacity(1. - t),
            );
        }
        self.view.motion.arrival(id, card.child(footer))
    }
    fn run(&self, run: &Run, loaded: bool, cx: &Cx) -> Div {
        let id = run.id;
        let expanded = self.view.expanded.contains(&id);

        let mut view = col().gap_1().child(
            row()
                .child(self.actor(&run.actor))
                .child(self.transition_status(id, &run.status)),
        );
        let mut steps = col().gap_1().child(self.small(format!(
            "{} · {}",
            self.tr("Initiated by", "시작한 사람"),
            run.initiated_by.name
        )));
        let mut text = String::new();
        if let Some(progress) = self.view.data.progress.get(&id) {
            if progress.truncated {
                steps = steps
                    .child(self.small(self.tr("Showing recent steps.", "최근 단계만 표시됩니다.")));
            }
            if progress.history_lost {
                view = view.child(self.small(if run.actor.kind == "worker" {
                    self.tr(
                        "The agent couldn’t resume its earlier session. The files in the worktree and all messages are still here, but the agent no longer remembers that session. Of the conversation, it received only recent messages.",
                        "에이전트가 이전 세션을 이어가지 못했습니다. 작업 트리의 파일과 메시지는 모두 남아 있지만, 에이전트는 이전 세션의 내용을 기억하지 못합니다. 대화는 최근 메시지만 전달받았습니다.",
                    )
                } else {
                    self.tr(
                        "The agent couldn’t resume its earlier session. All messages are still here, but the agent no longer remembers that session. Of the conversation, it received only recent messages.",
                        "에이전트가 이전 세션을 이어가지 못했습니다. 메시지는 모두 남아 있지만, 에이전트는 이전 세션의 내용을 기억하지 못합니다. 대화는 최근 메시지만 전달받았습니다.",
                    )
                }));
            }
            let mut timeline = AgentRun::new("events", self.theme())
                .node_size(26.)
                .reveal_on_mount(false);
            for e in &progress.events {
                let line = match &e.event {
                    Step::TextDelta { text: delta } => {
                        text.push_str(delta);
                        continue;
                    }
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
                    Step::RequestWithdrawn { .. } => {
                        self.tr("Approval withdrawn", "승인 요청 철회").into()
                    }
                    _ => continue,
                };
                timeline =
                    timeline.message(SharedString::from(e.seq.to_string()), self.small(line));
            }
            steps = steps.child(timeline);
        }
        if !run.active() && !text.is_empty() {
            steps = steps.child(StreamText::new("transcript", text.clone()).instant(true));
        }
        view = view.child(
            Collapsible::new("run", self.tr("Run steps", "실행 단계"))
                .theme(self.theme())
                .open(expanded)
                .on_open_change(cx.processor(move |app, open: bool, _, cx| {
                    if open {
                        app.view.expanded.insert(id);
                    } else {
                        app.view.expanded.remove(&id);
                    }
                    app.refresh_at = Instant::now();
                    cx.notify();
                }))
                .child(steps),
        );
        if run.active() {
            view = view.child(
                StreamText::new("live", text)
                    .instant(loaded)
                    .streaming(true)
                    .options(
                        StreamOptions::default()
                            .tick(48)
                            .max_lag(360)
                            .burst_threshold(None)
                            .fade(90),
                    ),
            );
        }
        if let Some(progress) = self.view.data.progress.get(&id) {
            for a in &progress.approvals {
                view = view.child(
                    div()
                        .id(SharedString::from(a.id.to_string()))
                        .child(self.approval(a, run, cx)),
                );
            }
        }
        view
    }
    fn draft(&mut self, id: Uuid, hint: String, w: &mut Window, cx: &mut Cx) {
        self.view.scrolls.entry(id).or_default();
        self.view.drafts.entry(id).or_insert_with(|| {
            let input = cx.new(|cx| {
                TextareaState::builder()
                    .submit_on_enter(true)
                    .max_rows(5)
                    .placeholder(hint)
                    .build(w, cx)
            });
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            input
        });
    }
    fn conversation(
        &self,
        id: Uuid,
        t: &Thread,
        issue: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) -> AgentChat {
        let handle = &self.view.scrolls[&id];
        // The tail lives only while mounted. The reading position survives navigation.
        let tail = w.use_keyed_state(SharedString::from(format!("tail-{id}")), cx, |_, _| {
            if (!t.messages.items.is_empty()
                || !t.attempts.items.is_empty()
                || !t.activity.items.is_empty())
                && let Some(position) = handle.position()
            {
                handle.restore(position);
            }
            std::cell::Cell::new(None)
        });
        let previous = tail.read(cx).get();
        let mut log =
            AgentChat::new(SharedString::from(id.to_string()), self.theme()).scroll_handle(handle);
        let mut rows = usize::from(has_older(t));

        if has_older(t) {
            log = if self.view.depth.get(&id).copied().unwrap_or_default() < 5 {
                log.metadata(
                    "earlier",
                    self.button(
                        self.tr("Load earlier", "이전 기록 보기"),
                        cx,
                        move |a, _, _| {
                            *a.view.depth.entry(id).or_default() += 1;
                            a.refresh_at = Instant::now();
                        },
                    ),
                )
            } else {
                log.metadata(
                    "earlier",
                    self.small(self.tr(
                        "Showing the latest 300 entries.",
                        "최근 300개 항목만 표시됩니다.",
                    )),
                )
            };
        }
        enum Entry<'a> {
            Message(&'a Message),
            Turn(AnyElement),
        }
        let mut items = vec![];
        for m in &t.messages.items {
            items.push((m.created_at, m.id, Entry::Message(m)));
        }
        for run in &t.attempts.items {
            items.push((
                run.created_at,
                run.id,
                Entry::Turn(self.run(run, previous.is_none(), cx).into_any_element()),
            ));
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
            items.push((a.created_at, a.id, Entry::Turn(line.into_any_element())));
        }
        if items.is_empty() {
            log = log.metadata(
                "empty",
                self.small(if issue {
                    self.tr(
                        "No worker yet. Start this issue to assign one.",
                        "아직 작업자가 없습니다. 이슈를 시작해 배정하세요.",
                    )
                } else {
                    self.tr(
                        "Send a message to your coordinator.",
                        "코디네이터에게 메시지를 보내세요.",
                    )
                }),
            );
        }
        items.sort_by_key(|i| i.0);
        tail.read(cx).set(items.last().map(|item| item.1));
        // Count rendered rows, including headers, delivery labels and linked cards.
        let mut history = 0;
        let mut mentioned = HashSet::new();
        for (_, key, entry) in items {
            let at_tail = Some(key) == previous;
            rows += 1;
            let key = SharedString::from(key.to_string());
            let m = match entry {
                Entry::Message(m) => m,
                Entry::Turn(turn) => {
                    log = log.metadata(key, turn);
                    if at_tail {
                        history = rows;
                    }
                    continue;
                }
            };
            // The first mention keeps the live card. A notice about the same
            // issue is one line with the outcome it reported.
            if let Some(id) = m.linked_issue_id.filter(|id| {
                !issue && m.actor.kind == "system" && m.body.is_empty() && mentioned.contains(id)
            }) {
                log = log.metadata(key, row().child(self.update(m, id, cx)));
                if at_tail {
                    history = rows;
                }
                continue;
            }
            let text = if m.body.is_empty() && m.linked_issue_id.is_some() {
                self.tr("Issue update", "이슈 업데이트").to_string()
            } else {
                m.text()
            };
            if m.actor.kind == "human" {
                log = log.user(key.clone(), text, m.delivery == "queued");
            } else if m.actor.kind == "system" || m.linked_issue_id.is_some() {
                log = log.metadata(
                    key.clone(),
                    row().child(self.actor(&m.actor)).child(self.small(text)),
                );
            } else {
                rows += 1;
                log = log
                    .metadata(
                        (ElementId::from(key.clone()), "actor"),
                        self.actor(&m.actor),
                    )
                    .reply(key.clone(), Some(text.into()), false);
            }
            if let Some((en, ko)) = delivery(&m.delivery) {
                rows += 1;
                log = log.metadata(
                    (ElementId::from(key.clone()), "delivery"),
                    self.small(self.tr(en, ko)),
                );
            }
            if !issue {
                for linked in self.view.data.index.issues.iter().filter(|i| {
                    Some(i.id) == m.linked_issue_id || i.origin_message_id == Some(m.id)
                }) {
                    if !mentioned.insert(linked.id) {
                        continue;
                    }
                    rows += 1;
                    log = log.metadata(
                        SharedString::from(format!("{key}-{}", linked.id)),
                        self.card(linked, cx),
                    );
                }
            }
            if at_tail {
                history = rows;
            }
        }
        log.history_len(if previous.is_none() { rows } else { history })
            .composer(
                &self.view.drafts[&id],
                cx.processor(move |a, text, w, cx| a.send(id, issue, text, w, cx)),
            )
            .sending(self.busy)
    }
    fn stop(&self, id: Uuid, cx: &Cx) -> Button {
        self.keyed_button(
            format!("stop-{id}"),
            self.tr("Stop", "중지"),
            cx,
            move |a, _, cx| a.submit(json!({"action":"stop_run","target_run_id":id}), cx),
        )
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
        let id = home.department.id;
        self.draft(
            id,
            format!(
                "{} {}",
                self.tr("Message", "메시지 ·"),
                home.department.coordinator.name
            ),
            w,
            cx,
        );
        let home = self.view.data.home.as_ref().unwrap();
        let d = &home.department;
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
        pane()
            .child(
                header.child(self.button(self.tr("Settings", "설정"), cx, |a, _, _| a.edit(true))),
            )
            .children(self.machine_state(&d.repository))
            .child(fit_log(self.conversation(id, &home.thread, false, w, cx)))
    }
    fn issue_title(&self, issue: &Issue) -> Div {
        column().pb_2().child(self.headline(issue, 1.).opacity(
            if self.view.motion.flying(issue.id) {
                0.
            } else {
                1.
            },
        ))
    }
    pub(super) fn headline(&self, issue: &Issue, t: f32) -> Div {
        row()
            .items_start()
            .child(self.status_icon(issue_state(issue)).w(px(16.)))
            .child(
                div()
                    .flex_1()
                    .line_clamp(2)
                    .font_weight(if t < 0.5 {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::SEMIBOLD
                    })
                    .text_size(px(14. + 7. * t))
                    .line_height(px(21. + 7. * t))
                    .child(issue.title.clone()),
            )
    }
    pub(super) fn issue(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let mut bar = self.bar().child(self.button("‹", cx, |a, w, cx| {
            a.focus.focus(w, cx);
            a.back()
        }));
        let Some(detail) = &self.view.data.detail else {
            let issue = self
                .view
                .data
                .index
                .issues
                .iter()
                .find(|i| Some(i.id) == self.view.route.issue);
            return pane()
                .child(bar.child(self.small(self.tr("Loading issue…", "이슈 불러오는 중…"))))
                .children(issue.map(|i| self.issue_title(i)));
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
        let (label, status) = if issue.status == "done" {
            (self.tr("Reopen", "다시 열기"), "open")
        } else {
            (self.tr("Mark done", "완료 처리"), "done")
        };
        let action = status_action(issue, status);
        facts = facts.child(self.button(label, cx, move |a, _, cx| a.submit(action.clone(), cx)));
        let mut body = column()
            .pt_0()
            .pb_2()
            .gap_2()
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
        let heading = self.issue_title(issue);
        let mut menu = DropdownMenu::new("mention", self.stack.clone())
            .theme(self.theme())
            .label("@")
            .size(ButtonSize::Sm);
        for actor in self
            .view
            .data
            .home
            .as_ref()
            .map(|h| &h.department.coordinator)
            .into_iter()
            .chain(issue.worker.as_ref())
        {
            let quoted = serde_json::to_string(&actor.name).unwrap();
            menu = menu.item(
                format!("@{}", actor.name),
                Self::action(cx, move |a, w, cx| {
                    if let Some(field) = a.view.drafts.get(&id) {
                        field.update(cx, |input, cx| {
                            input.set_value(format!("{} @{quoted} ", input.value(cx)), w, cx);
                            input.focus_handle(cx).focus(w, cx);
                        });
                    }
                }),
            );
        }
        self.draft(id, self.tr("Comment", "댓글").into(), w, cx);
        let thread = &self.view.data.detail.as_ref().unwrap().thread;
        pane()
            .child(bar)
            .child(heading)
            .child(
                scroll("description")
                    .flex_none()
                    .max_h(relative(0.35))
                    .child(body.when(self.view.motion.flying(id), |v| {
                        let distance = (self.view.motion.card_y - 80.).max(0.)
                            * (1. - self.view.motion.position);
                        v.relative()
                            .top(px(distance))
                            .opacity((1. - distance / 120.).max(0.))
                    })),
            )
            .child(fit_log(self.conversation(id, thread, true, w, cx)))
            .child(row().px_3().pb_2().child(menu).child(self.small(hint)))
    }
}

// AgentChat takes a pixel height. Lay it out in the current flex slot before
// painting, including on its very first frame and during pane resizes.
fn fit_log(log: AgentChat) -> impl IntoElement {
    canvas(
        move |bounds, w, cx| {
            let mut panel = log.height(bounds.size.height.into()).into_any_element();
            panel.prepaint_as_root(
                bounds.origin,
                bounds.size.map(AvailableSpace::Definite),
                w,
                cx,
            );
            panel
        },
        |_, mut panel, w, cx| panel.paint(w, cx),
    )
    .flex_1()
    .min_h_0()
    .w_full()
}

#[cfg(test)]
mod tests {
    use super::{Issue, Message, Uuid, delivery, json, status_action};

    #[test]
    fn finishing_a_review_names_the_run_on_screen() {
        let id = Uuid::new_v4();
        let run = Uuid::new_v4();
        let actor = json!({"id":id,"kind":"worker","name":"Juniper","department_id":id});
        let mut issue: Issue = serde_json::from_value(json!({
            "id":id,"department_id":id,"department_name":"Backend","number":1,"title":"Fix",
            "status":"in_review","opened_by":actor,"initiated_by":actor,"worker":actor,
            "latest_run":{"id":run,"actor":actor,"initiated_by":actor,"status":"succeeded","created_at":1}
        }))
        .unwrap();
        let done = |issue: &Issue| status_action(issue, "done");
        assert_eq!(
            done(&issue),
            json!({"action":"mark_done","issue_id":id,"reviewed_run_id":run})
        );
        assert_eq!(status_action(&issue, "open")["action"], "set_status");
        issue.latest_run = None;
        assert_eq!(
            done(&issue),
            json!({"action":"mark_done","issue_id":id,"reviewed_run_id":null})
        );
        issue.status = "open".into();
        assert_eq!(done(&issue)["action"], "set_status");
    }

    #[test]
    fn delivery_never_claims_more_than_the_server_said() {
        let words = |value| delivery(value).map(|(en, ko)| [en, ko]);
        assert_eq!(words("none"), None);
        assert_eq!(
            words("included"),
            Some(["Passed on with the next run", "다음 작업에 함께 전달됨"])
        );
        assert_eq!(
            words("missed"),
            Some([
                "Not delivered. Continue the work to pass it on.",
                "전달되지 않았습니다. 작업을 계속하면 함께 전달됩니다."
            ])
        );
        let page: Vec<Message> = serde_json::from_value(json!([{
            "id":Uuid::new_v4(),"body":"Add a test","created_at":1,"mentions":[],
            "actor":{"id":Uuid::new_v4(),"kind":"human","name":"Mina","department_id":null},
            "linked_issue_id":null,"delivery":"from_a_newer_server"
        }]))
        .unwrap();
        assert_eq!(
            words(&page[0].delivery),
            Some(["Delivery status unknown", "전달 상태를 알 수 없음"])
        );
        // An older server leaves these out.
        assert!(page[0].source_status.is_none() && page[0].source_worker_name.is_none());
    }

    #[test]
    fn notice_carries_its_own_outcome() {
        let notice: Message = serde_json::from_value(json!({
            "id":Uuid::new_v4(),"body":"","created_at":1,"mentions":[],
            "actor":{"id":Uuid::new_v4(),"kind":"system","name":"Akaito","department_id":null},
            "linked_issue_id":Uuid::new_v4(),"source_run_id":Uuid::new_v4(),
            "source_worker_name":"Juniper","source_status":"canceled","delivery":"none"
        }))
        .unwrap();
        assert_eq!(notice.source_worker_name.as_deref(), Some("Juniper"));
        assert_eq!(notice.source_status.as_deref(), Some("canceled"));
    }
}
