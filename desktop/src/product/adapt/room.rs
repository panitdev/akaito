use super::*;

impl Adapter<'_> {
    fn room_delivery(&self, m: &model::Message, target: Option<&Run>) -> Option<String> {
        Some(
            match m.delivery.as_str() {
                "delivered" | "included" => return None,
                "missed" => self.missed(),
                "none" => self.t("Saved without delivery", "기록만 됨"),
                _ if !target.is_some_and(|r| r.active() && r.status != "canceling") => {
                    self.t("Delivery unconfirmed", "전달 미확인")
                }
                "queued" => self.t("Queued for delivery", "전달 대기 중"),
                "steer" => self.t("Sending to the current turn", "현재 턴에 전달 중"),
                _ => self.t("Awaiting delivery confirmation", "전달 확인 대기 중"),
            }
            .into(),
        )
    }

    fn room_notices(&self, home: &Home, machine: Option<&str>) -> Vec<Notice> {
        let mut rows = self.notices(machine, home.thread.attempts.items.last());
        for notice in &mut rows {
            if home.department.coordinator_config.is_some() {
                match notice.id.as_str() {
                    "offline" => {
                        notice.text = self
                            .t(
                                "Machine offline. Workers can start when it reconnects.",
                                "머신이 오프라인입니다. 작업자는 다시 연결되면 시작할 수 있습니다.",
                            )
                            .into()
                    }
                    "revoked" => {
                        notice.text = self
                            .t(
                                "Machine access revoked. Workers can’t start.",
                                "머신 연결이 해제되어 작업자를 시작할 수 없습니다.",
                            )
                            .into()
                    }
                    _ => {}
                }
            } else if notice.id == "revoked" {
                notice.link = Some(Link {
                    label: self.t("Settings", "설정").into(),
                    href: self.href(format_args!("settings/{}", home.department.id)),
                    current: false,
                });
            }
        }
        if let Some(w) = &home.pending_wakeup {
            let name = self
                .index
                .machines
                .iter()
                .find(|m| m.id == w.daemon_id)
                .map_or(self.t("the machine", "머신"), |m| &m.name);
            rows.push(Notice {
                id: w.request_id.to_string(),
                text: if self.ko {
                    format!("{name} 연결이 돌아오면 이어서 해요.")
                } else {
                    format!("Will resume when {name} reconnects.")
                },
                action: Some(reply("cancel_wakeup", self.t("Cancel", "취소"), false)),
                link: None,
            });
        } else if let Some(w) = &home.last_wakeup
            && w.ended_at.is_some_and(|t| {
                t >= home
                    .thread
                    .messages
                    .items
                    .last()
                    .map_or(0, |m| m.created_at)
            })
        {
            let text = match w.outcome.as_deref() {
                Some("expired") => self.t(
                    "Wake-up expired before the machine reconnected.",
                    "머신 연결 대기 시간이 지났어요.",
                ),
                Some("revoked") => self.t(
                    "Wake-up canceled because machine access was revoked.",
                    "머신 연결이 해제되어 대기를 끝냈어요.",
                ),
                _ => return rows,
            };
            rows.push(Notice {
                id: w.request_id.to_string(),
                text: text.into(),
                ..Default::default()
            });
        }
        rows
    }

    pub fn adapt_room(&self, home: &Home, current: Option<Uuid>) -> RoomProps {
        self.room_page(home, current, 1, &[])
    }
    pub fn room_page(
        &self,
        home: &Home,
        current: Option<Uuid>,
        page: usize,
        calls: &[model::AgentCall],
    ) -> RoomProps {
        let d = &home.department;
        let coordinator = person(&d.coordinator);
        let machine = self.machine(d.repository.daemon_id);
        let suffix = match machine {
            Some("online") => self.t(" · on", " · 켜짐"),
            Some("offline") => self.t(" · off", " · 꺼짐"),
            Some("revoked") => self.t(" · revoked", " · 연결 해제"),
            _ => "",
        };
        let thread = &home.thread;
        let own: Vec<_> = self
            .index
            .issues
            .iter()
            .filter(|i| i.department_id == d.id)
            .collect();
        let issues: Vec<_> = own.iter().map(|i| self.item(i, true, current)).collect();
        let mut updates = vec![];
        let waiting = self.index.waiting_rows(Some(d.id), self.stale);
        let limit = page.max(1).saturating_mul(8);
        let mut older = earlier(
            thread,
            &["messages", "attempts", "activity"],
            false,
            self.ko,
        );
        let attempts = &thread.attempts.items;
        let active = attempts
            .iter()
            .find(|r| r.active() || r.status == "unknown");
        let current_run = active.or_else(|| attempts.last());
        older.extend(self.approval_page(thread, current_run));
        if waiting.len() > limit {
            older.push(Earlier {
                id: "reviews".into(),
                label: self.t("Load more results", "결과 더 불러오기").into(),
                on_load: true,
                busy: false,
            });
        }
        for row in waiting.into_iter().take(limit).map(|row| self.waiting(row)) {
            let (Some(mut issue), Some(from)) = (row.issue, row.from) else {
                continue;
            };
            if issue.department_id != d.id.to_string() {
                continue;
            }
            if row.id == issue.id
                && !matches!(
                    issue.status.as_str(),
                    "in_review" | "failed" | "interrupted" | "unknown" | "succeeded"
                )
            {
                continue;
            }
            issue.reference.href = self.href(format_args!("home/{}/issue/{}", d.id, issue.id));
            updates.push(Message {
                id: row.id,
                from,
                at: row.at,
                source: Some(issue.reference),
                body: row.says,
                code: row.code,
                feedback: row.feedback,
                replies: row.replies,
                problem: row.problem,
                ..Default::default()
            });
        }
        // Runs and messages page separately. Keep one card anchor even when
        // only the input or the recorded result is still visible.
        let mut fired: HashSet<_> = thread
            .activity
            .items
            .iter()
            .filter(|a| a.action == "wakeup_fired" && a.actor.kind == "system")
            .filter_map(|a| a.after.as_deref()?.parse::<Uuid>().ok())
            .collect();
        if let Some(w) = &home.last_wakeup
            && w.outcome.as_deref() == Some("fired")
            && let Some(id) = w.run_id
        {
            fired.insert(id);
        }
        let runs: HashMap<_, _> = attempts.iter().map(|r| (r.id, r)).collect();
        let mut origins: HashMap<_, _> = attempts
            .iter()
            .filter_map(|r| Some((r.origin_message_id?, r.id)))
            .collect();
        let mut replies = HashMap::new();
        for m in &thread.messages.items {
            if m.actor.kind == "coordinator"
                && let Some(id) = m.run_id
            {
                replies.insert(id, m.id);
            }
            origins.insert(
                m.id,
                m.run_id
                    .or(m.delivery_run_id)
                    .or_else(|| origins.get(&m.id).copied())
                    .unwrap_or(m.id),
            );
        }
        let mut cards: HashMap<Uuid, Vec<IssueItem>> = HashMap::new();
        for (i, item) in own.iter().zip(&issues).rev() {
            if let Some(key) = i
                .run_id
                .or_else(|| origins.get(&i.origin_message_id?).copied())
            {
                cards.entry(key).or_default().push(item.clone());
            }
        }
        let mut items = vec![];
        let turn = |items: &mut Vec<TimelineItem>,
                    key: Uuid,
                    run: Option<&Run>,
                    result: Option<&model::Message>,
                    cards: Option<Vec<IssueItem>>| {
            let at = run
                .map(|r| r.created_at)
                .or_else(|| result.map(|r| r.created_at))
                .unwrap_or_default();
            if fired.contains(&key) {
                items.push(TimelineItem::Event(Event {
                    kind: "started".into(),
                    id: format!("wake-{key}"),
                    at,
                    text: self
                        .t(
                            "The machine reconnected and work resumed.",
                            "머신이 다시 연결되어 작업을 이어가요.",
                        )
                        .into(),
                    ..Default::default()
                }));
            }
            let mut answers = if let Some(run) = run {
                self.run_items(run, None, result)
            } else {
                result.map(bubble).into_iter().collect()
            };
            if let Some(cards) = cards {
                let id = result.map_or(key, |m| m.id).to_string();
                if let Some(answer) = answers.iter_mut().find(|m| m.id == id) {
                    answer.issues = cards
                } else {
                    answers.push(Message {
                        id: key.to_string(),
                        at,
                        from: coordinator.clone(),
                        issues: cards,
                        ..Default::default()
                    })
                }
            }
            items.extend(answers.into_iter().map(message));
        };
        for run in attempts {
            if !replies.contains_key(&run.id) && !run.active() && run.status != "unknown" {
                turn(&mut items, run.id, Some(run), None, cards.remove(&run.id));
            }
        }
        for m in &thread.messages.items {
            let key = origins[&m.id];
            let target = runs.get(&key).copied();
            if m.kind == "notice" {
                let Some(id) = m.linked_issue_id else {
                    continue;
                };
                let issue = own.iter().find(|i| i.id == id);
                let source = issue
                    .and_then(|i| i.latest_run.as_ref())
                    .filter(|r| Some(r.id) == m.source_run_id);
                if source.is_some()
                    && let Some(index) = updates.iter().position(|u| u.id == id.to_string())
                {
                    items.push(message(updates.remove(index)));
                    continue;
                }
                let status = m
                    .source_status
                    .as_deref()
                    .or_else(|| source.map(|r| r.status.as_str()));
                let worker = m
                    .source_worker_name
                    .as_deref()
                    .or_else(|| source.map(|r| r.actor.name.as_str()));
                let label = status.map_or(self.t("Issue updated", "이슈 업데이트"), |s| {
                    status_label(run_state(s), self.ko)
                });
                let text =
                    worker.map_or_else(|| label.to_owned(), |name| format!("{name} · {label}"));
                if let Some(issue) = issue {
                    items.push(TimelineItem::Event(Event {
                        id: m.id.to_string(),
                        kind: "other".into(),
                        at: m.created_at,
                        by: Some(person(&m.actor)),
                        text,
                        issue: Some(self.item(issue, true, current).reference),
                        status: None,
                    }));
                } else {
                    items.push(message(Message {
                        body: vec![TextPart::Text(text)],
                        link: Some(Link {
                            href: self.issue_href(d.id, id, true),
                            label: self.t("Open issue", "이슈 열기").into(),
                            current: false,
                        }),
                        ..bubble(m)
                    }));
                }
            } else if m.actor.kind == "human" {
                let mut item = bubble(m);
                if !m.addressed_to.is_empty() {
                    self.addressed_to(&mut item, &m.addressed_to);
                } else {
                    if m.delivery_run_id.is_some() {
                        // A paged-out home run still belongs to the coordinator.
                        item.to
                            .push(target.map_or_else(|| coordinator.clone(), |r| person(&r.actor)));
                    }
                    item.delivery = self.room_delivery(m, target);
                }
                if target.is_none() && !replies.contains_key(&key) {
                    item.issues = cards.remove(&key).unwrap_or_default()
                }
                if !self.index.issues_partial
                    && !self.stale
                    && !own
                        .iter()
                        .any(|i| i.origin_message_id == Some(m.id) || i.run_id == Some(key))
                {
                    item.replies.push(reply(
                        "create_issue",
                        self.t("Make an issue", "이슈 만들기"),
                        false,
                    ));
                }
                items.push(message(item));
            } else {
                let last = replies.get(&key) == Some(&m.id);
                let run = target.filter(|_| last);
                let linked = if last { cards.remove(&key) } else { None };
                if run.is_some() || !m.body.is_empty() || linked.is_some() {
                    turn(
                        &mut items,
                        if last { key } else { m.id },
                        run,
                        Some(m),
                        linked,
                    );
                }
            }
        }
        for run in attempts {
            if !replies.contains_key(&run.id) && (run.active() || run.status == "unknown") {
                turn(&mut items, run.id, Some(run), None, cards.remove(&run.id));
            }
        }
        updates.sort_by_key(|u| u.at);
        items.extend(updates.into_iter().map(message));
        let mut live = self.live_text(active).or_else(|| {
            issues
                .iter()
                .find(|i| i.status == "running")
                .map(|i| i.state.clone())
        });
        let mut problem = None;
        if let Some(run) = current_run {
            match self.verify_run(run, None, Some(d.coordinator.id)) {
                Ok(Some(status)) => live = Some(status_label(status, self.ko).into()),
                Err(reason) => {
                    problem = Some(reason);
                    for entry in &mut items {
                        if let TimelineItem::Message(m) = entry
                            && m.source.is_none()
                            && m.replies.iter().any(|r| r.id == "deny")
                        {
                            m.replies.clear();
                        }
                    }
                }
                Ok(None) => {}
            }
        }
        let composer = self.room_composer(home, "").0;
        RoomProps {
            name: d.name.clone(),
            coordinator: Some(coordinator),
            members: composer.recipients.clone(),
            composer,
            place: format!("{}{suffix}", d.repository.daemon_name),
            settings_href: self.href(format_args!("settings/{}", d.id)),
            back_href: self.href("open"),
            items: self.room_timeline(items, calls, d.id),
            live,
            issues,
            issues_partial: self.index.issues_partial,
            on_new: true,
            load: Load {
                problem,
                notices: self.room_notices(home, machine),
                earlier: older,
                on_retry: true,
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

#[test]
fn delivery_never_claims_more_than_the_server_said() {
    use serde_json::json;
    let id = Uuid::new_v4();
    let actor = json!({"id":Uuid::new_v4(),"kind":"human","name":"Mina","department_id":null});
    let mut page: Vec<model::Message> = serde_json::from_value(json!([{
        "id":id,"body":"Add a test","created_at":1,"mentions":[],
        "actor":actor, "linked_issue_id":null,"delivery":"from_a_newer_server"
    }]))
    .unwrap();
    let run: Run = serde_json::from_value(json!({
        "id":Uuid::new_v4(),"actor":actor,"initiated_by":actor,"status":"running","created_at":1
    }))
    .unwrap();
    let message = &mut page[0];
    assert!(message.source_status.is_none() && message.source_worker_name.is_none());
    let labels = |m: &model::Message, target: Option<&Run>| {
        [false, true].map(|ko| {
            Adapter {
                workspace: id,
                index: &Index::default(),
                progress: &HashMap::new(),
                details: &HashMap::new(),
                homes: &HashMap::new(),
                receipts: &HashMap::new(),
                now: 1,
                ko,
                stale: false,
            }
            .room_delivery(m, target)
        })
    };
    let expected = |en: &str, ko: &str| [Some(en.to_owned()), Some(ko.to_owned())];
    assert_eq!(
        labels(message, None),
        expected("Delivery unconfirmed", "전달 미확인")
    );
    assert_eq!(
        labels(message, Some(&run)),
        expected("Awaiting delivery confirmation", "전달 확인 대기 중")
    );
    for (status, en, ko) in [
        ("none", "Saved without delivery", "기록만 됨"),
        ("queued", "Queued for delivery", "전달 대기 중"),
        ("steer", "Sending to the current turn", "현재 턴에 전달 중"),
        (
            "prompt",
            "Awaiting delivery confirmation",
            "전달 확인 대기 중",
        ),
        (
            "missed",
            "Not delivered. Continue the work to pass it on.",
            "전달되지 않았습니다. 작업을 계속하면 함께 전달됩니다.",
        ),
    ] {
        message.delivery = status.into();
        assert_eq!(labels(message, Some(&run)), expected(en, ko));
    }
    for status in ["delivered", "included"] {
        message.delivery = status.into();
        assert_eq!(labels(message, Some(&run)), [None, None]);
    }
}
