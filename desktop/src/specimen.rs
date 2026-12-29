//! Local, disconnected data for scripts/desktop-frames. No session or owner.
use super::*;

const DEPT: Uuid = Uuid::from_u128(1);
const RUN: Uuid = Uuid::from_u128(2);
const ISSUE: Uuid = Uuid::from_u128(3);

fn human() -> Actor {
    Actor {
        id: Uuid::from_u128(4),
        kind: "human".into(),
        name: "Mina".into(),
        department_id: None,
    }
}

fn thread() -> Thread {
    serde_json::from_value(
        json!({"messages":{"items":[]},"attempts":{"items":[]},"activity":{"items":[]}}),
    )
    .unwrap()
}

pub fn install(mut app: Desktop, window: &mut Window, cx: &mut Cx) -> Desktop {
    if env::var_os("AKAITO_SPECIMEN_LOGIN").is_some() {
        return app;
    }
    timing(window, cx);
    if env::var_os("AKAITO_XVFB_FRAMES").is_some() {
        product::start_frames();
    }
    let view = &mut app.view;
    view.ready = true;
    view.route.department = Some(DEPT);
    let actor = Actor {
        id: Uuid::from_u128(5),
        kind: "coordinator".into(),
        name: "Backend".into(),
        department_id: Some(DEPT),
    };
    let department = Department {
        id: DEPT,
        name: "Backend".into(),
        coordinator: actor.clone(),
        repository: Repository {
            id: Uuid::from_u128(6),
            name: "sample".into(),
            daemon_id: Uuid::from_u128(7),
            daemon_name: "Laptop".into(),
        },
        runtime: "fake".into(),
        run_limit: 2,
        active_runs: 1,
        name_overridden: false,
        coordinator_config: None,
    };
    view.data.index.departments.push(department.clone());
    view.data.index.machines.push(Machine {
        last_seen_at: None,
        id: department.repository.daemon_id,
        name: "Laptop".into(),
        status: "online".into(),
        runtimes: vec!["fake".into()],
        repositories: vec![Repo {
            id: department.repository.id,
            name: department.repository.name.clone(),
            default_branch: None,
        }],
        repositories_next_before: None,
    });
    view.data.index.issues.push(Issue {
        priority: Some("none".into()),
        id: ISSUE,
        department_id: DEPT,
        department_name: department.name.clone(),
        title: "Inspect the export".into(),
        number: 1,
        status: "open".into(),
        opened_by: human(),
        initiated_by: human(),
        worker: None,
        latest_run: None,
        origin_message_id: None,
        run_id: None,
        updated_at: 100,
    });
    let mut thread = thread();
    thread.attempts.items.push(Run {
        id: RUN,
        actor: actor.clone(),
        initiated_by: human(),
        status: "running".into(),
        created_at: 100,
        origin_message_id: None,
        started_at: Some(100),
        ended_at: None,
    });
    thread.messages.items.push(Message {
        id: Uuid::new_v4(),
        actor,
        body: "Ready to review the export.".into(),
        created_at: 101,
        delivery: "none".into(),
        mentions: vec![],
        addressed_to: vec![],
        linked_issue_id: None,
        source_worker_name: None,
        source_status: None,
        initiated_by: Some(human()),
        run_id: None,
        source_run_id: None,
        delivery_run_id: None,
        kind: "comment".into(),
        stream: None,
    });
    let progress = view.data.progress.entry(RUN).or_default();
    for seq in 1..=12 {
        progress.events.push(Event {
            seq,
            event: Step::ToolFinished {
                summary: format!("Read export section {seq}"),
            },
        });
    }
    progress.events.push(Event {
        seq: 13,
        event: Step::TextDelta {
            text: "Checked. ".into(),
        },
    });
    view.data.homes.insert(
        DEPT,
        Home {
            department,
            thread,
            pending_wakeup: None,
            last_wakeup: None,
        },
    );
    // A second department and issue exercise the real route transitions.
    let mut second = view.data.homes[&DEPT].clone();
    let department = &mut second.department;
    department.id = Uuid::from_u128(8);
    department.name = "Documentation".into();
    department.coordinator.id = Uuid::from_u128(9);
    department.coordinator.department_id = Some(department.id);
    department.coordinator.name.clone_from(&department.name);
    department.active_runs = 0;
    second.thread.attempts.items.clear();
    let message = &mut second.thread.messages.items[0];
    message.id = Uuid::new_v4();
    message.actor = department.coordinator.clone();
    message.body = "The release notes are ready.".into();
    view.data.index.departments.push(department.clone());
    view.data.homes.insert(department.id, second);
    for (id, dept) in [(10, DEPT), (11, Uuid::from_u128(8))] {
        let mut issue = view.data.index.issues[0].clone();
        issue.department_id = dept;
        issue
            .department_name
            .clone_from(&view.data.homes[&dept].department.name);
        issue.id = Uuid::from_u128(id);
        issue.number = if dept == DEPT { 2 } else { 3 };
        issue.title = "Update release notes".into();
        if dept == DEPT {
            issue.worker = Some(Actor {
                id: Uuid::from_u128(15),
                name: "Juniper".into(),
                kind: "worker".into(),
                department_id: Some(dept),
            });
        }
        issue.status = "in_review".into();
        view.data.index.issues.push(issue);
    }
    app
}

pub fn detail(app: &mut Desktop) {
    if let Some(id) = app.view.route.issue
        && !app.view.data.details.contains_key(&id)
    {
        let Some(issue) = app
            .view
            .data
            .index
            .issues
            .iter()
            .find(|i| i.id == id)
            .cloned()
        else {
            return;
        };
        let data = &mut app.view.data;
        data.details.insert(
            id,
            Detail {
                labels: Some(vec![]),
                known_labels: Some(vec!["Fix".into(), "Backlog".into()]),
                related: Some(vec![]),
                issue,
                body: "Check the columns and header.".into(),
                repository: data.index.departments[0].repository.clone(),
                branch: None,
                thread: thread(),
            },
        );
    }
}

pub fn send(app: &mut Desktop, issue: bool, text: &str, cx: &mut Cx) -> Uuid {
    if env::var_os("AKAITO_XVFB_FRAMES").is_some() {
        println!("sent {}", json!(text));
    }
    let route = app.view.route;
    let id = Uuid::new_v4();
    let message = Message {
        id,
        actor: human(),
        body: text.into(),
        created_at: now(),
        delivery: "none".into(),
        mentions: vec![],
        addressed_to: vec![],
        linked_issue_id: None,
        source_worker_name: None,
        source_status: None,
        initiated_by: Some(human()),
        run_id: None,
        source_run_id: None,
        delivery_run_id: None,
        kind: "comment".into(),
        stream: None,
    };
    // The POST receipt precedes the snapshot containing the saved prompt.
    cx.spawn(async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(480))
            .await;
        let _ = this.update(cx, |app, cx| {
            let data = &mut app.view.data;
            let thread = if issue {
                &mut data.details.get_mut(&route.issue.unwrap()).unwrap().thread
            } else {
                &mut data
                    .homes
                    .get_mut(&route.department.unwrap())
                    .unwrap()
                    .thread
            };
            thread.messages.items.push(message);
            cx.notify();
        });
    })
    .detach();
    id
}

pub fn key(app: &mut Desktop, key: &str, _w: &mut Window, cx: &mut Cx) -> bool {
    if key == "f4" {
        app.navigate(Route {
            department: Some(DEPT),
            ..Default::default()
        });
    }
    let view = &mut app.view;
    if key == "f4" {
        let Some(home) = view.data.homes.remove(&DEPT) else {
            return false;
        };
        view.data.progress.get_mut(&RUN).unwrap().events.clear();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(360))
                .await;
            let _ = this.update(cx, |app, cx| {
                app.view.data.homes.insert(DEPT, home);
                cx.notify();
            });
        })
        .detach();
        return true;
    }
    let Some(home) = view.data.homes.get_mut(&DEPT) else {
        return false;
    };
    let progress = view.data.progress.get_mut(&RUN).unwrap();
    match key {
        "f1" => {
            app.busy = !app.busy;
            app.working = app.busy.then(|| format!("stop-{RUN}"));
        }
        "f2" => {
            if !view.expanded.remove(&RUN) {
                view.expanded.insert(RUN);
            }
        }
        "f12" => {
            progress.events.push(Event {seq:progress.events.len() as u64+1,event:Step::TextDelta{text:"The first words".into()}});
            // Rebuild the complete data snapshot through thinking, typing and
            // the last streamed prefix. The renderer uses live_screen as usual.
            cx.spawn(async move |this,cx| {
                for _ in 0..24 {
                    cx.background_executor().timer(Duration::from_millis(150)).await;
                    if this.update(cx,|app,cx|{
                        let mut snapshot=app.view.data.clone();
                        snapshot.index.issues[0].updated_at+=1;
                        app.view.data=snapshot;
                        cx.notify();
                    }).is_err() {break}
                }
            }).detach();
        }
        "f3" => progress.events.push(Event {
            seq: progress.events.len() as u64 + 1,
            event: Step::TextDelta {
                text: " and the updated schema for the export. Check all the headings and copy the new export into the report. ".into(),
            },
        }),
        "f5" => {
            let mut run=home.thread.attempts.items[0].clone();
            run.id=Uuid::from_u128(16);
            run.status="waiting_approval".into();
            run.created_at=now();
            home.thread.attempts.items.push(run.clone());
            let progress=view.data.progress.entry(run.id).or_default();
            progress.approvals.push(Approval {
                id: Uuid::new_v4(),
                run_id: run.id,
                actor_id: run.actor.id,
                department_id: DEPT,
                issue_id: None,
                summary: "Write export.csv".into(),
                kind: "File".into(),
                expires_at: now() + 60_000,
                created_at: now(),
                responded_at: None,
                withdrawn_at: None,
                decision: None,
                decided_by: None,
                allowed: None,
            });
        }
        "f6" => {
            let run=home.thread.attempts.items.last_mut().unwrap();
            if let Some(request) = view.data.progress.entry(run.id).or_default().approvals.first_mut() {
                request.decision = Some("deny".into());
                request.decided_by = Some(human().id);
                request.allowed = Some(false);
            }
            run.status = "running".into();
        }
        "f7" => {
            let value = !cx.reduce_motion();
            cx.set_reduce_motion(value)
        }
        "f8" => {
            let issue=&view.data.index.issues[0];
            let lead=&home.department.coordinator;
            view.calls=Some(CallHistory{ items:(1..=3).rev().map(|i|AgentCall{
                id:i.to_string(), message_id:Uuid::new_v4(), exchange_id:RUN,
                sender:CallActor{id:Uuid::from_u128(15),name:"Juniper".into(),kind:"worker".into()},
                target:Some(CallActor{id:lead.id,name:lead.name.clone(),kind:lead.kind.clone()}),
                issue:CallIssue{id:ISSUE, number:issue.number as i64, title:issue.title.clone()},
                body:format!("Checked export section {i}."), mentions:vec![],
                state:CallState::Delivered,created_at:110+i,
            }).collect(), ..Default::default()});
        }
        "insert" => {
            let mut notice = home.thread.messages.items[0].clone();
            notice.id = Uuid::new_v4();
            notice.actor.kind = "system".into();
            notice.actor.name = "Akaito".into();
            notice.kind = "notice".into();
            notice.body.clear();
            notice.linked_issue_id = Some(ISSUE);
            notice.created_at = 103;
            home.thread.messages.items.push(notice);
        }
        "f9" | "f10" => {
            let range = if key == "f9" {
                1..30
            } else if home.thread.messages.items.last().is_some_and(|m|m.actor.kind=="human") {
                let now = now();
                now..now+1
            } else {
                104..105
            };
            let mut messages=Vec::new();
            for created_at in range {
                let mut message = home.thread.messages.items[0].clone();
                message.id = Uuid::new_v4();
                message.body = if created_at>104 {"Review complete.".into()} else {format!("Result for part {created_at}")};
                message.created_at = created_at;
                messages.push(message);
            }
            if key=="f9" {
                home.thread.messages.items.splice(0..0,messages);
            } else {
                home.thread.messages.items.extend(messages);
            }
        }
        "f11" => {
            let mut saved = home.thread.messages.items[0].clone();
            saved.id = Uuid::new_v4();
            saved.kind = "result".into();
            saved.run_id = Some(RUN);
            saved.body = progress.events.iter().filter_map(|e| match &e.event {
                Step::TextDelta{text}=>Some(text.as_str()), _=>None
            }).collect();
            saved.body.push_str("Saved.");
            saved.created_at=120;
            home.thread.messages.items.push(saved);
            home.thread.attempts.items[0].status = "succeeded".into();
            home.department.active_runs = 0;
            view.data.index.departments[0].active_runs = 0;
        }
        _ => return false,
    }
    true
}

// GPUI already samples consecutive active presentation intervals. A frame callback
// here would itself schedule another frame and invalidate the idle measurement.
fn timing(window: &mut Window, cx: &mut Cx) {
    if env::var_os("AKAITO_DESKTOP_TIMING").is_none() {
        return;
    }
    let measuring = std::rc::Rc::new(std::cell::Cell::new(false));
    let started = measuring.clone();
    cx.observe_window_activation(window, move |_, w, _| {
        if started.get() && !w.is_window_active() {
            println!("inactive");
        }
    })
    .detach();
    cx.spawn_in(window, async move |this, cx| {
        loop {
            let command = cx
                .background_executor()
                .spawn(async {
                    let mut line = String::new();
                    (std::io::stdin().read_line(&mut line).ok()? > 0).then_some(line)
                })
                .await;
            let Some(command) = command else { break };
            let result = cx.update(|w, cx| {
                if !w.is_window_active() {
                    println!("inactive");
                    return;
                }
                measuring.set(true);
                let app = this.upgrade().unwrap();
                let desktop = app.read(cx);
                let view = &desktop.view;
                match command.trim() {
                    "sample" => {
                        let ns = w
                            .display(cx)
                            .and_then(|d| d.refresh_interval())
                            .map(|d| d.as_nanos());
                        let snapshot = w.frame_duration_snapshot();
                        let intervals: Vec<_> = snapshot
                            .present_interval_histogram
                            .iter_recorded()
                            .map(|s| (s.value_iterated_to(), s.count_at_value()))
                            .collect();
                        let draft = view.product.room_editor().map(|editor| editor.read(cx));
                        let sample = json!({
                            "composing":draft.is_some_and(|d| d.is_composing(cx)),
                            "draft":draft.map(|d|d.value(cx).to_string()),
                            "refresh":ns,
                            "draws":snapshot.draw_duration_histogram.len(),
                            "busy":desktop.busy,
                            "active_runs":view.data.index.departments[0].active_runs,
                            "reduced":cx.reduce_motion(),
                            "machines":view.route.page==Page::Machines,
                            "focus":w.focused(cx).map(|focus|format!("{focus:?}")),
                            "popup":w.focused(cx).is_some_and(|f|desktop.stack.is_top(&f,cx)),
                            "events":view.data.progress[&RUN].events.len(),
                            "approval":view.data.progress[&RUN].approvals.first().map(|a|a.decision.is_some()),
                            "intervals":intervals,
                            "issue":view.route.issue.is_some(),
                            "expanded":view.expanded.contains(&RUN),
                            "messages":view.data.homes.get(&DEPT).map(|h|h.thread.messages.items.len())
                        });
                        println!("{sample}");
                    }
                    "draft" => {
                        let input = view.product.room_editor().unwrap().clone();
                        input.read(cx).focus_handle(cx).focus(w, cx);
                        input.update(cx, |field, cx| field.set_value("Review the export", w, cx));
                    }
                    action => {
                        if let Some((x, y)) = action.split_once(' ') {
                            let position = point(px(x.parse().unwrap()), px(y.parse().unwrap()));
                            w.dispatch_event(
                                PlatformInput::MouseMove(MouseMoveEvent {
                                    position,
                                    ..Default::default()
                                }),
                                cx,
                            );
                            w.dispatch_event(
                                PlatformInput::MouseDown(MouseDownEvent {
                                    position,
                                    button: MouseButton::Left,
                                    click_count: 1,
                                    ..Default::default()
                                }),
                                cx,
                            );
                            w.dispatch_event(
                                PlatformInput::MouseUp(MouseUpEvent {
                                    position,
                                    button: MouseButton::Left,
                                    click_count: 1,
                                    ..Default::default()
                                }),
                                cx,
                            );
                        } else {
                            let keystroke = Keystroke {
                                key: action.into(),
                                ..Default::default()
                            };
                            w.dispatch_event(
                                PlatformInput::KeyDown(KeyDownEvent {
                                    keystroke: keystroke.clone(),
                                    is_held: false,
                                    prefer_character_input: false,
                                }),
                                cx,
                            );
                            w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
                        }
                    }
                }
            });
            if result.is_err() {
                break;
            }
        }
    })
    .detach();
}
