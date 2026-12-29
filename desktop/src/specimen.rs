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
    cx.set_reduce_motion(false);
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
    app
}

pub fn detail(app: &mut Desktop) {
    if app.view.route.issue == Some(ISSUE) && !app.view.data.details.contains_key(&ISSUE) {
        let data = &mut app.view.data;
        data.details.insert(
            ISSUE,
            Detail {
                issue: data.index.issues[0].clone(),
                body: "Check the columns and header.".into(),
                repository: data.index.departments[0].repository.clone(),
                branch: None,
                thread: thread(),
            },
        );
    }
}

pub fn send(app: &mut Desktop, issue: bool, text: &str) {
    if env::var_os("AKAITO_XVFB_FRAMES").is_some() {
        println!("sent {}", json!(text));
    }
    let view = &mut app.view;
    let thread = if issue {
        &mut view.data.details.get_mut(&ISSUE).unwrap().thread
    } else {
        &mut view.data.homes.get_mut(&DEPT).unwrap().thread
    };
    thread.messages.items.push(Message {
        id: Uuid::new_v4(),
        actor: human(),
        body: text.into(),
        created_at: 102,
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
}

pub fn key(app: &mut Desktop, key: &str, _w: &mut Window, cx: &mut Cx) -> bool {
    let view = &mut app.view;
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
        "f3" => progress.events.push(Event {
            seq: progress.events.len() as u64 + 1,
            event: Step::TextDelta {
                text: "Write the updated schema and copy the export. ".into(),
            },
        }),
        "f5" => {
            let progress = view.data.progress.get_mut(&RUN).unwrap();
            let run = &mut home.thread.attempts.items[0];
            run.status = "waiting_approval".into();
            progress.approvals.push(Approval {
                id: Uuid::new_v4(),
                run_id: RUN,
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
            if let Some(request) = progress.approvals.first_mut() {
                request.decision = Some("deny".into());
                request.decided_by = Some(human().id);
                request.allowed = Some(false);
            }
            home.thread.attempts.items[0].status = "running".into();
        }
        "f7" => {
            let value = !cx.reduce_motion();
            cx.set_reduce_motion(value)
        }
        "f8" => {
            let mut notice = home.thread.messages.items[0].clone();
            notice.id = Uuid::new_v4();
            notice.actor.kind = "system".into();
            notice.actor.name = "Akaito".into();
            notice.body.clear();
            notice.linked_issue_id = Some(ISSUE);
            notice.created_at = 103;
            home.thread.messages.items.push(notice);
        }
        "f9" | "f10" => {
            let range = if key == "f9" { 1..30 } else { 104..105 };
            for created_at in range {
                let mut message = home.thread.messages.items[0].clone();
                message.id = Uuid::new_v4();
                message.body = format!("Result for part {created_at}");
                message.created_at = created_at;
                home.thread.messages.items.push(message);
            }
        }
        "f11" => {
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
