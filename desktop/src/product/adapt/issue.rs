use super::*;
use model::Activity;

enum Row<'a> {
    Entry(&'a model::Message, Option<&'a Run>),
    Attempt(&'a Run, Option<&'a model::Message>),
    Change(&'a Activity, Option<&'a Actor>, bool, bool),
}
fn related(a: &Activity, b: &Activity) -> bool {
    a.actor.id == b.actor.id && a.run_id == b.run_id && a.created_at == b.created_at
}
fn parse_id(id: Option<&str>) -> Option<Uuid> {
    id?.parse().ok()
}

// Activity is the authoritative insertion order. Messages and attempts that
// predate its retained window keep their own order, even across clock jumps.
fn timeline(detail: &Detail) -> Vec<Row<'_>> {
    let thread = &detail.thread;
    let issue = &detail.issue;
    let mut ordered: Vec<_> = thread.attempts.items.iter().collect();
    if let Some(last) = &issue.latest_run {
        if let Some(r) = ordered.iter_mut().find(|r| r.id == last.id) {
            *r = last
        } else {
            ordered.push(last)
        }
    }
    let targets: HashMap<_, _> = ordered.iter().map(|&r| (r.id, r)).collect();
    let mut runs = targets.clone();
    let mut names: HashMap<_, _> = thread
        .attempts
        .items
        .iter()
        .map(|r| (r.actor.id, &r.actor))
        .collect();
    if let Some(worker) = &issue.worker {
        names.insert(worker.id, worker);
    }
    for a in &thread.activity.items {
        if a.actor.kind == "worker" {
            names.insert(a.actor.id, &a.actor);
        }
    }
    let mut results = HashMap::new();
    let mut messages = HashMap::new();
    for m in &thread.messages.items {
        if m.actor.kind == "worker" {
            names.insert(m.actor.id, &m.actor);
        }
        messages.insert(m.id, m);
        if m.kind == "result"
            && let Some(id) = m.run_id
            && targets.get(&id).is_none_or(|r| r.actor.id == m.actor.id)
        {
            results.insert(id, m);
        }
    }
    let rows = &thread.activity.items;
    let mut anchored = vec![];
    for (n, a) in rows.iter().enumerate() {
        let previous = n
            .checked_sub(1)
            .and_then(|i| rows.get(i))
            .filter(|p| related(a, p));
        let next = rows.get(n + 1);
        let after = parse_id(a.after.as_deref());
        let row = match a.action.as_str() {
            "message_posted" => {
                let Some(m) = after.and_then(|id| messages.remove(&id)) else {
                    continue;
                };
                Row::Entry(
                    m,
                    m.delivery_run_id.and_then(|id| targets.get(&id).copied()),
                )
            }
            "run_finished" => {
                let Some(id) = a.run_id else { continue };
                let result = results.get(&id).copied();
                if let Some(m) = result {
                    messages.remove(&m.id);
                }
                if let Some(r) = runs.remove(&id) {
                    Row::Attempt(r, result)
                } else if let Some(m) = result {
                    Row::Entry(
                        m,
                        m.delivery_run_id.and_then(|id| targets.get(&id).copied()),
                    )
                } else {
                    continue;
                }
            }
            "title_changed"
                if next.is_some_and(|n| n.action == a.action && n.actor.id == a.actor.id) =>
            {
                continue;
            }
            "title_changed" | "body_changed" | "priority_changed" | "label_added"
            | "label_removed" | "relation_added" | "relation_removed" | "issue_opened"
            | "machine_revoked" => Row::Change(a, None, false, false),
            "worker_assigned"
                if next.is_none_or(|n| n.action != "run_queued" || !related(a, n)) =>
            {
                Row::Change(
                    a,
                    after.and_then(|id| names.get(&id).copied()),
                    false,
                    false,
                )
            }
            "worker_retired" => Row::Change(
                a,
                parse_id(a.before.as_deref()).and_then(|id| names.get(&id).copied()),
                false,
                false,
            ),
            "run_queued" => {
                let run = after.and_then(|id| runs.get(&id));
                let assigned = previous.filter(|p| p.action == "worker_assigned");
                let worker = run
                    .map(|r| &r.actor)
                    .or_else(|| names.get(&parse_id(assigned?.after.as_deref())?).copied());
                Row::Change(
                    a,
                    worker,
                    assigned.is_some(),
                    run.is_none_or(|r| r.status != "running" && r.started_at.is_none()),
                )
            }
            "status_changed" => {
                if !matches!(
                    a.after.as_deref(),
                    Some("open" | "in_progress" | "in_review" | "done" | "canceled")
                ) || (a.after.as_deref() == Some("in_progress")
                    && previous.is_some_and(|p| p.action == "run_queued"))
                {
                    continue;
                }
                Row::Change(a, None, false, false)
            }
            "run_stopping" => Row::Change(
                a,
                after.and_then(|id| runs.get(&id).map(|r| &r.actor)),
                false,
                false,
            ),
            _ => continue,
        };
        anchored.push(row);
    }
    let remaining: Vec<_> = thread
        .messages
        .items
        .iter()
        .filter(|m| messages.contains_key(&m.id))
        .collect();
    let mut cursor = 0;
    let mut all = vec![];
    for r in ordered {
        if !runs.contains_key(&r.id) || r.ended_at.is_none() {
            continue;
        }
        let result = results.get(&r.id).copied();
        if let Some(index) =
            result.and_then(|m| remaining[cursor..].iter().position(|e| e.id == m.id))
        {
            all.extend(remaining[cursor..cursor + index].iter().map(|m| {
                Row::Entry(
                    m,
                    m.delivery_run_id.and_then(|id| targets.get(&id).copied()),
                )
            }));
            cursor += index + 1;
        }
        all.push(Row::Attempt(r, result))
    }
    all.extend(remaining[cursor..].iter().map(|m| {
        Row::Entry(
            m,
            m.delivery_run_id.and_then(|id| targets.get(&id).copied()),
        )
    }));
    all.extend(anchored);
    if let Some(r) = &issue.latest_run
        && r.ended_at.is_none()
    {
        all.push(Row::Attempt(r, results.get(&r.id).copied()))
    }
    all
}
impl Adapter<'_> {
    fn event(&self, a: &Activity, worker: Option<&Actor>, assigned: bool, queued: bool) -> Event {
        let ko = self.ko;
        let actor = &a.actor;
        let who = &actor.name;
        let mut status = None;
        let name = worker.map_or(self.t("a worker", "작업자"), |w| &w.name);
        let before = a.before.as_deref().unwrap_or_default();
        let after = a.after.as_deref().unwrap_or_default();
        let (kind, change) = match a.action.as_str() {
            "title_changed" => (
                "edited",
                if ko {
                    format!("{who}님이 제목을 바꿨어요 · {after}")
                } else {
                    format!("{who} changed the title to “{after}”")
                },
            ),
            "body_changed" => (
                "edited",
                if ko {
                    format!("{who}님이 설명을 수정했어요")
                } else {
                    format!("{who} edited the description")
                },
            ),
            "priority_changed" => {
                let priority = priority_label(after, ko);
                (
                    "priority",
                    if ko {
                        format!("{who}님이 우선순위를 {priority}으로 바꿨어요")
                    } else {
                        format!("{who} changed priority to {priority}")
                    },
                )
            }
            "label_added" => (
                "label",
                if ko {
                    format!("{who}님이 ‘{after}’ 라벨을 추가했어요")
                } else {
                    format!("{who} added the “{after}” label")
                },
            ),
            "label_removed" => (
                "label",
                if ko {
                    format!("{who}님이 ‘{before}’ 라벨을 뺐어요")
                } else {
                    format!("{who} removed the “{before}” label")
                },
            ),
            "relation_added" => (
                "relation",
                if ko {
                    format!("{who}님이 관련 이슈를 추가했어요 · {after}")
                } else {
                    format!("{who} linked {after}")
                },
            ),
            "relation_removed" => (
                "relation",
                if ko {
                    format!("{who}님이 관련 이슈를 뺐어요 · {before}")
                } else {
                    format!("{who} unlinked {before}")
                },
            ),
            "issue_opened" => (
                "created",
                if ko {
                    format!("{who}님이 이슈를 만들었어요")
                } else {
                    format!("{who} created this issue")
                },
            ),
            "worker_assigned" => (
                "worker",
                if ko {
                    format!("{who}님이 {name}님을 배정했어요")
                } else {
                    format!("{who} assigned {name}")
                },
            ),
            "worker_retired" => {
                let name = worker.map_or(self.t("the previous worker", "이전 작업자"), |w| {
                    &w.name
                });
                (
                    "worker",
                    if ko {
                        format!("{who}님이 {name}의 배정을 종료했어요")
                    } else {
                        format!("{who} retired {name}")
                    },
                )
            }
            "run_queued" if assigned => (
                "started",
                if ko {
                    format!(
                        "{who}님이 {name}님에게 맡기고 {}",
                        if queued {
                            "대기열에 추가했어요"
                        } else {
                            "시작했어요"
                        }
                    )
                } else {
                    format!(
                        "{who} {} this with {name}",
                        if queued { "queued" } else { "started" }
                    )
                },
            ),
            "run_queued" => (
                "started",
                if ko {
                    format!("{who}님이 {name}님에게 작업을 요청했어요")
                } else {
                    format!("{who} requested a run by {name}")
                },
            ),
            "status_changed" => {
                status = a.after.clone();
                let label = status_label(status.as_deref().unwrap_or_default(), ko);
                (
                    "status",
                    if ko {
                        format!(
                            "{who}님이 상태를 {label}{} 바꿨어요",
                            if status.as_deref() == Some("done") {
                                "로"
                            } else {
                                "으로"
                            }
                        )
                    } else {
                        format!("{who} moved this to {label}")
                    },
                )
            }
            "run_stopping" => (
                "stopped",
                match (ko, worker) {
                    (true, Some(_)) => format!("{who}님이 {name}님의 작업 중지를 요청했어요"),
                    (true, None) => format!("{who}님이 작업 중지를 요청했어요"),
                    (false, Some(_)) => format!("{who} requested a stop for {name}"),
                    (false, None) => format!("{who} requested a stop"),
                },
            ),
            _ => (
                "other",
                if ko {
                    format!("{who}님이 머신 연결을 해제했어요")
                } else {
                    format!("{who} revoked machine access")
                },
            ),
        };
        let role = match actor.kind.as_str() {
            "human" => self.t("human", "사용자"),
            "coordinator" => self.t("coordinator", "코디네이터"),
            "worker" => self.t("worker", "작업자"),
            _ => self.t("system", "시스템"),
        };
        let mut text = format!("{role} · {change}");
        if actor.id != a.initiated_by.id {
            text.push_str(self.t(" · for ", " · 요청자 "));
            text.push_str(&a.initiated_by.name);
        }
        Event {
            id: a.id.to_string(),
            at: a.created_at,
            by: Some(person(actor)),
            kind: kind.into(),
            text,
            status,
            issue: None,
        }
    }
    fn issue_delivery(&self, m: &model::Message, run: Option<&Run>) -> Option<String> {
        let target = run.filter(|r| {
            Some(r.id) == m.delivery_run_id
                && r.ended_at.is_none()
                && !matches!(r.status.as_str(), "unknown" | "canceling")
        });
        Some(
            match m.delivery.as_str() {
                "delivered" | "included" => return None,
                "missed" => self.missed(),
                "none" => self.t("Comment only", "댓글로만 저장됨"),
                _ if target.is_none() => self.t("Delivery unconfirmed", "전달 여부 미확인"),
                "steer" => self.t("Sending now · unconfirmed", "지금 전달 중 · 미확인"),
                "prompt" => self.t("Prompt · unconfirmed", "요청 · 전달 미확인"),
                "queued"
                    if target
                        .and_then(|r| self.progress.get(&r.id))
                        .and_then(|p| p.can_steer)
                        == Some(false) =>
                {
                    self.t("Queued for the next turn", "다음 턴에 전달 대기 중")
                }
                _ => self.t("Queued for delivery", "전달 대기 중"),
            }
            .into(),
        )
    }
    fn actions(&self, issue: &Issue, revoked: bool) -> Vec<Reply> {
        if let Some(run) = &issue.latest_run {
            if run.status == "unknown" {
                return vec![];
            }
            if run.active() {
                let disabled = run.status == "canceling";
                let mut action = reply(
                    "stop",
                    if disabled {
                        status_label("canceling", self.ko)
                    } else {
                        self.t("Stop", "중지")
                    },
                    false,
                );
                action.disabled = disabled;
                return vec![action];
            }
        }
        if matches!(issue.status.as_str(), "done" | "canceled") {
            return vec![reply("reopen", self.t("Reopen", "다시 열기"), false)];
        }
        let mut actions = vec![];
        if issue.status == "in_review" {
            actions.push(self.mark_done())
        }
        if !revoked {
            actions.push(reply(
                "start",
                if issue.worker.is_some() {
                    self.t("Continue", "이어서 하기")
                } else {
                    self.t("Start", "시작")
                },
                false,
            ));
            if let Some(worker) = &issue.worker {
                let name = &worker.name;
                let mut action = reply("start_fresh", self.t("Start fresh", "새로 시작"), false);
                action.confirm = Some(Confirm {
                    title: self.t("Start fresh?", "새로 시작할까요?").into(),
                    body: if self.ko {
                        format!(
                            "{name}님의 배정을 종료하고 새 작업자를 배정합니다. 기존 작업 트리는 유지합니다."
                        )
                    } else {
                        format!(
                            "This retires {name} and assigns a new worker. The existing worktree stays in place."
                        )
                    },
                    problem: None,
                });
                actions.push(action);
            }
        }
        actions
    }
    fn related_item(&self, source: &Issue, other: &Issue) -> IssueItem {
        let mut item = self.item(other, false, None);
        // Numbers are local to a room. Show which room a cross-room match belongs to.
        if source.department_id != other.department_id {
            item.state = format!("{} · {}", item.department_name, item.state);
        }
        item
    }
    pub fn issue_candidates(
        &self,
        detail: &Detail,
        items: &[Issue],
        partial: bool,
    ) -> (Vec<IssueItem>, bool) {
        let linked = detail.related.as_deref().unwrap_or_default();
        let mut available = items.iter().filter(|other| {
            other.id != detail.issue.id && !linked.iter().any(|i| i.id == other.id)
        });
        let found = available
            .by_ref()
            .take(50)
            .map(|other| self.related_item(&detail.issue, other))
            .collect();
        (found, partial || available.next().is_some())
    }
    pub fn adapt_issue(&self, detail: &Detail, log: bool) -> (IssuePageProps, QuickIssueProps) {
        self.issue_from(detail, log, None)
    }
    pub(super) fn issue_from(
        &self,
        detail: &Detail,
        log: bool,
        from: Option<String>,
    ) -> (IssuePageProps, QuickIssueProps) {
        let issue = &detail.issue;
        let run = issue.latest_run.as_ref();
        let machine = self.machine(detail.repository.daemon_id);
        let revoked = machine == Some("revoked");
        let item = self.item(issue, false, None);
        let mut page = IssuePageProps {
            issue: item.clone(),
            tab: if log { "log" } else { "activity" }.into(),
            title: Field {
                value: issue.title.clone(),
                ..Default::default()
            },
            description: Field {
                value: detail.body.clone(),
                ..Default::default()
            },
            properties: Properties {
                status: Field {
                    value: issue.status.clone(),
                    ..Default::default()
                },
                priority: Some(Field {
                    value: issue.priority.as_deref().unwrap_or("none").into(),
                    ..Default::default()
                }),
                labels: Some(Labels {
                    field: Field {
                        value: detail.labels.clone().unwrap_or_default(),
                        ..Default::default()
                    },
                    known: detail.known_labels.clone().unwrap_or_default(),
                }),
                related: Some(Related {
                    items: detail
                        .related
                        .iter()
                        .flatten()
                        .map(|other| self.related_item(issue, other))
                        .collect(),
                    ..Default::default()
                }),
                worker: item.worker.clone(),
                room: RoomLink {
                    name: item.department_name.clone(),
                    href: self.href(format_args!("home/{}", issue.department_id)),
                },
                ..Default::default()
            },
            activity_href: item.href.clone(),
            log_href: format!("{}/log", item.href),
            actions: self.actions(issue, revoked),
            ..Default::default()
        };
        page.close_href = from.unwrap_or_else(|| page.properties.room.href.clone());
        for (label, value) in [
            (
                self.t("Repository", "저장소"),
                Some(&detail.repository.name),
            ),
            (
                self.t("Branch", "브랜치"),
                detail.branch.as_ref().filter(|s| !s.is_empty()),
            ),
            (
                self.t("Machine", "머신"),
                Some(&detail.repository.daemon_name),
            ),
        ] {
            if let Some(value) = value {
                page.properties.facts.push(Fact {
                    label: label.into(),
                    value: value.clone(),
                });
            }
        }
        for row in timeline(detail) {
            match row {
                Row::Change(a, worker, assigned, queued) => {
                    let change = self.event(a, worker, assigned, queued);
                    let in_log = matches!(
                        a.action.as_str(),
                        "run_queued" | "run_stopping" | "machine_revoked"
                    );
                    if in_log {
                        page.log.items.push(TimelineItem::Event(change.clone()))
                    }
                    if assigned || !in_log {
                        page.activity.items.push(TimelineItem::Event(change))
                    }
                }
                Row::Attempt(attempt, result) => {
                    let mut entries = self.run_items(attempt, Some(issue.id), result);
                    if let Some(result) = result
                        && run.is_some_and(|r| r.id == attempt.id)
                        && issue
                            .worker
                            .as_ref()
                            .is_some_and(|w| w.id == attempt.actor.id)
                        && item.group == "needs_you"
                        && let Some(m) = entries.iter_mut().find(|m| m.id == result.id.to_string())
                    {
                        m.replies = self.replies(&item, revoked);
                    }
                    page.log.items.extend(entries.into_iter().map(message))
                }
                Row::Entry(m, target) => {
                    let mut entry = bubble(m);
                    if !m.addressed_to.is_empty() {
                        self.addressed_to(&mut entry, &m.addressed_to)
                    } else if m.actor.kind == "human" {
                        for part in &entry.body {
                            if let TextPart::Mention { mention } = part
                                && mention.kind != "department"
                                && !entry.to.iter().any(|p| p.id == mention.id)
                            {
                                entry.to.push(mention.clone())
                            }
                        }
                        if entry.to.is_empty()
                            && let Some(r) = target
                        {
                            entry.to.push(person(&r.actor))
                        }
                        entry.delivery = self.issue_delivery(m, run);
                    }
                    if m.stream.as_deref() == Some("comments") && m.kind == "comment" {
                        page.comments += 1;
                        page.activity.items.push(message(entry))
                    } else {
                        page.log.items.push(message(entry))
                    }
                }
            }
        }
        page.log.live = self.live_text(run);
        page.log.load.notices = self.notices(machine, run);
        let mut people: Vec<_> = item.worker.iter().cloned().collect();
        if let Some(d) = self.department(issue.department_id) {
            people.push(person(&d.coordinator))
        }
        let quick = QuickIssueProps {
            load: page.log.load.clone(),
            issue: item,
            people,
            items: page.log.items.clone(),
            live: page.log.live.clone(),
            actions: page.actions.clone(),
            detail_href: page.activity_href.clone(),
            close_href: page.close_href.clone(),
            ..Default::default()
        };
        (page, quick)
    }
    pub fn issue_panes(
        &self,
        detail: &Detail,
        comments: Option<&Detail>,
        log: bool,
    ) -> crate::Result<(IssuePageProps, QuickIssueProps)> {
        let merged = comments.map(|c| detail.with_comments(c)).transpose()?;
        let (mut page, mut quick) = self.adapt_issue(merged.as_ref().unwrap_or(detail), log);
        let thread = &detail.thread;
        if let Some(run) = &detail.issue.latest_run {
            match self.verify_run(
                run,
                Some(detail.issue.id),
                detail.issue.worker.as_ref().map(|w| w.id),
            ) {
                Ok(Some(status)) => {
                    page.issue.status = status.into();
                    page.issue.state = status_label(status, self.ko).into();
                    page.log.live = Some(page.issue.state.clone());
                    quick.live = page.log.live.clone();
                    quick.issue = page.issue.clone();
                }
                Err(problem) => {
                    page.log.load.problem = Some(problem.clone());
                    page.activity.load.problem = Some(problem);
                }
                Ok(None) => {}
            }
        }
        // Issue actions belong only in the header/side column. Inline replies
        // are reserved for verified approval requests.
        for entry in &mut page.log.items {
            if let TimelineItem::Message(m) = entry {
                m.replies.retain(|r| {
                    page.log.load.problem.is_none()
                        && matches!(r.id.as_str(), "allow_once" | "deny")
                })
            }
        }
        page.log.load.earlier = earlier(
            thread,
            &["messages", "attempts", "activity"],
            false,
            self.ko,
        );
        page.log
            .load
            .earlier
            .extend(self.approval_page(thread, detail.issue.latest_run.as_ref()));
        if let Some(data) = comments {
            page.activity.load.earlier = earlier(&data.thread, &["messages"], true, self.ko)
        }
        page.activity.load.earlier.extend(earlier(
            thread,
            &["attempts", "activity"],
            false,
            self.ko,
        ));
        page.activity.load.notices = page.log.load.notices.clone();
        if detail
            .issue
            .latest_run
            .as_ref()
            .is_some_and(|r| matches!(r.status.as_str(), "unknown" | "canceling"))
        {
            page.activity.load.notices.push(Notice {
                id: "run".into(),
                text: page.issue.state.clone(),
                ..Default::default()
            });
        }
        if let Some(worker) = &detail.issue.worker
            && let Some(action) = page.actions.iter_mut().find(|r| r.id == "start_fresh")
        {
            action.id = format!("start_fresh/{}", worker.id);
        }
        quick.actions = page.actions.clone();
        page.properties.status.on_change = true;
        let editable = !matches!(detail.issue.status.as_str(), "done" | "canceled");
        page.title.on_change = editable;
        page.description.on_change = editable;
        if let Some(priority) = &mut page.properties.priority {
            priority.on_change = editable;
        }
        if let Some(labels) = &mut page.properties.labels {
            labels.field.on_change = editable;
        }
        if let Some(related) = &mut page.properties.related {
            related.on_add = editable;
            related.on_remove = editable;
        }
        page.log.on_run_details =
            !thread.attempts.items.is_empty() || detail.issue.latest_run.is_some();
        page.log.composer = self
            .issue_composer(&detail.issue, Stream::Log, "", false, None)
            .0;
        page.activity.composer = self
            .issue_composer(&detail.issue, Stream::Comments, "", false, None)
            .0;
        page.log.load.on_retry = true;
        page.activity.load.on_retry = true;
        quick.items = page.log.items.clone();
        quick.load = page.log.load.clone();
        quick.composer = page.log.composer.clone();
        Ok((page, quick))
    }
}
