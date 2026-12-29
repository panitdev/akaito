use super::*;

impl Adapter<'_> {
    pub(super) fn mark_done(&self) -> Reply {
        reply("mark_done", self.t("Mark done", "마무리하기"), true)
    }
    pub(super) fn replies(&self, item: &IssueItem, revoked: bool) -> Vec<Reply> {
        let mut buttons = vec![];
        if item.status == "in_review" {
            buttons.push(self.mark_done())
        } else if item.worker.is_some()
            && !revoked
            && matches!(item.status.as_str(), "failed" | "interrupted")
        {
            buttons.push(reply("continue", self.t("Continue", "이어서 하기"), true))
        }
        buttons.push(reply("open", self.t("Open issue", "이슈 열기"), false));
        buttons
    }
    fn feedback(&self, a: &Approval, pending: bool) -> String {
        let ms = a.expires_at.saturating_sub(self.now);
        if pending {
            let (unit, en, ko) = if ms >= 60_000 {
                (60_000, "min", "분")
            } else {
                (1_000, "sec", "초")
            };
            let n = (ms - 1) / unit + 1;
            return if self.ko {
                format!("{n}{ko} 후 자동 거부")
            } else {
                format!("Denied automatically in {n} {en}")
            };
        }
        let choice = match a.decision.as_deref() {
            Some("allow_once") => self.t("You allowed this once.", "한 번 허용하셨습니다."),
            Some("deny") => self.t("You denied this request.", "거부하셨습니다."),
            Some("expired") => self.t(
                "The request expired and was denied automatically.",
                "요청이 만료되어 자동으로 거부되었습니다.",
            ),
            Some("canceled") => self.t("The request was canceled.", "요청이 취소되었습니다."),
            None if ms <= 0 => {
                return self
                    .t(
                        "The approval deadline passed. Check the recorded decision.",
                        "승인 기한이 지났습니다. 기록된 결정을 확인해 주세요.",
                    )
                    .into();
            }
            _ => {
                return self
                    .t(
                        "This request isn’t available for a decision.",
                        "현재 이 요청에 응답할 수 없습니다.",
                    )
                    .into();
            }
        };
        let result = if a.withdrawn_at.is_some() {
            let withdrawn = self.t(
                "The runtime withdrew the request.",
                "런타임에서 요청을 철회했습니다.",
            );
            if a.decision.as_deref() == Some("canceled") {
                return withdrawn.into();
            }
            withdrawn
        } else if a.responded_at.is_none() {
            self.t(
                "No response from the machine yet.",
                "머신의 응답이 아직 없습니다.",
            )
        } else {
            match a.allowed {
                None => self.t(
                    "The machine responded without reporting the outcome.",
                    "머신이 응답했지만 결과는 알 수 없습니다.",
                ),
                Some(true) => self.t("The machine allowed it.", "머신에서 허용했습니다."),
                Some(false) => self.t("The machine denied it.", "머신에서 거부했습니다."),
            }
        };
        format!("{choice} {result}")
    }
    fn approval(&self, a: &Approval, run: &Run) -> Waiting {
        let pending = a.decision.is_none()
            && a.awaiting_response()
            && a.expires_at > self.now
            && run.status == "waiting_approval"
            && run.ended_at.is_none();
        let command = a.kind == "command";
        let mut replies = vec![];
        if pending {
            replies.push(reply(
                "allow_once",
                self.t("Allow once", "이번만 허용"),
                true,
            ));
            replies.push(reply("deny", self.t("Deny", "거절"), false));
            for b in &mut replies {
                b.disabled = self.stale;
            }
        }
        Waiting {
            id: a.id.to_string(),
            from: Some(person(&run.actor)),
            at: a.created_at,
            says: vec![TextPart::Text(if command {
                self.t("May I run this command?", "이 명령을 실행해도 될까요?")
                    .into()
            } else {
                a.summary.clone()
            })],
            code: command.then(|| a.summary.clone()),
            feedback: Some(self.feedback(a, pending)),
            replies,
            ..Default::default()
        }
    }
    fn receipt<'a>(&'a self, a: &'a Approval, run: &Run) -> &'a Approval {
        self.receipts
            .get(&a.id)
            .filter(|r| r.matches_run(run, a.issue_id) && r.decision.is_some())
            .unwrap_or(a)
    }
    pub(super) fn verify_run(
        &self,
        run: &Run,
        issue: Option<Uuid>,
        expected: Option<Uuid>,
    ) -> Result<Option<&'static str>, String> {
        let requests = self
            .progress
            .get(&run.id)
            .map_or(&[][..], |p| p.approvals.as_slice());
        if (run.status == "waiting_approval" && Some(run.actor.id) != expected)
            || requests.iter().any(|a| {
                !a.matches_run(run, issue)
                    || self.index.approvals.iter().any(|b| {
                        a.id == b.id
                            && (!b.matches_run(run, issue)
                                || a.summary != b.summary
                                || a.kind != b.kind
                                || a.expires_at != b.expires_at)
                    })
            })
        {
            return Err(self
                .t(
                    "Couldn’t verify an approval request for this run.",
                    "이 실행의 승인 요청을 확인할 수 없습니다.",
                )
                .into());
        }
        if run.status != "waiting_approval" {
            return Ok(None);
        }
        let mut closed = HashSet::new();
        let mut waiting = false;
        for a in requests {
            let a = if a.decision.is_some() {
                a
            } else {
                self.receipt(a, run)
            };
            if a.decision.is_none() && a.expires_at > self.now {
                return Ok(Some("waiting_approval"));
            }
            closed.insert(a.id);
            waiting |= a.awaiting_response();
        }
        let mut open = self
            .index
            .approvals
            .iter()
            .filter(|a| a.run_id == run.id && !closed.contains(&a.id));
        if !self.stale
            && open
                .clone()
                .any(|a| a.matches_run(run, issue) && a.expires_at > self.now)
        {
            return Ok(Some("waiting_approval"));
        }
        if waiting || (!self.stale && !self.index.approvals_partial && open.next().is_none()) {
            Ok(Some("waiting_machine"))
        } else {
            Ok(Some("waiting_approval"))
        }
    }
    fn waiting_request(&self, a: &Approval) -> Waiting {
        let d = a.department_id;
        let snapshot = a
            .issue_id
            .and_then(|id| self.details.get(&id))
            .map(|d| &d.issue);
        let issue = a
            .issue_id
            .and_then(|id| self.index.issues.iter().find(|i| i.id == id))
            .or(snapshot);
        let home = self.homes.get(&d);
        let run = if a.issue_id.is_some() {
            issue.and_then(|i| i.latest_run.as_ref())
        } else {
            home.and_then(|h| h.thread.attempts.items.iter().find(|r| r.id == a.run_id))
        };
        let mut row = Waiting {
            id: a.id.to_string(),
            at: a.created_at,
            issue: issue.map(|i| self.item(i, false, None)),
            href: if let Some(id) = a.issue_id {
                self.href(format_args!("issue/{d}/{id}/log"))
            } else {
                self.href(format_args!("home/{d}"))
            },
            ..Default::default()
        };
        if (a.issue_id.is_some() && issue.is_none()) || (a.issue_id.is_none() && home.is_none()) {
            row.loading = true;
        } else if let Some(r) = run
            && a.matches_run(r, a.issue_id)
            && r.status == "waiting_approval"
            && r.ended_at.is_none()
            && self.verify_run(r, a.issue_id, Some(a.actor_id)).is_ok()
            && snapshot.is_none_or(|i| a.matches_issue(i))
            && match issue {
                Some(i) => a.matches_issue(i),
                None => {
                    home.is_some_and(|h| h.department.coordinator.id == a.actor_id)
                        && self
                            .department(d)
                            .is_none_or(|d| d.coordinator.id == a.actor_id)
                }
            }
        {
            let recorded = self.progress.get(&r.id).and_then(|p| {
                p.approvals
                    .iter()
                    .find(|b| b.id == a.id && b.decision.is_some() && b.matches_run(r, a.issue_id))
            });
            row = Waiting {
                href: row.href,
                issue: row.issue,
                ..self.approval(recorded.unwrap_or_else(|| self.receipt(a, r)), r)
            };
        } else {
            row.on_retry = true;
            row.problem = Some(
                self.t(
                    "Couldn’t verify who made this request.",
                    "승인 요청자를 확인할 수 없습니다.",
                )
                .into(),
            )
        }
        row
    }
    pub fn adapt_waiting(&self) -> Vec<Waiting> {
        self.index
            .waiting_rows(None, self.stale)
            .into_iter()
            .map(|row| self.waiting(row))
            .collect()
    }
    pub(super) fn waiting(&self, row: Pending<'_>) -> Waiting {
        let issue = match row {
            Pending::Request(a) => return self.waiting_request(a),
            Pending::Result(i) => i,
        };
        let item = self.item(issue, false, None);
        let detail = self.details.get(&issue.id);
        let run = issue.latest_run.as_ref();
        let current = detail.is_some_and(|d| {
            let i = &d.issue;
            i.id == issue.id
                && i.department_id == issue.department_id
                && i.worker.as_ref().map(|w| w.id) == issue.worker.as_ref().map(|w| w.id)
                && i.latest_run.as_ref().map(|r| (r.id, r.actor.id))
                    == run.map(|r| (r.id, r.actor.id))
                && self
                    .index
                    .issue_state(self.stale, &i.status, i.latest_run.as_ref())
                    == item.status
                && run.is_none_or(|r| issue.worker.as_ref().is_some_and(|w| w.id == r.actor.id))
        });
        let result = detail.filter(|_| current).zip(run).and_then(|(d, r)| {
            d.thread.messages.items.iter().rev().find(|m| {
                m.kind == "result"
                    && m.run_id == Some(r.id)
                    && m.actor.id == r.actor.id
                    && m.actor.kind == "worker"
            })
        });
        let revoked =
            detail.is_some_and(|d| self.machine(d.repository.daemon_id) == Some("revoked"));
        let mut replies = self.replies(&item, revoked);
        for b in &mut replies {
            b.disabled = b.id != "open" && (!current || self.stale);
        }
        if result.is_none()
            && current
            && run.is_some()
            && let Some(page) = detail.map(|d| &d.thread.messages)
            && page.next_before.is_some()
        {
            let mut older = reply(
                "older",
                self.t("Load earlier result", "이전 결과 불러오기"),
                false,
            );
            older.disabled = page.items.len() >= THREAD_LIMIT;
            replies.insert(0, older);
        }
        Waiting {
            id: item.id.clone(),
            from: item.worker.clone(),
            href: item.href.clone(),
            at: item.updated_at,
            says: result
                .filter(|m| !m.body.is_empty())
                .map(|m| body(m, self.department(issue.department_id)))
                .unwrap_or_else(|| vec![TextPart::Text(item.state.clone())]),
            issue: Some(item),
            replies,
            on_retry: detail.is_some() && !current,
            problem: (detail.is_some() && !current).then(|| {
                self.t(
                    "The issue changed. Check its current status.",
                    "이슈가 변경되었습니다. 최신 상태를 확인하세요.",
                )
                .into()
            }),
            ..Default::default()
        }
    }
    fn provider_failure(&self, body: &str) -> Option<(&'static str, bool)> {
        match body {
            "API key rejected. API 키가 거부되었습니다." => Some((
                self.t(
                    "The provider rejected the API key. Replace it in settings.",
                    "제공업체가 API 키를 거부했습니다. 설정에서 키를 교체하세요.",
                ),
                true,
            )),
            "Limit reached. 사용 한도에 도달했습니다." => Some((
                self.t(
                    "The usage limit was reached. Wait a bit and try a shorter request.",
                    "사용 한도에 도달했습니다. 잠시 후 더 짧은 요청으로 다시 시도하세요.",
                ),
                false,
            )),
            "Model unavailable. 모델을 사용할 수 없습니다." => Some((
                self.t(
                    "This model is unavailable. Choose another model in settings.",
                    "이 모델을 사용할 수 없습니다. 설정에서 다른 모델을 선택하세요.",
                ),
                true,
            )),
            "Provider unreachable. 제공업체에 연결할 수 없습니다." => Some((
                self.t(
                    "Couldn’t reach the provider. Try again in a few minutes.",
                    "제공업체에 연결할 수 없습니다. 잠시 후 다시 시도하세요.",
                ),
                false,
            )),
            _ => None,
        }
    }
    pub(super) fn run_items(
        &self,
        run: &Run,
        id: Option<Uuid>,
        result: Option<&model::Message>,
    ) -> Vec<Message> {
        let progress = self.progress.get(&run.id);
        // Preserve insertion order across snapshots, replace each request once.
        let mut requests = vec![];
        let mut positions = HashMap::new();
        for a in self
            .index
            .approvals
            .iter()
            .chain(progress.into_iter().flat_map(|p| &p.approvals))
        {
            if !a.matches_run(run, id) {
                continue;
            }
            let a = if a.decision.is_some() {
                a
            } else {
                self.receipt(a, run)
            };
            if let Some(index) = positions.get(&a.id) {
                requests[*index] = a
            } else {
                positions.insert(a.id, requests.len());
                requests.push(a)
            }
        }
        let mut items = vec![];
        for request in requests {
            let row = self.approval(request, run);
            items.push(Message {
                id: row.id,
                from: person(&run.actor),
                initiated_by: Some(person(&run.initiated_by)),
                at: row.at,
                body: row.says,
                code: row.code,
                replies: row.replies,
                feedback: row.feedback,
                ..Default::default()
            });
        }
        let streaming =
            matches!(run.status.as_str(), "running" | "waiting_approval") && result.is_none();
        let mut preview = String::new();
        if streaming && let Some(p) = progress {
            for event in &p.events {
                match &event.event {
                    Step::TurnStarted { .. } | Step::TurnFinished { .. } => preview.clear(),
                    Step::TextDelta { text } => preview.push_str(text),
                    _ => {}
                }
            }
        }
        let status = run_state(&run.status);
        let problem = matches!(status, "unknown" | "interrupted" | "failed" | "stopped");
        if result.is_some_and(|r| !r.body.is_empty()) || !preview.is_empty() || problem {
            let mut item = result.map(bubble).unwrap_or_else(|| Message {
                id: run.id.to_string(),
                from: person(&run.actor),
                initiated_by: Some(person(&run.initiated_by)),
                at: run.ended_at.or(run.started_at).unwrap_or(run.created_at),
                body: if preview.is_empty() {
                    vec![]
                } else {
                    vec![TextPart::Text(preview)]
                },
                ..Default::default()
            });
            item.key = Some(run.id.to_string());
            item.streaming = streaming;
            if problem {
                item.feedback = Some(self.state_text(status, Some(&item.from)));
            }
            if id.is_none()
                && run.status == "failed"
                && let Some(result) = result.filter(|r| r.kind == "result")
                && let Some((failure, settings)) = self.provider_failure(&result.body)
            {
                item.body = vec![TextPart::Text(failure.into())];
                if settings && let Some(d) = run.actor.department_id {
                    item.link = Some(Link {
                        href: self.href(format_args!("settings/{d}")),
                        label: self.t("Department settings", "부서 설정").into(),
                        current: false,
                    });
                }
            }
            items.push(item)
        }
        items
    }
}

pub(super) enum Pending<'a> {
    Request(&'a Approval),
    Result(&'a Issue),
}

impl Index {
    pub(super) fn waiting_rows(&self, room: Option<Uuid>, stale: bool) -> Vec<Pending<'_>> {
        let mut rows = Vec::new();
        let mut requested = HashSet::new();
        for a in &self.approvals {
            if room.is_some_and(|d| a.department_id != d || a.issue_id.is_none()) {
                continue;
            }
            if let Some(id) = a.issue_id {
                requested.insert(id);
            }
            rows.push(Pending::Request(a));
        }
        for issue in &self.issues {
            if room.is_some_and(|d| issue.department_id != d) {
                continue;
            }
            let state = self.issue_state(stale, &issue.status, issue.latest_run.as_ref());
            if group(state) == "needs_you"
                && !(state == "waiting_approval" && requested.contains(&issue.id))
            {
                rows.push(Pending::Result(issue));
            }
        }
        rows
    }
    /// The list replaces one page with the next. A room keeps the preceding
    /// pages mounted. Indexed worker approvals already have an actor and run.
    pub fn waiting_lookups(&self, room: Option<Uuid>, page: usize) -> Vec<(Uuid, Option<Uuid>)> {
        let rows = self.waiting_rows(room, false);
        let page = page.clamp(1, rows.len().div_ceil(8).max(1));
        let start = if room.is_some() { 0 } else { (page - 1) * 8 };
        rows.into_iter()
            .take(page * 8)
            .skip(start)
            .filter_map(|row| match row {
                Pending::Request(a)
                    if a.issue_id
                        .is_some_and(|id| self.issues.iter().any(|i| i.id == id)) =>
                {
                    None
                }
                Pending::Request(a) => Some((a.department_id, a.issue_id)),
                Pending::Result(issue) => Some((issue.department_id, Some(issue.id))),
            })
            .collect()
    }
}

impl crate::Owner {
    /// A notification can outlive its card or arrive while the room is
    /// unmounted. Recheck the same sender, run, history and controls.
    pub fn approval_available(&self, request: &Approval, action: &str) -> crate::Result<bool> {
        let index = self.index()?;
        if !index.approvals.contains(request) {
            return Ok(false);
        }
        let room = request.department_id;
        let mut details = HashMap::new();
        let mut homes = HashMap::new();
        if let Some(id) = request.issue_id {
            details.insert(id, self.detail_stream(room, id, Stream::Log)?);
        } else {
            homes.insert(room, self.home(room)?);
        }
        let progress = self.earlier_approvals(&[request.run_id])?;
        let adapter = Adapter {
            workspace: self.workspace().id,
            index: &index,
            progress: &progress,
            details: &details,
            homes: &homes,
            receipts: &HashMap::new(),
            now: jiff::Timestamp::now().as_millisecond(),
            ko: false,
            stale: false,
        };
        Ok(progress[&request.run_id].approvals.contains(request)
            && adapter
                .waiting_request(request)
                .replies
                .iter()
                .any(|r| r.id == action && !r.disabled))
    }
}
