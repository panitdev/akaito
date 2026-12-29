use super::*;
use charlotte_gpui::Root;
use probe::capture;
use std::{env, path::PathBuf, process::Command, time::Duration};

fn scene(name: &str, ko: bool, width: u32) -> Screen {
    let f = Fixture::load(ko);
    let mut frame = f.frame;
    let (page, state) = name.split_once('+').unwrap_or((name, ""));
    let current = match page {
        "rooms" => "",
        "room-offline" => "infrastructure",
        _ => "backend",
    };
    frame.tab = Some(
        if page.starts_with("room") || page == "quick" {
            "rooms"
        } else {
            "issues"
        }
        .into(),
    );
    for r in &mut frame.rooms {
        r.current = r.id == current;
    }
    let mut screen = Screen {
        now: f.now,
        frame,
        ..Default::default()
    };
    match page {
        "rooms" => {}
        "room" | "room-first" | "room-offline" | "quick" => {
            let mut room = match page {
                "room-first" => f.first_room,
                "room-offline" => f.offline_room,
                _ => f.room,
            };
            room.panel_open = (width > 1180) ^ (state == "panel-closed");
            screen.room = Some(room);
            if page == "quick" {
                screen.quick = Some(f.quick_issue);
            }
        }
        "issue" | "issue-log" => {
            let mut p = f.issue_page;
            if page == "issue-log" {
                p.tab = "log".into();
            }
            screen.page = Some(p);
        }
        "issues" => {
            let mut p = f.issues_page;
            if state == "by-room" {
                p.group_by = "room".into();
            }
            screen.issues = Some(p);
        }
        _ => unreachable!(),
    }
    screen
}
pub fn run(cx: &mut App) -> bool {
    let mut args = env::args().skip(1);
    if args.next().as_deref() != Some("--reference") {
        return false;
    }
    let out = PathBuf::from(args.next().expect("--reference OUT [filter]"));
    let filter = args.next().unwrap_or_default();
    std::fs::create_dir_all(&out).unwrap();
    cx.set_reduce_motion(true);
    cx.set_quit_mode(QuitMode::Explicit);
    capture::start();
    cx.spawn(async move |cx| {
        let mut dump = serde_json::Map::new();
        for width in [700, 1000, 1440] {
            for lang in ["en", "ko"] {
                for variant in ["light", "dark"] {
                    for name in [
                        "rooms",
                        "room",
                        "room+fold",
                        "room+panel-closed",
                        "room+mention",
                        "room+to",
                        "rooms+account",
                        "room-first",
                        "room-offline",
                        "quick",
                        "issue",
                        "issue+status",
                        "issue+confirm",
                        "issue+properties",
                        "issue-log",
                        "issues",
                        "issues+by-room",
                    ] {
                        if name == "issue+properties" && width > 1180 {
                            continue;
                        }
                        let key = format!("{name}-{width}-{lang}-{variant}");
                        if !key.contains(&filter) {
                            continue;
                        }
                        let ko = lang == "ko";
                        let model = scene(name, ko, width);
                        let options = WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                                point(px(0.), px(0.)),
                                size(px(width as f32), px(900.)),
                            ))),
                            titlebar: Some(TitlebarOptions {
                                title: Some("Akaito".into()),
                                ..Default::default()
                            }),
                            ..Default::default()
                        };
                        let handle = std::rc::Rc::new(std::cell::OnceCell::new());
                        let store = handle.clone();
                        let win = cx
                            .open_window(options, move |w, cx| {
                                let desktop = cx.new(|cx| {
                                    let mut a = Desktop::new(w, cx, None);
                                    a.view = Default::default();
                                    a.view.ready = true;
                                    a.view.product.issue.open =
                                        matches!(name, "issue+properties" | "issue+status")
                                            && width <= 1180;
                                    a.view.product.screen = Some(model);
                                    a.dark = variant == "dark";
                                    a.ko = ko;
                                    Desktop::set_language(ko, cx);
                                    cx.set_reduce_motion(true);
                                    a.theme().apply(cx);
                                    a
                                });
                                store.set(desktop.clone()).ok();
                                cx.new(|cx| Root::new(desktop, w, cx))
                            })
                            .await
                            .unwrap();
                        cx.background_executor()
                            .timer(Duration::from_millis(350))
                            .await;
                        // Like the web runner, keep the mouse off interactive rows.
                        cx.update_window(win.into(), |_, w, cx| {
                            w.dispatch_event(
                                PlatformInput::MouseMove(MouseMoveEvent {
                                    position: point(w.viewport_size().width / 2., px(1.)),
                                    ..Default::default()
                                }),
                                cx,
                            );
                        })
                        .unwrap();
                        let control = match name {
                            "room+fold" => Some("v-more"),
                            "rooms+account" => Some("v-account"),
                            "room+to" => Some("v-to"),
                            "issue+status" => Some("v-choice"),
                            "issue+confirm" => Some("v-replies"),
                            _ => None,
                        };
                        if let Some(target) = control {
                            let nodes = capture::snapshot();
                            let mut selected = nodes
                                .iter()
                                .skip_while(|e| e["key"] != format!("{target}[0]"));
                            let mut center = selected.next();
                            if target == "v-replies"
                                && let Some(p) = handle.get().unwrap().read_with(cx, |a, _| {
                                    a.view.product.screen.as_ref().unwrap().page.clone()
                                })
                            {
                                let confirm =
                                    p.actions.iter().position(|r| r.confirm.is_some()).unwrap();
                                center = selected
                                    .filter(|e| e["key"].as_str().unwrap().starts_with("button["))
                                    .nth(confirm);
                            }
                            if let Some(node) = center {
                                let n = |key: &str| px(node[key].as_f64().unwrap() as f32);
                                let position = point(n("x") + n("w") / 2., n("y") + n("h") / 2.);
                                cx.update_window(win.into(), |_, w, cx| {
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
                                    w.dispatch_event(
                                        PlatformInput::MouseMove(MouseMoveEvent {
                                            position: point(w.viewport_size().width / 2., px(1.)),
                                            ..Default::default()
                                        }),
                                        cx,
                                    );
                                })
                                .unwrap();
                            } else {
                                eprintln!("{key}: trigger not visible");
                            }
                        }
                        if name == "room+mention" {
                            cx.update_window(win.into(), |_, w, cx| {
                                if let Some(editor) =
                                    handle.get().unwrap().read(cx).view.product.room_editor()
                                {
                                    editor.read(cx).focus_handle(cx).focus(w, cx);
                                }
                            })
                            .unwrap();
                            cx.background_executor()
                                .timer(Duration::from_millis(100))
                                .await;
                            cx.update_window(win.into(), |_, w, cx| {
                                w.dispatch_keystroke(
                                    Keystroke {
                                        key: "@".into(),
                                        key_char: Some("Hi @".into()),
                                        ..Default::default()
                                    },
                                    cx,
                                );
                            })
                            .unwrap();
                        }
                        if control.is_some() || name == "room+mention" {
                            cx.background_executor()
                                .timer(Duration::from_millis(350))
                                .await;
                        }
                        cx.background_executor()
                            .timer(Duration::from_millis(70))
                            .await;
                        let path = out.join(format!("{key}.png"));
                        let shot = Command::new("import")
                            .args(["-silent", "-window", "Akaito"])
                            .arg(&path)
                            .status()
                            .expect("ImageMagick import");
                        assert!(shot.success(), "capture {key}");
                        dump.insert(key.clone(), serde_json::Value::Array(capture::snapshot()));
                        println!("{key}");
                        cx.update_window(win.into(), |_, w, _| w.remove_window())
                            .unwrap();
                    }
                }
            }
        }
        std::fs::write(out.join("desktop.json"), serde_json::to_vec(&dump).unwrap()).unwrap();
        cx.update(|cx| cx.quit());
    })
    .detach();
    true
}
