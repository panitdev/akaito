use super::*;
#[cfg(test)]
use crate::product::live::status_action;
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
        view
    }
    pub(super) fn run_details(&self, cx: &Cx) -> Div {
        let mut list = scroll("run-list").p(px(16.)).gap(px(16.));
        if let Some(d) = self
            .view
            .route
            .issue
            .and_then(|id| self.view.data.details.get(&id))
        {
            let attempts = &d.thread.attempts.items;
            let latest = d
                .issue
                .latest_run
                .iter()
                .filter(|latest| !attempts.iter().any(|r| r.id == latest.id));
            for run in latest.chain(attempts.iter().rev()) {
                list = list.child(
                    div()
                        .id(SharedString::from(run.id.to_string()))
                        .child(self.run(run, true, cx)),
                );
            }
        }
        col()
            .absolute()
            .inset_0()
            .occlude()
            .bg(self.c().bg)
            .child(
                self.bar()
                    .child(title(self.tr("Run details", "실행 세부 정보")))
                    .child(space())
                    .child(self.button(self.tr("Close", "닫기"), cx, |app, _, _| {
                        app.view.product.details = false
                    })),
            )
            .child(list)
    }
}
#[cfg(test)]
mod tests {
    use super::{Issue, Message, Uuid, json, status_action};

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
