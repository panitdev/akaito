//! Connect workspace polling and the three independent histories to the view props.
use super::*;
use crate::{Data, WorkspaceView, now};
use akaito_desktop::{
    adapt::Adapter,
    model::{Issue, Stream},
};
use serde_json::{Value, json};
use std::collections::HashSet;
use uuid::Uuid;

pub(crate) struct SentPrompt {
    pub(super) message: Message,
    before: Option<HashSet<String>>,
}

impl SentPrompt {
    // Until landing, keep the sent text below the previous turns. A fast
    // poll can update existing rows or show an approval immediately, but
    // must not send the flying bubble through the next reply.
    fn show(&mut self, items: &mut Vec<TimelineItem>, landing: bool) -> bool {
        let sent = &self.message;
        if landing {
            let before = self.before.get_or_insert_with(|| {
                items
                    .iter()
                    .map(|row| row.display_id().to_owned())
                    .collect()
            });
            items.retain(|row| {
                row.display_id() != sent.id
                    && (before.contains(row.display_id())
                        || matches!(row, TimelineItem::Message(m) if m.feedback.is_some()))
            });
        } else {
            self.before = None;
            if items.iter().any(|row| row.display_id() == sent.id) {
                return false;
            }
        }
        items.push(TimelineItem::Message(Box::new(sent.clone())));
        true
    }
}

impl WorkspaceView {
    pub(crate) fn leave_chats(&mut self, next: Route) {
        for (stream, id) in [("room", self.route.department), ("log", self.route.issue)] {
            if let Some(id) = id
                && (self.route.page != next.page || !next.shows_chat(id, stream))
            {
                let key = format!("{stream}:{id}");
                self.flight_targets.remove(&key);
                self.sent.remove(&key);
            }
        }
    }

    pub(crate) fn sent_message(&mut self, id: Uuid, stream: &str, message: Uuid, text: &str) {
        if !self.route.shows_chat(id, stream) {
            return;
        }
        let key = format!("{stream}:{id}");
        self.flight_targets
            .insert(key.clone(), message.to_string().into());
        self.sent.insert(
            key,
            SentPrompt {
                before: None,
                message: Message {
                    id: message.to_string(),
                    from: Person {
                        kind: "human".into(),
                        ..Default::default()
                    },
                    body: vec![TextPart::Text(text.into())],
                    at: now(),
                    ..Default::default()
                },
            },
        );
    }

    // The action can finish a poll before the conversation catches up.
    // Keep the same prompt ID on both sides of that poll.
    fn show_sent(&mut self, key: String, items: &mut Vec<TimelineItem>) {
        if let Some(sent) = self.sent.get_mut(&key) {
            let landing = self.flight_targets.contains_key(&key)
                || self
                    .product
                    .chat
                    .scrolls
                    .get(&key)
                    .is_some_and(|h| h.is_landing());
            if !sent.show(items, landing) {
                self.sent.remove(&key);
            }
        }
    }

    pub(super) fn adapter(&self, ko: bool, stale: bool) -> Adapter<'_> {
        Adapter {
            workspace: self
                .client
                .as_ref()
                .map_or(Uuid::nil(), |o| o.workspace().id),
            index: &self.data.index,
            progress: &self.data.progress,
            details: &self.data.details,
            homes: &self.data.homes,
            receipts: &self.receipts,
            now: now(),
            ko,
            stale,
        }
    }
    fn issue_message(
        &self,
        adapter: &Adapter,
        issue: &Issue,
        stream: Stream,
        draft: &str,
    ) -> (ComposerProps, Value) {
        let retry = ["thread_comment", "comment"].into_iter().find(|action| {
            self.pending.contains_key(
                &json!({"action":action,"issue_id":issue.id,"body":draft,"stream":stream.key()})
                    .to_string(),
            )
        });
        adapter.issue_composer(
            issue,
            stream,
            draft,
            self.held.contains(&(issue.id, stream)),
            retry,
        )
    }
}

impl Route {
    fn shows_chat(self, id: Uuid, stream: &str) -> bool {
        match stream {
            "room" => self.page == Page::Home && self.department == Some(id),
            "log" => matches!(self.page, Page::Home | Page::Log) && self.issue == Some(id),
            _ => false,
        }
    }
}

impl Desktop {
    pub(crate) fn live_screen(&mut self, w: &Window, cx: &Cx) -> Screen {
        let route = self.view.route;
        let phone = w.viewport_size().width <= px(820.);
        let in_room = route.page == Page::Home;
        let issues = matches!(route.page, Page::All | Page::Activity | Page::Log);
        let full = matches!(route.page, Page::Activity | Page::Log);
        let stale = self.poll_error.is_some();
        let drafts = [Stream::Comments, Stream::Log].map(|s| (s, self.draft_for(s.key(), cx)));
        if let Some(id) = route.issue
            && let Some(detail) = self.view.data.details.get(&id)
        {
            let hold = self.view.adapter(self.ko, stale).hold(&detail.issue);
            for (stream, draft) in &drafts {
                if draft.is_empty() {
                    self.view.held.remove(&(id, *stream));
                } else if hold {
                    self.view.held.insert((id, *stream));
                }
            }
        }
        let v = &self.view;
        let adapt = v.adapter(self.ko, stale);
        let (mut frame, mut list) = adapt.group_issues(
            if in_room { route.department } else { None },
            route.issue,
            v.product.by_room.unwrap_or(false),
        );
        frame.tab = if issues {
            Some("issues".into())
        } else if in_room {
            Some("rooms".into())
        } else {
            None
        };
        let ws = adapt.workspace;
        let mut links = vec![Link {
            label: self.tr("Machines", "머신").into(),
            href: format!("#/{ws}/machines"),
            current: route.page == Page::Machines,
        }];
        if let Some(session) = &self.auth.session {
            let user = session.account();
            frame.account.name = user.name.clone();
            for workspace in &user.workspaces {
                let current = workspace.id == ws;
                if current {
                    frame.account.workspace_name = workspace.name.clone();
                }
                let mut label = workspace.name.clone();
                if user
                    .workspaces
                    .iter()
                    .filter(|x| x.name == workspace.name)
                    .count()
                    > 1
                {
                    label.push_str(&format!(" · {}", &workspace.id.to_string()[28..]));
                }
                links.push(Link {
                    label,
                    href: format!("#/{}/open", workspace.id),
                    current,
                });
            }
        }
        links.push(Link {
            label: self
                .tr("Account and workspaces", "계정 및 워크스페이스")
                .into(),
            href: "#".into(),
            current: false,
        });
        frame.account.links = links;
        let mut s = Screen {
            frame,
            now: adapt.now,
            ..Default::default()
        };
        if route.page == Page::All {
            let waiting = adapt.adapt_waiting();
            let total = waiting.len().div_ceil(8);
            let current = v.product.waiting_page.max(1).min(total.max(1));
            if total > 1 {
                list.waiting_page = Some(WaitingPage { current, total });
            }
            list.waiting = waiting
                .into_iter()
                .skip((current - 1) * 8)
                .take(8)
                .collect();
            s.issues = Some(list);
        }
        if in_room && let Some(id) = route.department {
            let mut room = if let Some(home) = v.data.homes.get(&id) {
                let calls = v.calls.as_ref().map_or(&[][..], |h| h.items.as_slice());
                let mut room =
                    adapt.room_page(home, route.issue, v.product.waiting_page.max(1), calls);
                if v.calls.as_ref().is_some_and(|h| h.next_before.is_some()) {
                    let on_load = calls.len() < akaito_desktop::model::THREAD_LIMIT;
                    let mut label = self.tr("Earlier calls", "이전 호출").to_owned();
                    if !on_load {
                        label.push_str(self.tr(" · Limit reached", " · 표시 한도 도달"));
                    }
                    let rows = &mut room.load.earlier;
                    let at = rows
                        .iter()
                        .position(|r| matches!(r.id.as_str(), "approvals" | "reviews"))
                        .unwrap_or(rows.len());
                    rows.insert(
                        at,
                        Earlier {
                            id: "calls".into(),
                            label,
                            busy: v.older_calls,
                            on_load,
                        },
                    );
                }
                if v.calls_error && room.load.problem.is_none() {
                    room.load.problem = Some(
                        self.tr(
                            "Couldn’t load agent calls.",
                            "에이전트 간 호출을 불러올 수 없습니다.",
                        )
                        .into(),
                    );
                    room.load.on_retry = true;
                }
                let draft = self.draft_for("room", cx);
                room.composer = adapt.room_composer(home, &draft).0;
                if v.sending.as_ref().is_some_and(|m| m.0 == id) {
                    room.composer.state = "sending".into();
                }
                room
            } else {
                let department = v.data.index.departments.iter().find(|d| d.id == id);
                RoomProps {
                    name: department.map(|d| d.name.clone()).unwrap_or_default(),
                    back_href: s.frame.rooms_href.clone(),
                    settings_href: format!("#/{ws}/settings/{id}"),
                    load: Load {
                        loading: !stale,
                        on_retry: stale,
                        ..Default::default()
                    },
                    composer: department.map_or_else(
                        || ComposerProps {
                            state: "blocked".into(),
                            ..Default::default()
                        },
                        |d| adapt.room_recipients(d, &self.draft_for("room", cx)),
                    ),
                    ..Default::default()
                }
            };
            room.panel_open = w.viewport_size().width > px(1180.);
            s.room = Some(room);
        }
        if let (Some(dept), Some(id)) = (route.department, route.issue) {
            let close = if full
                && v.history
                    .iter()
                    .rev()
                    .find(|r| !matches!(r.page, Page::Log | Page::Activity))
                    .is_some_and(|r| r.page == Page::All)
            {
                s.frame.issues_href.clone()
            } else {
                format!("#/{ws}/home/{dept}")
            };
            if let Some(detail) = v.data.details.get(&id)
                && let Ok((mut page, mut quick)) =
                    adapt.issue_panes(detail, v.data.comments.as_ref(), route.page == Page::Log)
            {
                page.close_href = close;
                for (stream, draft) in drafts {
                    let mut composer = v.issue_message(&adapt, &detail.issue, stream, &draft).0;
                    if v.sending
                        .as_ref()
                        .is_some_and(|m| m.0 == id && m.1 == stream.key())
                    {
                        composer.state = "sending".into();
                    }
                    if stream == Stream::Log {
                        quick.composer = composer.clone();
                        page.log.composer = composer;
                    } else {
                        page.activity.composer = composer;
                    }
                }
                if full {
                    s.page = Some(page);
                } else {
                    s.quick = Some(quick);
                }
            } else {
                s.unloaded = Some(UnloadedIssueProps {
                    close_href: close,
                    load: Load {
                        loading: !stale,
                        on_retry: stale,
                        problem: self.poll_error.map(|e| self.message(e).into()),
                        ..Default::default()
                    },
                    ..Default::default()
                });
            }
        }
        if in_room && !phone && s.room.is_none() && v.data.index.departments.is_empty() {
            s.frame.tab = None;
        }
        if let (Some(room), Some(id)) = (&mut s.room, route.department) {
            self.view.show_sent(format!("room:{id}"), &mut room.items);
        }
        if let Some(id) = route.issue {
            if let Some(quick) = &mut s.quick {
                self.view.show_sent(format!("log:{id}"), &mut quick.items);
            } else if let Some(page) = &mut s.page {
                self.view
                    .show_sent(format!("log:{id}"), &mut page.log.items);
            }
        }
        s
    }
    pub(super) fn send_message(
        &mut self,
        stream: &str,
        text: SharedString,
        draft: Entity<charlotte_gpui::TextareaState>,
        _window: &mut Window,
        cx: &mut Cx,
    ) {
        if self.busy || text.trim().is_empty() || self.poll_error.is_some() {
            return;
        }
        let route = self.view.route;
        let adapter = self.view.adapter(self.ko, false);
        let (id, props, body) = if stream == "room" {
            let Some(id) = route.department else { return };
            let Some(home) = self.view.data.homes.get(&id) else {
                return;
            };
            let (p, b) = adapter.room_composer(home, &text);
            (id, p, b)
        } else {
            let Some(id) = route.issue else { return };
            let Some(detail) = self.view.data.details.get(&id) else {
                return;
            };
            let (p, b) = self.view.issue_message(
                &adapter,
                &detail.issue,
                if stream == "log" {
                    Stream::Log
                } else {
                    Stream::Comments
                },
                &text,
            );
            (id, p, b)
        };
        if props.state != "ready" {
            return;
        }
        // A failed attempt has no destination. Only a successful receipt
        // can assign the new flight its row.
        self.view.flight_targets.remove(&format!("{stream}:{id}"));
        #[cfg(feature = "specimen")]
        if self.view.client.is_none() {
            let message = crate::specimen::send(self, stream != "room", &text, cx);
            self.view.sent_message(id, stream, message, &text);
            draft.update(cx, |editor, cx| editor.set_value("", _window, cx));
            cx.notify();
            return;
        }
        self.view.sending = Some((id, stream.to_owned(), draft, text));
        self.submit(body, cx);
        if !self.busy {
            self.view.sending = None;
        }
    }
    pub(crate) fn reply(&mut self, item: &str, id: &str, cx: &mut Cx) {
        let route = self.view.route;
        let item_id = Uuid::parse_str(item).ok();
        let found =
            item_id.and_then(|key| self.view.data.index.issues.iter().find(|i| i.id == key));
        let current = route
            .issue
            .and_then(|key| self.view.data.details.get(&key))
            .map(|d| &d.issue);
        let issue = item_id
            .and_then(|key| self.view.data.details.get(&key))
            .map(|d| &d.issue)
            .or(found)
            .or(current);
        let action = match id {
            "retry" => {
                if self.view.calls_error {
                    self.view.calls_at = None;
                    self.refresh_calls(cx);
                }
                self.refresh_at = std::time::Instant::now();
                self.refresh(cx);
                return;
            }
            "older" => {
                let (scope, key) = item.split_once(':').unwrap_or(("", item));
                let target = match scope {
                    "room" => route.department.map(|i| (i, None)),
                    "comments" if key == "messages" => {
                        route.issue.map(|i| (i, Some(Stream::Comments)))
                    }
                    _ => route
                        .issue
                        .map(|i| (i, Some(Stream::Log)))
                        .or_else(|| route.department.map(|i| (i, None))),
                };
                if scope == "room" && key == "calls" {
                    self.view.older_calls = true;
                    self.view.calls_at = None;
                    self.refresh_calls(cx);
                    cx.notify();
                    return;
                }
                if key == "approvals" {
                    let Some(owner) = self.view.client.clone() else {
                        return;
                    };
                    let (thread, run) = if scope == "room" {
                        let Some(h) = route
                            .department
                            .and_then(|id| self.view.data.homes.get(&id))
                        else {
                            return;
                        };
                        let runs = &h.thread.attempts.items;
                        (
                            &h.thread,
                            runs.iter()
                                .find(|r| r.active() || r.status == "unknown")
                                .or_else(|| runs.last()),
                        )
                    } else {
                        let Some(d) = route.issue.and_then(|id| self.view.data.details.get(&id))
                        else {
                            return;
                        };
                        (&d.thread, d.issue.latest_run.as_ref())
                    };
                    let ids = akaito_desktop::adapt::earlier_approvals(
                        thread,
                        run,
                        &self.view.data.progress,
                    );
                    if !ids.is_empty() {
                        self.task(
                            cx,
                            move || owner.earlier_approvals(&ids),
                            move |a, older, _, _| {
                                if a.view.route != route {
                                    return;
                                }
                                for (id, p) in older {
                                    let data = a.view.data.progress.entry(id).or_default();
                                    data.approvals = p.approvals;
                                    data.history_loaded = true;
                                }
                            },
                        );
                    }
                    return;
                }
                if key == "reviews" {
                    self.view.product.waiting_page = self.view.product.waiting_page.max(1) + 1;
                } else if let Some((target, stream)) = target
                    && matches!(key, "messages" | "attempts" | "activity")
                {
                    let depth = self
                        .view
                        .depth
                        .entry((target, stream, key.to_owned()))
                        .or_default();
                    *depth = depth.saturating_add(1).min(6);
                } else if let Some(id) = item_id {
                    let depth = self
                        .view
                        .depth
                        .entry((id, Some(Stream::Log), "messages".into()))
                        .or_default();
                    *depth = depth.saturating_add(1).min(6);
                }
                self.refresh_at = std::time::Instant::now();
                self.refresh(cx);
                return;
            }
            "new_issue" => {
                if self.view.data.index.departments.is_empty() && route.department.is_none() {
                    self.edit(None, cx);
                    return;
                }
                self.view.show_new_issue = true;
                cx.notify();
                return;
            }
            "run_details" => {
                self.view.product.details = true;
                cx.notify();
                return;
            }
            "open" => {
                if let Some(i) = issue {
                    self.navigate(Route {
                        department: Some(i.department_id),
                        issue: Some(i.id),
                        page: if route.page == Page::Home {
                            Page::Home
                        } else {
                            Page::Activity
                        },
                    });
                    cx.notify();
                }
                return;
            }
            _ if self.busy || self.poll_error.is_some() => return,
            "allow_once" | "deny" => {
                let allow = id == "allow_once";
                if let Some(id) = item_id
                    && self.view.data.approval(id).is_some_and(|a| {
                        a.decision.is_none() && a.awaiting_response() && a.expires_at > now()
                    })
                    && !self.view.receipts.contains_key(&id)
                {
                    self.decide(id, allow, cx);
                }
                return;
            }
            "create_issue" => {
                let Some(department_id) = route.department else {
                    return;
                };
                let Some(m) = self.view.data.homes.get(&department_id).and_then(|h| {
                    h.thread
                        .messages
                        .items
                        .iter()
                        .find(|m| Some(m.id) == item_id && m.actor.kind == "human")
                }) else {
                    return;
                };
                let title: String = m
                    .body
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(240)
                    .collect();
                json!({"action":"create_issue","department_id":department_id,"origin_message_id":m.id,"title":title,"body":m.body})
            }
            "stop" => {
                let run = if item == "room" {
                    route
                        .department
                        .and_then(|id| self.view.data.homes.get(&id))
                        .and_then(|h| h.thread.attempts.items.iter().find(|r| r.active()))
                } else {
                    issue
                        .and_then(|i| i.latest_run.as_ref())
                        .filter(|r| r.active())
                };
                let Some(run) = run else { return };
                json!({"action":"stop_run","target_run_id":run.id})
            }
            "cancel_wakeup" if item_id.is_some() => {
                json!({"action":"cancel_wakeup","department_id":route.department,"request_id":item_id})
            }
            _ => {
                let Some(i) = issue else { return };
                match id {
                    "mark_done" if i.status == "in_review" => status_action(i, "done"),
                    "reopen" => status_action(i, "open"),
                    "start" => json!({"action":"start_issue","issue_id":i.id}),
                    "continue"
                        if i.latest_run.as_ref().is_some_and(|r| {
                            matches!(r.status.as_str(), "failed" | "interrupted")
                        }) =>
                    {
                        let Some(worker) = &i.worker else { return };
                        let body = format!(
                            "{}{}",
                            composer::token(&worker.name),
                            self.tr(" Continue.", " 이어서 해 주세요.")
                        );
                        json!({"action":"comment","stream":"log","issue_id":i.id,"body":body})
                    }
                    _ if i
                        .worker
                        .as_ref()
                        .is_some_and(|w| id == format!("start_fresh/{}", w.id)) =>
                    {
                        json!({"action":"start_fresh","issue_id":i.id,"expected_worker_id":i.worker.as_ref().unwrap().id})
                    }
                    _ => return,
                }
            }
        };
        self.submit(action, cx);
    }
}
impl Data {
    pub(crate) fn approval(&self, id: Uuid) -> Option<&akaito_desktop::model::Approval> {
        let mut matches = self
            .index
            .approvals
            .iter()
            .chain(self.progress.values().flat_map(|p| &p.approvals))
            .filter(|a| a.id == id);
        let first = matches.next()?;
        matches.all(|item| item == first).then_some(first)
    }
}
/// Finishing a review names the run on screen, so a newer result is refused.
pub(crate) fn status_action(issue: &Issue, status: &str) -> Value {
    if issue.status == "in_review" && status == "done" {
        let run = issue.latest_run.as_ref().map(|run| run.id);
        json!({"action":"mark_done","issue_id":issue.id,"reviewed_run_id":run})
    } else {
        json!({"action":"set_status","issue_id":issue.id,"status":status})
    }
}

#[core::prelude::v1::test]
fn sent_prompt_survives_poll_until_the_same_message_lands() {
    let room = Uuid::new_v4();
    let issue = Uuid::new_v4();
    let mut view = WorkspaceView {
        route: Route {
            department: Some(room),
            issue: Some(issue),
            page: Page::Home,
        },
        ..Default::default()
    };
    let key = format!("room:{room}");
    let message = Uuid::new_v4();
    view.sent_message(room, "room", message, "Hello");
    view.sent_message(issue, "log", Uuid::new_v4(), "Hello");
    assert_eq!(view.flight_targets.len(), 2);
    let mut first = vec![];
    view.show_sent(key.clone(), &mut first);
    assert_eq!(first[0].display_id(), message.to_string());
    let target = view.flight_targets.remove(&key).unwrap();
    assert_eq!(target.as_ref(), first[0].display_id());
    let mut poll = vec![TimelineItem::Message(Box::new(Message {
        id: "answered request".into(),
        ..Default::default()
    }))];
    view.show_sent(key.clone(), &mut poll);
    assert_eq!(poll[1].display_id(), first[0].display_id());
    poll.reverse(); // The server stores it before the outstanding request.
    view.show_sent(key.clone(), &mut poll);
    assert_eq!(poll.len(), 2);
    assert_eq!(poll[1].display_id(), "answered request");
    assert!(!view.sent.contains_key(&key));

    view.leave_chats(Route::default());
    assert!(view.flight_targets.is_empty());
    assert!(view.sent.is_empty());
    view.route = Route::default();
    view.sent_message(room, "room", message, "Late receipt");
    assert!(view.flight_targets.is_empty());
    assert!(view.sent.is_empty());
}

#[core::prelude::v1::test]
fn fast_receipt_does_not_move_the_landing_or_hide_an_approval() {
    let row = |id: &str, approval: bool| {
        TimelineItem::Message(Box::new(Message {
            id: id.into(),
            feedback: approval.then(|| "Approval required".into()),
            ..Default::default()
        }))
    };
    let mut sent = SentPrompt {
        message: Message {
            id: "sent".into(),
            ..Default::default()
        },
        before: None,
    };
    let mut rows = vec![row("first", false)];
    assert!(sent.show(&mut rows, true));
    let saved = vec![
        row("first", false),
        row("sent", false),
        row("reply", false),
        row("approval", true),
    ];
    let mut during = saved.clone();
    assert!(sent.show(&mut during, true));
    assert_eq!(
        during
            .iter()
            .map(TimelineItem::display_id)
            .collect::<Vec<_>>(),
        ["first", "approval", "sent"]
    );
    let mut after = saved;
    assert!(!sent.show(&mut after, false));
    assert_eq!(
        after
            .iter()
            .map(TimelineItem::display_id)
            .collect::<Vec<_>>(),
        ["first", "sent", "reply", "approval"]
    );
}
