//! web/tests/adapt.spec.ts, with the wire rows serialized directly from
//! web/tests/sample.ts for offline Rust tests. Map synthetic non-UUID test
//! labels to distinct UUIDs without relaxing the production wire schema.
use super::*;
use serde::Deserialize;

fn id(label: &str) -> Uuid {
    let mut b = [0u8; 16];
    b[..label.len()].copy_from_slice(label.as_bytes());
    Uuid::from_bytes(b)
}
#[derive(Deserialize)]
struct Sample {
    workspace: Uuid,
    now: i64,
    ids: HashMap<String, Uuid>,
    departments: Vec<Home>,
    issues: Vec<Detail>,
    machines: Vec<model::Machine>,
    events: HashMap<Uuid, Vec<model::Event>>,
    approvals: Vec<Approval>,
}
struct Fixture {
    workspace: Uuid,
    now: i64,
    ids: HashMap<String, Uuid>,
    index: Index,
    details: HashMap<Uuid, Detail>,
    homes: HashMap<Uuid, Home>,
    progress: HashMap<Uuid, Progress>,
    receipts: HashMap<Uuid, Approval>,
    claim: Uuid,
    work: Uuid,
    review: Uuid,
}
fn fixture() -> Fixture {
    let Sample {
        workspace,
        now,
        ids,
        departments,
        issues,
        machines,
        events,
        approvals,
    } = serde_json::from_str(include_str!("sample.json")).unwrap();
    let progress = events
        .into_iter()
        .map(|(id, events)| {
            (
                id,
                Progress {
                    events,
                    approvals: approvals
                        .iter()
                        .filter(|a| a.run_id == id)
                        .cloned()
                        .collect(),
                    can_steer: Some(false),
                    ..Default::default()
                },
            )
        })
        .collect();
    let index = Index {
        departments: departments.iter().map(|h| h.department.clone()).collect(),
        issues: issues.iter().map(|d| d.issue.clone()).collect(),
        machines,
        approvals,
        ..Default::default()
    };
    Fixture {
        workspace,
        now,
        ids,
        index,
        claim: issues[1].issue.id,
        work: issues[2].issue.id,
        review: issues[4].issue.id,
        details: issues.into_iter().map(|d| (d.issue.id, d)).collect(),
        homes: departments
            .into_iter()
            .map(|h| (h.department.id, h))
            .collect(),
        progress,
        receipts: HashMap::new(),
    }
}
impl Fixture {
    fn adapter(&self) -> Adapter<'_> {
        Adapter {
            workspace: self.workspace,
            index: &self.index,
            progress: &self.progress,
            details: &self.details,
            homes: &self.homes,
            receipts: &self.receipts,
            now: self.now,
            ko: false,
            stale: false,
        }
    }
    fn home(&self) -> &Home {
        &self.homes[&self.ids["backend"]]
    }
}
fn msg(row: &TimelineItem) -> &Message {
    if let TimelineItem::Message(m) = row {
        m
    } else {
        panic!("expected message, got {row:?}")
    }
}
fn event(row: &TimelineItem) -> &Event {
    if let TimelineItem::Event(e) = row {
        e
    } else {
        panic!("expected event, got {row:?}")
    }
}
fn ids(buttons: &[Reply]) -> Vec<&str> {
    buttons.iter().map(|b| b.id.as_str()).collect()
}
fn text(parts: &[TextPart]) -> &str {
    if let [TextPart::Text(value)] = parts {
        value
    } else {
        panic!("expected plain text, got {parts:?}")
    }
}
fn kinds(items: &[TimelineItem]) -> Vec<&str> {
    items
        .iter()
        .map(|i| match i {
            TimelineItem::Event(e) => e.kind.as_str(),
            TimelineItem::Message(m) => m.id.as_str(),
            TimelineItem::Exchange(e) => e.id.as_str(),
        })
        .collect()
}

#[test]
fn one_grouping_supplies_frame_counts_quick_links_and_newest_change() {
    let f = fixture();
    let d = f.ids["backend"];
    let adapter = f.adapter();
    let (frame, list) = adapter.group_issues(Some(d), Some(f.work), false);
    let rooms = &frame.rooms;
    let groups = &list.groups;
    assert_eq!(
        groups
            .iter()
            .map(|g| (
                g.id.as_str(),
                g.items.iter().map(|i| i.number).collect::<Vec<_>>()
            ))
            .collect::<Vec<_>>(),
        [
            ("needs_you", vec![14, 9]),
            ("working", vec![12, 6]),
            ("next", vec![15, 4]),
            ("done", vec![7])
        ]
    );
    assert_eq!(frame.needs_you, 2);
    assert!(rooms[0].current);
    assert_eq!(rooms[0].needs_you, 2);
    assert_eq!(rooms[0].at, Some(f.index.issues[0].updated_at));
    assert_eq!(rooms[0].preview.as_ref(), Some(&groups[2].items[0].state));
    assert_eq!(
        rooms[0].issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        [14, 12, 9]
    );
    assert_eq!(
        rooms[0].issues.iter().find(|i| i.current).unwrap().href,
        format!("#/{}/home/{d}/issue/{}", f.workspace, f.work)
    );
    assert_eq!(rooms[2].name, "Infrastructure");
    assert_eq!(rooms[2].person.name, "Atlas");
    assert_eq!(rooms[2].at, None);
    assert_eq!(rooms[2].preview, None);
    assert_eq!(
        adapter
            .group_issues(None, None, true)
            .1
            .groups
            .iter()
            .map(|g| g.items.len())
            .collect::<Vec<_>>(),
        [5, 2]
    );
    let ko = Adapter {
        ko: true,
        ..adapter
    };
    assert_eq!(
        ko.group_issues(None, None, false)
            .1
            .groups
            .iter()
            .map(|g| g.label.as_str())
            .collect::<Vec<_>>(),
        ["확인 필요", "작업 중", "다음", "완료"]
    );
}

#[test]
fn outcomes_count_once_and_unknown_cannot_restart() {
    let mut f = fixture();
    f.index.approvals.clear();
    for status in [
        "failed",
        "interrupted",
        "unknown",
        "succeeded",
        "starting",
        "canceling",
        "canceled",
    ] {
        let issue = &mut f.details.get_mut(&f.work).unwrap().issue;
        let run = issue.latest_run.as_mut().unwrap();
        run.status = status.into();
        run.ended_at = (!matches!(status, "unknown" | "starting" | "canceling")).then_some(f.now);
        f.index.issues = vec![issue.clone()];
        let (frame, list) = f.adapter().group_issues(None, None, false);
        let needed = matches!(status, "failed" | "interrupted" | "unknown" | "succeeded");
        assert_eq!(frame.needs_you, usize::from(needed), "{status}");
        assert_eq!(frame.rooms[0].needs_you, frame.needs_you);
        assert_eq!(
            list.groups.iter().find(|g| !g.items.is_empty()).unwrap().id,
            if needed {
                "needs_you"
            } else if status == "canceled" {
                "next"
            } else {
                "working"
            }
        );
        let waiting = f.adapter().adapt_waiting();
        assert_eq!(waiting.len(), frame.needs_you);
        if needed {
            assert_eq!(
                ids(&waiting[0].replies),
                if matches!(status, "failed" | "interrupted") {
                    vec!["continue", "open"]
                } else {
                    vec!["open"]
                }
            )
        }
        if status == "unknown" {
            assert!(
                f.adapter()
                    .adapt_issue(&f.details[&f.work], false)
                    .0
                    .actions
                    .is_empty()
            )
        }
    }
    f.index.issues[0].latest_run = None;
    assert_eq!(
        f.adapter().group_issues(None, None, false).1.groups[2].items[0].status,
        "in_progress"
    );
}

#[test]
fn approval_absence_requires_a_complete_index() {
    let mut f = fixture();
    let request = f.index.approvals.remove(0);
    f.index.issues = vec![f.details[&f.claim].issue.clone()];
    assert_eq!(
        f.adapter().group_issues(None, None, false).1.groups[1].items[0].status,
        "waiting_machine"
    );
    f.index.approvals_partial = true;
    let frame = f.adapter().group_issues(None, None, false).0;
    assert_eq!(frame.needs_you, 1);
    assert!(frame.needs_you_partial);
    let run = &mut f
        .homes
        .get_mut(&f.ids["backend"])
        .unwrap()
        .thread
        .attempts
        .items[0];
    run.status = "waiting_approval".into();
    run.ended_at = None;
    f.index.approvals = vec![
        request.clone(),
        Approval {
            id: id("second"),
            ..request.clone()
        },
        Approval {
            id: id("home"),
            issue_id: None,
            actor_id: run.actor.id,
            run_id: run.id,
            ..request.clone()
        },
    ];
    assert_eq!(f.adapter().group_issues(None, None, false).0.needs_you, 2);
    let row = f.adapter().adapt_waiting().pop().unwrap();
    assert!(row.issue.is_none());
    assert_eq!(row.from.unwrap().kind, "coordinator");
    assert_eq!(row.code, Some(request.summary));
    assert_eq!(ids(&row.replies), ["allow_once", "deny"]);
    let row = Adapter {
        homes: &HashMap::new(),
        progress: &HashMap::new(),
        details: &HashMap::new(),
        ..f.adapter()
    }
    .adapt_waiting()
    .pop()
    .unwrap();
    assert!(row.loading && row.replies.is_empty());
    f.index.issues_partial = true;
    f.index.issues.clear();
    assert_eq!(f.adapter().group_issues(None, None, false).0.needs_you, 2);
    assert_eq!(
        f.adapter().adapt_waiting()[0].issue.as_ref().unwrap().id,
        f.claim.to_string()
    );
}

#[test]
fn approvals_verify_run_actor_deadline_and_receipt() {
    let mut f = fixture();
    let request = f.index.approvals[0].clone();
    let rows = f.adapter().adapt_waiting();
    assert_eq!(rows[0].from.as_ref().unwrap().name, "Juniper");
    assert_eq!(
        rows[0].feedback.as_deref(),
        Some("Denied automatically in 24 min")
    );
    let expired = Adapter {
        now: request.expires_at,
        ..f.adapter()
    }
    .adapt_waiting();
    assert!(expired[0].replies.is_empty());
    assert!(expired[0].feedback.as_ref().unwrap().contains("deadline"));
    let bad = Index {
        approvals: vec![Approval {
            actor_id: f.ids["web"],
            ..request.clone()
        }],
        ..f.index.clone()
    };
    let invalid = Adapter {
        index: &bad,
        ..f.adapter()
    }
    .adapt_waiting();
    assert!(invalid[0].problem.is_some() && invalid[0].replies.is_empty());
    let log = f.adapter().adapt_issue(&f.details[&f.claim], false).0.log;
    assert_eq!(
        kinds(&log.items)
            .iter()
            .filter(|&&key| key == request.id.to_string())
            .count(),
        1
    );
    let row = msg(log.items.last().unwrap());
    assert_eq!(row.code.as_ref(), Some(&request.summary));
    assert_eq!(ids(&row.replies), ["allow_once", "deny"]);
    f.progress.get_mut(&request.run_id).unwrap().approvals = vec![Approval {
        decision: Some("deny".into()),
        ..request.clone()
    }];
    let rows = f.adapter().adapt_waiting();
    assert!(rows[0].feedback.as_ref().unwrap().contains("You denied"));
    assert!(rows[0].replies.is_empty());
    f.index.approvals.clear();
    let log = f.adapter().adapt_issue(&f.details[&f.claim], false).0.log;
    let row = msg(log.items.last().unwrap());
    assert!(row.feedback.as_ref().unwrap().contains("You denied"));
    assert!(row.replies.is_empty());
}

#[test]
fn room_turns_own_cards_once_even_when_only_message_page_remains() {
    let mut f = fixture();
    let mut home = f.home().clone();
    home.thread.attempts.items.clear();
    let room = f.adapter().adapt_room(&home, Some(f.work));
    assert_eq!(room.place, "desktop · on");
    assert_eq!(room.live.as_deref(), Some("Tansy is working"));
    let items = &room.items;
    let first = msg(&items[0]);
    let lead = room.coordinator.unwrap();
    assert_eq!(first.from.name, "Mina");
    assert_eq!(first.to.len(), 1);
    assert_eq!(first.to[0].id, lead.id);
    assert!(first.replies.is_empty());
    let second = msg(&items[1]);
    assert!(second.to.is_empty());
    assert_eq!(second.initiated_by.as_ref().unwrap().name, "Mina");
    assert_eq!(
        second
            .issues
            .iter()
            .map(|i| (i.number, i.current))
            .collect::<Vec<_>>(),
        [(12, true), (14, false)]
    );
    assert_eq!(second.issues[0].opened_by.id, lead.id);
    assert_eq!(second.issues[0].initiated_by.name, "Mina");
    assert_eq!(
        msg(&items[3])
            .issues
            .iter()
            .map(|i| i.number)
            .collect::<Vec<_>>(),
        [15]
    );
    let review = msg(&items[4]);
    assert_eq!(review.source.as_ref().unwrap().id, f.review.to_string());
    assert_eq!(review.from.name, "Sorrel");
    assert_eq!(
        text(&review.body),
        f.details[&f.review].thread.messages.items[0].body
    );
    assert_eq!(ids(&review.replies), ["mark_done", "open"]);
    assert_eq!(msg(&items[5]).source.as_ref().unwrap().number, 14);
    assert_eq!(
        msg(&items[5]).code.as_ref(),
        Some(&f.index.approvals[0].summary)
    );
    assert_eq!(items.len(), 6);
    home.thread.messages.items.push(model::Message {
        id: id("new"),
        delivery_run_id: None,
        delivery: "missed".into(),
        ..home.thread.messages.items[0].clone()
    });
    let room = f.adapter().adapt_room(&home, None);
    assert!(
        msg(&room.items[5])
            .delivery
            .as_ref()
            .unwrap()
            .contains("Not delivered")
    );
    assert_eq!(ids(&msg(&room.items[5]).replies), ["create_issue"]);
    f.index.issues_partial = true;
    assert!(
        msg(&f.adapter().adapt_room(&home, None).items[5])
            .replies
            .is_empty()
    );
}

#[test]
fn primary_answer_keeps_its_display_id_across_room_and_issue_polls() {
    let mut f = fixture();
    let mut home = f.home().clone();
    let saved = home.thread.messages.items.remove(3);
    let run = &mut home.thread.attempts.items[1];
    let run_id = run.id;
    run.status = "running".into();
    run.ended_at = None;
    f.progress
        .entry(run_id)
        .or_default()
        .events
        .push(model::Event {
            seq: 1,
            event: Step::TextDelta {
                text: "Starting".into(),
            },
        });
    let room = f.adapter().adapt_room(&home, None);
    let before = room
        .items
        .iter()
        .find(|r| r.display_id() == run_id.to_string())
        .unwrap();
    assert!(msg(before).streaming);
    let room = f.adapter().adapt_room(f.home(), None);
    let mut after = room
        .items
        .iter()
        .filter(|r| r.display_id() == before.display_id());
    let answer = msg(after.next().unwrap());
    assert!(!answer.streaming);
    assert_eq!(answer.id, saved.id.to_string());
    assert!(after.next().is_none());

    let review = &f.details[&f.review];
    let mut work = review.clone();
    let result = work.thread.messages.items.remove(0);
    work.thread
        .activity
        .items
        .retain(|a| a.action != "run_finished");
    let run = work.issue.latest_run.as_mut().unwrap();
    run.status = "running".into();
    run.ended_at = None;
    let run_id = run.id;
    f.progress
        .entry(run_id)
        .or_default()
        .events
        .push(model::Event {
            seq: 1,
            event: Step::TextDelta {
                text: "Working".into(),
            },
        });
    let (_, before) = f.adapter().adapt_issue(&work, true);
    let preview = msg(before.items.last().unwrap());
    assert!(preview.streaming);
    let (after, quick) = f.adapter().adapt_issue(review, true);
    for rows in [&after.log.items, &quick.items] {
        let answer = msg(rows.last().unwrap());
        assert_eq!(answer.display_id(), preview.display_id());
        assert_eq!(answer.id, result.id.to_string());
        assert!(!answer.streaming);
    }
}

#[test]
fn streaming_resets_and_excludes_progress_usage_and_model_fields() {
    let mut f = fixture();
    let mut home = f.home().clone();
    home.department.coordinator_config = Some(model::Selection {
        provider: "openai".into(),
        model: "hidden-model".into(),
    });
    let work = &f.details[&f.work];
    let run = work.issue.latest_run.as_ref().unwrap();
    let progress = f.progress.get_mut(&run.id).unwrap();
    progress.history_lost = true;
    for (seq, event) in [
        (
            11,
            Step::TextDelta {
                text: "discarded".into(),
            },
        ),
        (
            12,
            Step::Usage {
                input_tokens: 123456,
                output_tokens: 654321,
            },
        ),
        (
            13,
            Step::TurnStarted {
                can_steer: false,
                history_lost: true,
            },
        ),
        (
            14,
            Step::TextDelta {
                text: "Hello".into(),
            },
        ),
    ] {
        progress.events.push(model::Event { seq, event });
    }
    let page = f.adapter().adapt_issue(work, false);
    let last = msg(page.0.log.items.last().unwrap());
    assert!(last.streaming);
    assert_eq!(text(&last.body), "Hello");
    assert!(page.0.log.load.notices[0].text.contains("previous session"));
    let room = f.adapter().adapt_room(&home, None);
    let groups = f.adapter().group_issues(None, None, false);
    let all = format!("{page:?}{room:?}{groups:?}");
    assert!(
        !regex::Regex::new(
            r"discarded|hidden-model|123456|654321|Reading the event journal|cargo test|\bEdit\b"
        )
        .unwrap()
        .is_match(&all)
    );
}

#[test]
fn issue_streams_follow_activity_order_count_only_comments_and_keep_results_in_log() {
    let f = fixture();
    let mut work = f.details[&f.work].clone();
    let thread = &mut work.thread;
    let original = thread.messages.items[0].clone();
    let comment = model::Message {
        id: id("comment"),
        stream: Some("comments".into()),
        created_at: 1,
        delivery: "none".into(),
        delivery_run_id: None,
        ..original.clone()
    };
    let agent = model::Message {
        id: id("agent"),
        actor: work.issue.worker.clone().unwrap(),
        created_at: 0,
        ..comment.clone()
    };
    let log = model::Message {
        id: id("log"),
        stream: Some("log".into()),
        delivery: "queued".into(),
        ..original.clone()
    };
    let posted = thread.activity.items.last().unwrap().clone();
    for (key, action, after) in [
        ("1", &*posted.action, Some(comment.id.to_string())),
        ("2", "status_changed", Some("in_review".into())),
        ("3", &posted.action, Some(agent.id.to_string())),
        ("4", &posted.action, Some(log.id.to_string())),
        ("5", "run_stopping", posted.after.clone()),
        ("6", "machine_revoked", posted.after.clone()),
    ] {
        thread.activity.items.push(model::Activity {
            id: id(key),
            action: action.into(),
            after,
            ..posted.clone()
        })
    }
    thread.messages.items.extend([comment, agent, log]);
    let page = f.adapter().adapt_issue(&work, false).0;
    assert_eq!(page.comments, 2);
    let activity = &page.activity.items;
    assert_eq!(
        kinds(activity),
        [
            "created",
            "started",
            &id("comment").to_string(),
            "status",
            &id("agent").to_string()
        ]
    );
    assert!(event(&activity[1]).text.contains("Tansy"));
    assert_eq!(event(&activity[3]).status.as_deref(), Some("in_review"));
    let log = &page.log.items;
    assert_eq!(
        kinds(log),
        [
            "started",
            &original.id.to_string(),
            &id("log").to_string(),
            "stopped",
            "other"
        ]
    );
    assert_eq!(
        msg(&log[1])
            .to
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["Tansy"]
    );
    assert!(msg(&log[1]).delivery.is_none());
    assert_eq!(
        msg(&log[2]).delivery.as_deref(),
        Some("Queued for the next turn")
    );
    let mut review = f.details[&f.review].clone();
    review.thread.messages.items[0].stream = Some("comments".into());
    let result = &review.thread.messages.items[0];
    let (reviewed, quick) = f
        .adapter()
        .issue_from(&review, true, Some(f.adapter().href("issues")));
    assert_eq!(reviewed.comments, 0);
    let last = msg(reviewed.log.items.last().unwrap());
    assert_eq!(last.id, result.id.to_string());
    assert_eq!(text(&last.body), result.body);
    assert!(last.to.is_empty());
    assert_eq!(ids(&last.replies), ["mark_done", "open"]);
    assert_eq!(reviewed.close_href, format!("#/{}/issues", f.workspace));
    assert_eq!(
        reviewed.log_href,
        format!(
            "#/{}/issue/{}/{}/log",
            f.workspace, review.issue.department_id, f.review
        )
    );
    assert_eq!(
        format!("{:?}", quick.items),
        format!("{:?}", reviewed.log.items)
    );
    assert_eq!(quick.detail_href, reviewed.activity_href);
    assert_eq!(reviewed.title.value, review.issue.title);
    assert!(!reviewed.title.on_change && reviewed.title.problem.is_none());
    let props = &reviewed.properties;
    assert_eq!(props.status.value, "in_review");
    assert_eq!(
        props.worker.as_ref().unwrap().id,
        reviewed.issue.worker.as_ref().unwrap().id
    );
    assert_eq!(props.room.name, "Backend");
    assert_eq!(
        props.room.href,
        format!("#/{}/home/{}", f.workspace, f.ids["backend"])
    );
    // The original server fixture has no optional fields.
    assert_eq!(props.priority.as_ref().unwrap().value, "none");
    let labels = props.labels.as_ref().unwrap();
    assert!(labels.field.value.is_empty() && labels.known.is_empty());
    assert!(props.related.as_ref().unwrap().items.is_empty());
    assert_eq!(
        props
            .facts
            .iter()
            .map(|fact| (fact.label.as_str(), fact.value.as_str()))
            .collect::<Vec<_>>(),
        [
            ("Repository", "orders-api"),
            ("Branch", review.branch.as_deref().unwrap()),
            ("Machine", "desktop")
        ]
    );
    assert_eq!(
        ids(&reviewed.actions),
        ["mark_done", "start", "start_fresh"]
    );
    assert!(
        reviewed
            .actions
            .last()
            .unwrap()
            .confirm
            .as_ref()
            .unwrap()
            .body
            .contains("Sorrel")
    );
}

#[test]
fn scalar_mentions_distinguish_departments_but_only_the_delivery_run_receives_log_input() {
    let f = fixture();
    let mut work = f.details[&f.work].clone();
    let m = &mut work.thread.messages.items[0];
    let worker = work.issue.worker.as_ref().unwrap();
    let lead = &f.home().department.coordinator;
    m.body = "👋 @a @b @a @c".into();
    m.mentions = [
        (2, 4, worker.id, worker.name.as_str(), "worker"),
        (5, 7, lead.id, lead.name.as_str(), "coordinator"),
        (8, 10, worker.id, &worker.name, "worker"),
        (11, 13, lead.id, "개발", "department"),
    ]
    .into_iter()
    .map(|(start, end, actor_id, name, kind)| model::Mention {
        start,
        end,
        actor_id,
        name: name.into(),
        kind: kind.into(),
    })
    .collect();
    m.delivery = "included".into();
    let page = Adapter {
        ko: true,
        ..f.adapter()
    }
    .adapt_issue(&work, false)
    .0;
    let input = msg(&page.log.items[1]);
    assert_eq!(
        input.to.iter().map(|p| p.id.clone()).collect::<Vec<_>>(),
        [worker.id.to_string()]
    );
    assert_eq!(
        input
            .body
            .iter()
            .map(|p| match p {
                TextPart::Text(s) => ("", s.as_str()),
                TextPart::Mention { mention } => (&*mention.kind, &*mention.name),
            })
            .collect::<Vec<_>>(),
        [
            ("", "👋 "),
            ("worker", "Tansy"),
            ("", " "),
            ("coordinator", "Backend"),
            ("", " "),
            ("worker", "Tansy"),
            ("", " "),
            ("department", "개발")
        ]
    );
    assert!(input.delivery.is_none());
    assert!(page.log.live.as_ref().unwrap().contains("일하는 중"));
    assert_eq!(page.properties.facts[0].label, "저장소");

    let note = &mut work.thread.messages.items[0];
    note.delivery = "none".into();
    note.delivery_run_id = None;
    let page = f.adapter().adapt_issue(&work, true).0;
    assert!(msg(&page.log.items[1]).to.is_empty());
}

#[test]
fn before_activity_window_input_keeps_original_worker_after_replacement() {
    let f = fixture();
    let mut review = f.details[&f.review].clone();
    let work = &f.details[&f.work];
    let previous = review.issue.latest_run.as_ref().unwrap();
    let input = model::Message {
        delivery_run_id: Some(previous.id),
        ..work.thread.messages.items[0].clone()
    };
    review.thread.messages.items.insert(0, input.clone());
    review.thread.activity.items = vec![review.thread.activity.items.pop().unwrap()];
    review.issue.worker = work.issue.worker.clone();
    review.issue.latest_run = work.issue.latest_run.clone();
    review.issue.status = "in_progress".into();
    let log = f.adapter().adapt_issue(&review, false).0.log;
    assert_eq!(log.items.len(), 2);
    assert_eq!(msg(&log.items[0]).id, input.id.to_string());
    assert_eq!(
        msg(&log.items[0])
            .to
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["Sorrel"]
    );
    assert_eq!(msg(&log.items[1]).from.name, "Sorrel");
    assert!(msg(&log.items[1]).replies.is_empty());
    assert_eq!(log.live.as_deref(), Some("Tansy is working"));
}

#[test]
fn stale_review_cannot_finish_new_run_and_revoked_machine_cannot_continue() {
    let mut f = fixture();
    let mut work = f.details[&f.work].clone();
    f.details.get_mut(&f.review).unwrap().issue.latest_run = work.issue.latest_run.clone();
    let row = f
        .adapter()
        .adapt_waiting()
        .into_iter()
        .find(|r| r.id == f.review.to_string())
        .unwrap();
    assert_eq!(ids(&row.replies), ["mark_done", "open"]);
    assert!(row.replies[0].disabled && !row.replies[1].disabled);
    assert_eq!(text(&row.says), "Ready for your review");
    f.index.machines[0].status = "revoked".into();
    let run = work.issue.latest_run.as_mut().unwrap();
    run.status = "failed".into();
    run.ended_at = Some(f.now);
    f.index.issues[2] = work.issue.clone();
    f.details.insert(f.work, work.clone());
    let rows = f.adapter().adapt_waiting();
    assert_eq!(
        ids(&rows
            .iter()
            .find(|r| r.id == f.work.to_string())
            .unwrap()
            .replies),
        ["open"]
    );
    assert!(f.adapter().adapt_issue(&work, false).1.actions.is_empty());
}

#[test]
fn localized_wakeups_offline_machines_and_provider_failures() {
    let mut f = fixture();
    let mut home = f.home().clone();
    let run = &mut home.thread.attempts.items[0];
    run.status = "failed".into();
    let run_id = run.id;
    home.thread.messages.items[1].body = "API key rejected. API 키가 거부되었습니다.".into();
    f.index.machines[0].status = "offline".into();
    home.pending_wakeup = Some(model::Wakeup {
        request_id: id("pending"),
        daemon_id: f.index.machines[0].id,
        ended_at: None,
        outcome: None,
        run_id: None,
    });
    let room = Adapter {
        ko: true,
        ..f.adapter()
    }
    .adapt_room(&home, None);
    assert_eq!(room.place, "desktop · 꺼짐");
    assert_eq!(
        room.load
            .notices
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
        ["offline", &id("pending").to_string()]
    );
    assert_eq!(
        room.load.notices[1].action.as_ref().unwrap().id,
        "cancel_wakeup"
    );
    let result = msg(&room.items[1]);
    assert!(text(&result.body).contains("설정에서 키를 교체"));
    assert_eq!(result.link.as_ref().unwrap().label, "부서 설정");
    home.last_wakeup = Some(model::Wakeup {
        outcome: Some("fired".into()),
        ended_at: Some(f.now),
        run_id: Some(run_id),
        ..home.pending_wakeup.take().unwrap()
    });
    assert_eq!(
        event(&f.adapter().adapt_room(&home, None).items[1]).kind,
        "started"
    );
}

#[test]
fn issue_panes_reject_conflicts_and_reflect_decisions() {
    let mut f = fixture();
    let a = f.index.approvals[0].clone();
    f.progress.get_mut(&a.run_id).unwrap().approvals[0]
        .summary
        .push('!');
    let (page, quick) = f
        .adapter()
        .issue_panes(&f.details[&f.claim], None, true)
        .unwrap();
    assert!(page.log.load.problem.is_some());
    assert!(
        quick
            .items
            .iter()
            .all(|m| !matches!(m,TimelineItem::Message(m) if !m.replies.is_empty()))
    );
    let mut f = fixture();
    f.receipts.insert(
        a.id,
        Approval {
            decision: Some("deny".into()),
            ..a
        },
    );
    let (page, quick) = f
        .adapter()
        .issue_panes(&f.details[&f.claim], None, true)
        .unwrap();
    assert_eq!(page.issue.status, "waiting_machine");
    assert_eq!(quick.issue.status, "waiting_machine");
}

#[test]
fn earlier_approvals_page_uses_last_eight_ended_uncached_runs() {
    let mut f = fixture();
    let mut detail = f.details[&f.claim].clone();
    let current = detail.issue.latest_run.as_ref().unwrap();
    let mut past = current.clone();
    past.status = "succeeded".into();
    past.ended_at = Some(f.now);
    let ids: Vec<_> = (1..=10).map(Uuid::from_u128).collect();
    detail.thread.attempts.items = ids
        .iter()
        .map(|id| Run {
            id: *id,
            ..past.clone()
        })
        .collect();
    detail.thread.attempts.items.push(current.clone());
    let selected = earlier_approvals(&detail.thread, Some(current), &f.progress);
    assert_eq!(selected, ids[2..]);
    let (page, quick) = f.adapter().issue_panes(&detail, None, true).unwrap();
    assert_eq!(
        page.log.load.earlier.last().unwrap().label,
        "Earlier approvals"
    );
    assert_eq!(quick.load.earlier.last().unwrap().id, "approvals");
    assert!(
        !page
            .activity
            .load
            .earlier
            .iter()
            .any(|e| e.id == "approvals")
    );
    for id in selected {
        f.progress.entry(id).or_default().history_loaded = true;
    }
    let mut history = f.index.approvals[0].clone();
    history.id = id("past decision");
    history.run_id = ids[0];
    history.decision = Some("deny".into());
    f.progress
        .entry(ids[0])
        .or_default()
        .approvals
        .push(history.clone());
    assert_eq!(
        earlier_approvals(&detail.thread, Some(current), &f.progress),
        [ids[1]]
    );
    let page = f.adapter().issue_panes(&detail, None, true).unwrap().0;
    let old = page
        .log
        .items
        .iter()
        .find_map(|row| match row {
            TimelineItem::Message(m) if m.id == history.id.to_string() => Some(m),
            _ => None,
        })
        .unwrap();
    assert!(old.replies.is_empty());
    assert!(old.feedback.as_ref().unwrap().contains("You denied"));
    // Pending requests must not satisfy the all-decided cache rule.
    f.progress.get_mut(&ids[0]).unwrap().approvals[0].decision = None;
    assert_eq!(
        earlier_approvals(&detail.thread, Some(current), &f.progress),
        ids[..2]
    );
}

#[test]
fn room_history_excludes_its_latest_run_and_caches_empty_pages() {
    let mut f = fixture();
    let home = f.home().clone();
    let attempts = &home.thread.attempts.items;
    assert_eq!(
        earlier_approvals(&home.thread, attempts.last(), &f.progress),
        [attempts[0].id]
    );
    let room = Adapter {
        ko: true,
        ..f.adapter()
    }
    .adapt_room(&home, None);
    assert_eq!(room.load.earlier.last().unwrap().label, "이전 승인");
    f.progress.entry(attempts[0].id).or_default().history_loaded = true;
    let room = f.adapter().adapt_room(&home, None);
    assert!(!room.load.earlier.iter().any(|e| e.id == "approvals"));
}

fn calls() -> [model::AgentCall; 3] {
    use model::{AgentCall, CallActor, CallIssue, CallState};
    let actor = |name: &str, kind: &str| CallActor {
        id: id(name),
        name: name.into(),
        kind: kind.into(),
    };
    let lead = actor("Cora", "coordinator");
    let worker = actor("Juniper", "worker");
    let ask = AgentCall {
        id: "ask/1".into(),
        exchange_id: id("question"),
        message_id: id("m1"),
        sender: worker.clone(),
        target: Some(lead.clone()),
        issue: CallIssue {
            id: id("first"),
            number: 5,
            title: "Claim".into(),
        },
        body: "👋 @Cora".into(),
        mentions: vec![model::Mention {
            start: 2,
            end: 7,
            kind: lead.kind.clone(),
            actor_id: lead.id,
            name: lead.name.clone(),
        }],
        state: CallState::Delivered,
        created_at: 1,
    };
    let forward = AgentCall {
        id: "forward+2".into(),
        message_id: id("m2"),
        sender: lead,
        target: Some(actor("Tansy", "worker")),
        issue: CallIssue {
            id: id("second"),
            number: 7,
            title: "Resume".into(),
        },
        body: "Can you check?".into(),
        mentions: vec![],
        created_at: 2,
        ..ask.clone()
    };
    let answer = AgentCall {
        id: "answer:3".into(),
        message_id: id("m3"),
        target: Some(worker),
        issue: ask.issue.clone(),
        body: "Yes".into(),
        created_at: 3,
        ..forward.clone()
    };
    [answer, forward, ask]
}

fn fold(items: &[TimelineItem]) -> &Exchange {
    let [TimelineItem::Exchange(e)] = items else {
        panic!("expected one exchange, got {items:?}")
    };
    e
}

#[test]
fn room_exchanges_replace_messages_without_reordering_the_transcript() {
    let f = fixture();
    let mut calls = calls();
    let home = f.home();
    let d = home.department.id;
    let mut normal = f.adapter().adapt_room(home, None).items;
    let replaced = &home.thread.messages.items[1];
    calls[0].message_id = replaced.id;
    calls[0].created_at = home.thread.messages.items[2].created_at;
    let room = f.adapter().room_page(home, None, 1, &calls);
    normal.retain(|item| !matches!(item,TimelineItem::Message(m) if m.id==replaced.id.to_string()));
    let mut expected = kinds(&normal);
    let third = home.thread.messages.items[2].id.to_string();
    let at = expected.iter().position(|id| *id == third).unwrap() + 1;
    let exchange_id = format!("exchange-{}", calls[0].exchange_id);
    expected.insert(at, &exchange_id);
    assert_eq!(kinds(&room.items), expected);
    let e = fold(&room.items[at..=at]);
    assert_eq!(e.summary, "Cora passed Juniper’s question to Tansy");
    assert_eq!(
        e.people.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["Juniper", "Cora", "Tansy"]
    );
    assert_eq!(
        e.lines.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(),
        ["ask/1", "forward+2", "answer:3"]
    );
    assert_eq!(
        e.lines[1].issue.href,
        format!("#/{}/home/{d}/issue/{}", f.workspace, id("second"))
    );
    assert!(
        matches!(e.lines[0].body.as_slice(),[TextPart::Text(t),TextPart::Mention{mention}] if t=="👋 " && mention.name=="Cora")
    );
}

#[test]
fn summaries_distinguish_forwards_replies_pending_and_missed_calls() {
    use model::CallState;
    let f = fixture();
    let [answer, mut forward, mut ask] = calls();
    let summary = |calls: &[model::AgentCall], ko| {
        let items = Adapter { ko, ..f.adapter() }.room_timeline(vec![], calls, id("dept"));
        fold(&items).summary.clone()
    };
    assert_eq!(
        summary(std::slice::from_ref(&ask), false),
        "Juniper asked Cora"
    );
    assert_eq!(
        summary(std::slice::from_ref(&forward), true),
        "Cora가 Tansy에게 메시지를 보냈어요"
    );
    assert_eq!(
        summary(&[answer.clone(), ask.clone()], false),
        "Cora answered Juniper"
    );
    assert_eq!(
        summary(&[forward.clone(), ask.clone()], true),
        "Juniper가 물어본 것을 Cora가 Tansy에게 전했어요"
    );
    assert_eq!(
        summary(&[answer, ask.clone(), forward.clone()], false),
        "Cora · Tansy · Juniper"
    );
    ask.state = CallState::Pending;
    assert_eq!(
        summary(&[forward.clone(), ask.clone()], false),
        "Pending delivery · Juniper · Cora · Tansy"
    );
    forward.state = CallState::Missed;
    forward.target = None;
    assert_eq!(
        summary(&[forward.clone(), ask.clone()], true),
        "미전달 · Cora → 배정된 작업자 없음 #7"
    );
    ask.state = CallState::Missed;
    let items = f
        .adapter()
        .room_timeline(vec![], &[forward, ask], id("dept"));
    let e = fold(&items);
    assert_eq!(
        e.summary,
        "Missed call · Juniper → Cora #5 · Missed call · Cora → No worker assigned #7"
    );
    assert_eq!(e.lines.len(), 1);
}

#[test]
fn owner_activity_calls_fold_by_message_alongside_agent_calls() {
    let f = fixture();
    let [_, forward, ask] = calls();
    let owner = id("owner");
    let comment = model::AgentCall {
        id: "comment.1".into(),
        sender: model::CallActor {
            id: owner,
            name: "Mina".into(),
            kind: "human".into(),
        },
        exchange_id: id("comment"),
        message_id: id("comment"),
        created_at: 2,
        ..ask.clone()
    };
    let other = model::AgentCall {
        id: "comment.2".into(),
        target: forward.target,
        ..comment.clone()
    };
    let mut page = model::CallHistory {
        items: vec![other, comment, ask],
        ..Default::default()
    };
    assert!(page.valid(owner, None));
    let items = f.adapter().room_timeline(vec![], &page.items, id("dept"));
    assert_eq!(items.len(), 2);
    assert_eq!(fold(&items[..1]).summary, "Juniper asked Cora");
    let lines = &fold(&items[1..]).lines;
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].from.kind, "human");
    assert_eq!(lines[0].issue.number, 5);
    assert_eq!(lines[0].to.name, "Cora");
    assert_eq!(lines[1].to.name, "Tansy");

    assert!(!page.valid(id("other-owner"), None));
    page.items[0].target = Some(page.items[0].sender.clone());
    assert!(!page.valid(owner, None));
    page.items[0].target.as_mut().unwrap().id = id("other-human");
    assert!(!page.valid(owner, None));
    page.items.remove(0);
    page.items[0].sender.name = " ".into();
    assert!(!page.valid(owner, None));
}

#[test]
fn room_uses_explicit_recipients_and_only_falls_back_for_bound_input() {
    use model::{CallState, Recipient};
    let f = fixture();
    let [_, forward, ask] = calls();
    let mut home = f.home().clone();
    let row = |home: &Home| {
        let room = f.adapter().adapt_room(home, None);
        msg(&room.items[0]).clone()
    };
    assert_eq!(row(&home).to[0].name, "Backend");
    let input = &mut home.thread.messages.items[0];
    input.delivery = "none".into();
    input.delivery_run_id = None;
    input.addressed_to.push(Recipient {
        actor: forward.target,
        state: CallState::Delivered,
    });
    let sent = row(&home);
    assert_eq!(sent.to.len(), 1);
    assert_eq!(sent.to[0].name, "Tansy");
    assert!(sent.delivery.is_none());
    home.thread.messages.items[0].addressed_to.push(Recipient {
        actor: ask.target,
        state: CallState::Missed,
    });
    let mixed = row(&home);
    assert_eq!(mixed.to.len(), 2);
    assert_eq!(mixed.delivery.as_deref(), Some("Cora · Missed call"));
    home.thread.messages.items[0].addressed_to.clear();
    assert!(row(&home).to.is_empty());
}

#[test]
fn explicit_issue_recipients_override_human_inference_and_label_each_failure() {
    use model::{CallState, Recipient};
    let f = fixture();
    let [answer, forward, _] = calls();
    let mut detail = f.details[&f.work].clone();
    let recipients = vec![
        Recipient {
            actor: answer.target,
            state: CallState::Delivered,
        },
        Recipient {
            actor: forward.target,
            state: CallState::Pending,
        },
        Recipient {
            actor: None,
            state: CallState::Missed,
        },
    ];
    detail.thread.messages.items[0].addressed_to = recipients;
    assert!(detail.thread.valid_recipients(id("owner")));
    assert!(!detail.thread.valid_recipients(id("Juniper")));
    let page = f.adapter().adapt_issue(&detail, true).0;
    let row = msg(&page.log.items[1]);
    assert_eq!(
        row.to.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["Juniper", "Tansy"]
    );
    assert_eq!(
        row.delivery.as_deref(),
        Some("Tansy · Pending delivery · Missed call")
    );
    detail.thread.messages.items[0].addressed_to.remove(0);
    detail.thread.messages.items[0].addressed_to.pop();
    let page = Adapter {
        ko: true,
        ..f.adapter()
    }
    .adapt_issue(&detail, true)
    .0;
    assert_eq!(
        msg(&page.log.items[1]).delivery.as_deref(),
        Some("전달 대기 중")
    );
}

#[test]
fn opaque_call_cursors_preserve_delivery_identity_and_reject_invalid_routes() {
    let owner = id("owner");
    let mut page = model::CallHistory {
        items: calls().into(),
        next_before: Some("ask/1".into()),
        oldest: None,
    };
    assert!(page.valid(owner, None));
    assert!(!page.valid(owner, Some("forward+2")));
    assert!(!page.valid(id("Cora"), None));
    page.next_before = Some("answer:3".into());
    assert!(!page.valid(owner, None));
    page.next_before = None;
    page.items[2].mentions[0].start = 3;
    assert!(!page.valid(owner, None));
    page.items.pop();
    page.items[0].target = None;
    assert!(!page.valid(owner, None));
    page.items[0].state = model::CallState::Missed;
    assert!(page.valid(owner, None));
    page.items.push(page.items[0].clone());
    assert!(!page.valid(owner, None));
}

#[test]
fn room_and_activity_follow_resolved_mentions_except_for_held_notes() {
    let f = fixture();
    let adapter = f.adapter();
    let issue = &f.details[&f.work].issue;
    let comments =
        |draft, held, retry| adapter.issue_composer(issue, Stream::Comments, draft, held, retry);
    for (body, expected) in [
        ("Hello", "To Backend. Mention @Tansy to reach the worker."),
        ("@Tansy!", "To Tansy."),
        ("@Tansy @Backend @Tansy", "To Backend, Tansy."),
    ] {
        let (props, payload) = comments(body, false, None);
        assert_eq!(props.note.as_deref(), Some(expected));
        assert_eq!(payload["action"], "comment");
        assert_eq!(payload["stream"], "comments");
    }
    assert_eq!(comments("@Tansy", true, None).1["action"], "thread_comment");
    assert_eq!(
        comments("Hello", false, Some("thread_comment")).1["action"],
        "thread_comment"
    );
    assert_eq!(
        comments("Hello", true, Some("comment")).1["action"],
        "comment"
    );
    let (room, _) = adapter.room_composer(f.home(), "@Tansy @Juniper @Clover");
    assert_eq!(room.note.as_deref(), Some("To Juniper, Tansy"));
    assert_eq!(room.mentions.len(), room.recipients.len());
    assert!(room.mentions.iter().any(|p| p.name == "Tansy"));
    let ko = Adapter {
        ko: true,
        ..adapter
    };
    assert_eq!(
        ko.room_composer(f.home(), "@Backend @Tansy")
            .0
            .note
            .as_deref(),
        Some("Backend, Tansy에게 전달")
    );
}

#[test]
fn only_adjacent_title_edits_by_one_actor_fold_even_across_equal_timestamps() {
    let f = fixture();
    let mut work = f.details[&f.work].clone();
    let actor = work.issue.initiated_by.clone();
    let rows = &mut work.thread.activity.items;
    for (key, action, title) in [
        ("earliest", "title_changed", Some("Earliest")),
        ("first", "title_changed", Some("First")),
        ("second", "title_changed", Some("Second")),
        ("third", "title_changed", Some("Third")),
        ("body", "body_changed", None),
        ("last", "title_changed", Some("Last")),
    ] {
        let mut editor = actor.clone();
        if key == "third" {
            editor.id = id("another");
        }
        rows.push(model::Activity {
            id: id(key),
            action: action.into(),
            actor: editor,
            initiated_by: actor.clone(),
            run_id: None,
            created_at: if key == "earliest" {
                f.now - 10_000
            } else {
                f.now
            },
            before: None,
            after: title.map(str::to_owned),
        });
    }
    let page = f.adapter().adapt_issue(&work, false).0;
    let edits: Vec<_> = page
        .activity
        .items
        .iter()
        .map(event)
        .filter(|e| e.kind == "edited")
        .map(|e| e.id.clone())
        .collect();
    assert_eq!(
        edits,
        ["second", "third", "body", "last"].map(|key| id(key).to_string())
    );
    assert_eq!(page.comments, 0);
}

#[test]
fn field_changes_only_appear_in_activity_in_the_display_language() {
    let f = fixture();
    let mut work = f.details[&f.work].clone();
    let actor = work.issue.initiated_by.clone();
    let changes = [
        (
            "title_changed",
            Some("Old"),
            Some("Reconnect"),
            "edited",
            "changed the title to “Reconnect”",
            "제목을 바꿨어요 · Reconnect",
        ),
        (
            "body_changed",
            None,
            None,
            "edited",
            "edited the description",
            "설명을 수정했어요",
        ),
        (
            "priority_changed",
            Some("none"),
            Some("high"),
            "priority",
            "changed priority to High",
            "우선순위를 높음으로 바꿨어요",
        ),
        (
            "label_added",
            None,
            Some("검토"),
            "label",
            "added the “검토” label",
            "‘검토’ 라벨을 추가했어요",
        ),
        (
            "label_removed",
            Some("검토"),
            None,
            "label",
            "removed the “검토” label",
            "‘검토’ 라벨을 뺐어요",
        ),
        (
            "relation_added",
            None,
            Some("#14 Return 409"),
            "relation",
            "linked #14 Return 409",
            "관련 이슈를 추가했어요 · #14 Return 409",
        ),
        (
            "relation_removed",
            Some("#14 Return 409"),
            None,
            "relation",
            "unlinked #14 Return 409",
            "관련 이슈를 뺐어요 · #14 Return 409",
        ),
    ];
    let original = f.adapter().adapt_issue(&work, false).0;
    for (action, before, after, ..) in changes {
        work.thread.activity.items.push(model::Activity {
            id: id(action),
            actor: actor.clone(),
            initiated_by: actor.clone(),
            run_id: None,
            created_at: f.now,
            action: action.into(),
            before: before.map(str::to_owned),
            after: after.map(str::to_owned),
        });
    }
    for ko in [false, true] {
        let page = Adapter { ko, ..f.adapter() }.adapt_issue(&work, false).0;
        assert_eq!(page.comments, 0);
        assert_eq!(kinds(&page.log.items), kinds(&original.log.items));
        let added = &page.activity.items[original.activity.items.len()..];
        assert_eq!(added.len(), changes.len());
        for (change, (.., kind, en, kr)) in added.iter().map(event).zip(changes) {
            assert_eq!(change.kind, kind);
            assert_eq!(
                change.text,
                if ko {
                    format!("사용자 · Mina님이 {kr}")
                } else {
                    format!("human · Mina {en}")
                }
            );
        }
    }
}

#[test]
fn closed_issue_fields_stay_visible_and_only_status_can_change() {
    let f = fixture();
    let mut detail = f.details[&f.work].clone();
    detail.issue.priority = Some("high".into());
    detail.labels = Some(vec!["Review".into()]);
    detail.known_labels = Some(vec!["Review".into(), "Backlog".into()]);
    detail.related = Some(vec![f.details[&f.review].issue.clone()]);
    for status in ["done", "canceled", "open"] {
        detail.issue.status = status.into();
        let (page, _) = f.adapter().issue_panes(&detail, None, false).unwrap();
        let editable = status == "open";
        assert_eq!(page.title.on_change, editable);
        assert_eq!(page.description.on_change, editable);
        assert!(page.properties.status.on_change);
        let priority = page.properties.priority.unwrap();
        assert_eq!(priority.on_change, editable);
        assert_eq!(priority.value, "high");
        let labels = page.properties.labels.unwrap();
        assert_eq!(labels.field.on_change, editable);
        assert_eq!(labels.known, ["Review", "Backlog"]);
        assert_eq!(labels.field.value, ["Review"]);
        let related = page.properties.related.unwrap();
        assert_eq!(related.on_add, editable);
        assert_eq!(related.on_remove, editable);
        assert_eq!(related.items[0].number, 9);
        assert!(!related.items[0].state.starts_with("Backend · "));
    }
}

#[test]
fn candidates_exclude_existing_links_and_self_before_limiting_and_show_other_rooms() {
    let f = fixture();
    let mut detail = f.details[&f.work].clone();
    detail.related = Some(vec![f.details[&f.review].issue.clone()]);
    let mut items = f.index.issues.clone();
    let adapter = f.adapter();
    let (found, partial) = adapter.issue_candidates(&detail, &items, false);
    assert!(!partial);
    assert_eq!(
        found.iter().map(|i| i.number).collect::<Vec<_>>(),
        [15, 14, 6, 4, 7]
    );
    assert!(found[2].state.starts_with("Web · "));
    assert!(found[2].href.ends_with(&format!(
        "/issue/{}/{}",
        found[2].department_id, found[2].id
    )));
    assert!(adapter.issue_candidates(&detail, &items, true).1);
    for i in 0..46 {
        items.push(Issue {
            id: Uuid::from_u128(i),
            ..detail.issue.clone()
        });
    }
    let (found, partial) = adapter.issue_candidates(&detail, &items, false);
    assert_eq!(found.len(), 50);
    assert!(partial);
    assert!(
        !adapter
            .issue_candidates(&detail, &items[..items.len() - 1], false)
            .1
    );
}

#[test]
fn field_limits_count_unicode_scalars_and_reject_invalid_wire_data() {
    use model::{valid_issue_body, valid_issue_title, valid_label};
    assert!(valid_issue_title(&"🧵".repeat(240)));
    assert!(!valid_issue_title(&"🧵".repeat(241)));
    assert!(!valid_issue_title("  "));
    assert!(!valid_issue_title("two\nlines"));
    assert!(valid_issue_body(""));
    assert!(valid_issue_body("\t\r\n"));
    assert!(!valid_issue_body("a\0b"));
    assert!(valid_issue_body(&"🧵".repeat(16_384)));
    assert!(!valid_issue_body(&"🧵".repeat(16_385)));
    assert!(valid_label(&"검".repeat(40)));
    assert!(!valid_label(&"검".repeat(41)));
    assert!(!valid_label("a\u{2028}b"));
    let f = fixture();
    let mut detail = f.details[&f.work].clone();
    assert!(detail.valid_fields());
    detail.issue.priority = Some("bad".into());
    assert!(!detail.valid_fields());
    detail.issue.priority = Some("urgent".into());
    detail.labels = Some((0..16).map(|n| n.to_string()).collect());
    detail.known_labels = Some((0..256).map(|n| n.to_string()).collect());
    assert!(detail.valid_fields());
    detail.labels.as_mut().unwrap().push("17".into());
    assert!(!detail.valid_fields());
    detail.labels = Some(vec!["A".into(), "A".into()]);
    assert!(!detail.valid_fields());
    detail.labels = None;
    detail.known_labels.as_mut().unwrap().push("257".into());
    assert!(!detail.valid_fields());
    detail.known_labels = None;
    detail.related = Some(vec![detail.issue.clone()]);
    assert!(!detail.valid_fields());
    let mut page = model::Page {
        items: (0..50)
            .map(|i| Issue {
                id: Uuid::from_u128(i),
                ..detail.issue.clone()
            })
            .collect(),
        next_before: Some(Uuid::from_u128(49)),
    };
    assert!(page.valid_candidates());
    detail.related = Some(page.items.clone());
    assert!(detail.valid_fields());
    page.next_before = Some(Uuid::from_u128(48));
    assert!(!page.valid_candidates());
    page.next_before = None;
    page.items.push(f.details[&f.review].issue.clone());
    assert!(!page.valid_candidates());
    detail.related = Some(page.items);
    assert!(!detail.valid_fields());
    detail.related = Some(vec![f.details[&f.review].issue.clone(); 2]);
    assert!(!detail.valid_fields());
}
