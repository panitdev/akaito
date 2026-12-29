//! Department settings. Polls can replace the index during an edit. Retain
//! the original settings to compare on save, including on a lost receipt.
use super::*;
use akaito_desktop::tokens::{QUIET, STRONG};
use charlotte_gpui::{DialogStyle, dialog_picture};
use std::sync::LazyLock;

#[derive(Default)]
pub(crate) struct Settings {
    base: Option<Department>,
    server: bool,
    provider: String,
    keys: Option<Providers>,
    models: Vec<String>,
    pub(super) invalid: Option<&'static str>,
    model_failed: bool,
    model_open: bool,
    model_filter: bool,
    active_model: Option<usize>,
    model_scroll: ScrollHandle,
    focus_model: bool,
    server_height: std::rc::Rc<std::cell::Cell<Pixels>>,
    pub(crate) key: Option<Entity<InputState>>,
}
#[derive(Clone)]
struct KeyDialog {
    handle: DialogHandle,
    close: FocusHandle,
    editing: Entity<Option<(&'static str, bool, Entity<InputState>)>>,
}

fn saved(d: &Department) -> Value {
    json!({"name":d.name,"repository_id":d.repository.id,"runtime":d.runtime,"run_limit":d.run_limit,
 "coordinator_name":d.name_overridden.then_some(&d.coordinator.name),
 "coordinator":d.coordinator_config.as_ref().map(|s|json!({"provider":s.provider,"model":s.model}))})
}
fn configured(keys: &Providers, p: &str) -> bool {
    match p {
        "openai" => keys.openai.configured,
        "anthropic" => keys.anthropic.configured,
        _ => false,
    }
}
fn label(p: &str) -> &'static str {
    if p == "openai" { "OpenAI" } else { "Anthropic" }
}
fn valid(value: &str, max: usize) -> bool {
    !value.is_empty() && value.chars().count() <= max && !value.chars().any(char::is_control)
}
fn section(c: Colors) -> Div {
    col()
        .gap(px(16.))
        .py(px(24.))
        .border_t_1()
        .border_color(c.border)
}
fn field(label: &'static str) -> Div {
    col()
        .gap(px(4.))
        .child(div().ty(QUIET).font_weight(FontWeight::MEDIUM).child(label))
}
impl Desktop {
    pub(crate) fn edit(&mut self, id: Option<Uuid>, cx: &mut Cx) {
        for key in ["department", "coordinator", "model", "limit"] {
            self.fields.remove(key);
        }
        let index = &self.view.data.index;
        let base = index.departments.iter().find(|d| Some(d.id) == id).cloned();
        if id.is_some() && base.is_none() {
            self.error = Some(Error::Invalid);
            return;
        }
        let first = index
            .machines
            .iter()
            .filter(|m| {
                m.status != "revoked" && !m.repositories.is_empty() && !m.runtimes.is_empty()
            })
            .min_by_key(|m| m.status != "online");
        self.view.repository = base
            .as_ref()
            .map(|d| d.repository.id)
            .or_else(|| first.map(|m| m.repositories[0].id));
        self.view.runtime = base
            .as_ref()
            .map(|d| d.runtime.clone())
            .or_else(|| first.map(|m| m.runtimes[0].clone()))
            .unwrap_or_default();
        let saved = base.as_ref().and_then(|d| d.coordinator_config.as_ref());
        self.view.settings = Settings {
            server: saved.is_some(),
            provider: saved.map_or_else(|| "openai".to_owned(), |s| s.provider.clone()),
            base,
            ..Default::default()
        };
        self.navigate(Route {
            department: id,
            page: if id.is_some() {
                Page::Edit
            } else {
                Page::Department
            },
            issue: None,
        });
        self.providers(cx);
    }
    fn providers(&mut self, cx: &mut Cx) {
        let Some(o) = self.view.client.clone() else {
            return;
        };
        let route = self.view.route;
        self.task(
            cx,
            move || o.providers(),
            move |a, keys, _, cx| {
                if route == a.view.route {
                    a.view.settings.keys = Some(keys);
                    a.models(cx);
                }
            },
        );
    }
    fn models(&mut self, cx: &mut Cx) {
        self.view.settings.models.clear();
        self.view.settings.model_failed = false;
        let s = &self.view.settings;
        let Some(o) = self.view.client.clone() else {
            return;
        };
        let p = s.provider.clone();
        if !s.server
            || !s
                .keys
                .as_ref()
                .is_some_and(|k| k.available && configured(k, &p))
        {
            return;
        }
        let generation = self.auth.generation;
        let route = self.view.route;
        let target = p.clone();
        let work = cx
            .background_executor()
            .spawn(async move { o.models(&target) });
        cx.spawn(async move|this,cx|{
 let result=work.await;
 let _=this.update(cx,|a,cx|{
 if a.auth.generation!=generation||a.view.route!=route||a.view.settings.provider!=p{return}
 let Ok(list)=result else{a.view.settings.model_failed=true;cx.notify();return};
 static NON_CHAT:LazyLock<regex::Regex>=LazyLock::new(||regex::Regex::new(r"(?i)(?:^|[-_.])(embeddings?|whisper|tts|speech|audio|transcrib\w*|transcription|images?|dall-e|moderation|realtime|sora)(?:[-_.]|$)").unwrap());
 let mut seen=HashSet::new();
 a.view.settings.models=list.into_iter().filter(|m|(p!="openai"||!NON_CHAT.is_match(m))&&seen.insert(m.clone())).collect();
 cx.notify();
 });
 }).detach();
    }
    pub(super) fn department_settings(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let c = self.c();
        let base = self.view.settings.base.clone();
        let dep = base.as_ref();
        let repo = self.view.repository;
        let phone = w.viewport_size().width <= px(820.);
        let machine_names = machines::labels(
            self.view
                .data
                .index
                .machines
                .iter()
                .map(|m| m.name.as_str()),
        );
        let ko = self.ko;
        let repo_name = |repo: &str, machine: &str| {
            if ko {
                format!("{repo} · {machine}")
            } else {
                format!("{repo} on {machine}")
            }
        };
        let names: Vec<_> = self
            .view
            .data
            .index
            .machines
            .iter()
            .filter(|m| m.status != "revoked")
            .flat_map(|m| {
                m.repositories
                    .iter()
                    .map(|r| repo_name(&r.name, &machine_names(&m.name, m.id)))
            })
            .collect();
        let repo_names = machines::labels(names.iter().map(String::as_str));
        let any_machine = self
            .view
            .data
            .index
            .machines
            .iter()
            .any(|m| m.status != "revoked");
        let available =
            self.view.data.index.machines.iter().any(|m| {
                m.status != "revoked" && !m.repositories.is_empty() && !m.runtimes.is_empty()
            });
        let mut repos = Select::new("repository", self.stack.clone())
            .aria_label(self.tr("Repository", "저장소"))
            .theme(self.theme())
            .placeholder(self.tr("Select a repository", "저장소 선택"));
        let mut agents = Select::new("runtime", self.stack.clone())
            .aria_label(self.tr("Agent", "에이전트"))
            .theme(self.theme())
            .value(self.view.runtime.clone())
            .placeholder(self.tr("Select an agent", "에이전트 선택"));
        let mut selected = None;
        for machine in self
            .view
            .data
            .index
            .machines
            .iter()
            .filter(|m| m.status != "revoked")
        {
            for r in &machine.repositories {
                let mut name = repo_names(
                    &repo_name(&r.name, &machine_names(&machine.name, machine.id)),
                    r.id,
                );
                if machine.status == "offline" {
                    name.push_str(self.tr(" · Offline", " · 오프라인"));
                }
                repos = if machine.runtimes.is_empty() {
                    repos.disabled_option(r.id.to_string(), name)
                } else {
                    repos.option(r.id.to_string(), name)
                };
                if repo == Some(r.id) {
                    repos = repos.value(r.id.to_string());
                    selected = Some(machine);
                    for rt in &machine.runtimes {
                        agents = agents.option(
                            rt.clone(),
                            match rt.as_str() {
                                "fake" => self.tr("Simulation", "시뮬레이션").to_string(),
                                "codex" => "Codex".to_string(),
                                "opencode" => "OpenCode".to_string(),
                                _ => rt.clone(),
                            },
                        );
                    }
                }
            }
        }
        drop(machine_names);
        let enabled = selected.is_some_and(|m| m.runtimes.contains(&self.view.runtime));
        let missing = if !any_machine {
            self.tr("Pair a machine first.", "먼저 머신을 연결하세요.")
        } else if names.is_empty() {
            self.tr(
                "Add a repository on your machine and start the daemon.",
                "머신에서 저장소를 추가하고 데몬을 실행하세요.",
            )
        } else if !available {
            self.tr(
                "No agents available. Check that the daemon is running.",
                "사용 가능한 에이전트가 없습니다. 데몬이 실행 중인지 확인하세요.",
            )
        } else if selected.is_none_or(|m| m.runtimes.is_empty()) {
            self.tr(
                "Choose an available repository.",
                "사용 가능한 저장소를 선택하세요.",
            )
        } else {
            self.tr(
                "Choose an available agent.",
                "사용 가능한 에이전트를 선택하세요.",
            )
        };
        if let Some(d) = dep
            && selected.is_none()
            && repo == Some(d.repository.id)
        {
            repos = repos.placeholder(format!(
                "{} {}",
                repo_name(&d.repository.name, &d.repository.daemon_name),
                self.tr("(unavailable)", "(사용 불가)")
            ));
        }
        let no_agent = selected.is_none_or(|m| m.runtimes.is_empty());
        let machine = selected.map_or_else(
            || {
                dep.map_or_else(
                    || self.tr("machine", "머신").to_string(),
                    |d| d.repository.daemon_name.clone(),
                )
            },
            |m| m.name.clone(),
        );
        let offline = selected.is_some_and(|m| m.status == "offline");
        let mut basic = col()
            .gap(px(16.))
            .pt(px(8.))
            .pb(px(24.))
            .child(self.field(
                "department",
                self.tr("Department name", "부서 이름"),
                dep.map_or("", |d| &d.name),
                w,
                cx,
            ))
            .child(
                field(self.tr("Repository", "저장소")).child(
                    repos
                        .disabled(self.busy || !available)
                        .on_change(cx.processor(|a, id: SharedString, _, cx| {
                            a.view.repository = Uuid::parse_str(&id).ok();
                            if let Some(m) = a.view.data.index.machines.iter().find(|m| {
                                m.repositories
                                    .iter()
                                    .any(|r| Some(r.id) == a.view.repository)
                            }) && !m.runtimes.contains(&a.view.runtime)
                            {
                                a.view.runtime = m.runtimes.first().cloned().unwrap_or_default();
                            }
                            cx.notify();
                        })),
                ),
            );
        if offline {
            basic = basic.child(self.small(self.tr(
                "Worker jobs queue until the machine reconnects.",
                "머신이 다시 연결될 때까지 작업자는 대기합니다.",
            )));
        }
        let coordinator = section(c)
            .child(
                col()
                    .gap(px(4.))
                    .child(div().ty(STRONG).child(self.tr("Coordinator", "코디네이터")))
                    .child(self.small(self.tr(
                        "Answers in chat and assigns issues to workers.",
                        "채팅에 답하고 이슈를 만들어 작업자에게 맡깁니다.",
                    ))),
            )
            .child(
                col()
                    .gap(px(4.))
                    .child(
                        self.field(
                            "coordinator",
                            self.tr("Coordinator name", "코디네이터 이름"),
                            dep.filter(|d| d.name_overridden)
                                .map_or("", |d| &d.coordinator.name),
                            w,
                            cx,
                        ),
                    )
                    .child(self.small(self.tr(
                        "Leave empty to use the department's name.",
                        "비워 두면 부서 이름을 사용합니다.",
                    ))),
            )
            .child(self.coordinator_options(&machine, w, cx));
        let workers =
            section(c)
                .child(
                    col()
                        .gap(px(4.))
                        .child(div().ty(STRONG).child(self.tr("Workers", "작업자")))
                        .child(self.small(if self.ko {
                            format!("{machine}에서 이슈를 처리합니다.")
                        } else {
                            format!("Handle issues on {machine}.")
                        })),
                )
                .child(
                    row()
                        .items_start()
                        .when(phone, |d| d.flex_col())
                        .gap(px(12.))
                        .child(
                            field(self.tr("Agent", "에이전트"))
                                .when(!phone, |d| d.w(px(180.)))
                                .when(phone, |d| d.w_full())
                                .child(agents.disabled(self.busy || no_agent).on_change(
                                    cx.processor(|a, value: SharedString, _, cx| {
                                        a.view.runtime = value.to_string();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            self.field(
                                "limit",
                                self.tr("Issues running at once", "동시에 실행할 이슈 수"),
                                &dep.map_or(2, |d| d.run_limit).to_string(),
                                w,
                                cx,
                            )
                            .when(!phone, |d| d.flex_1())
                            .when(phone, |d| d.w_full()),
                        ),
                )
                .when(!enabled, |d| {
                    d.child(self.small(missing)).child(self.button(
                        self.tr("Machines", "머신"),
                        cx,
                        |a, _, _| {
                            a.navigate(Route {
                                page: Page::Machines,
                                ..Default::default()
                            })
                        },
                    ))
                });
        let name = self.value("department", cx);
        let coordinator_name = self.value("coordinator", cx);
        let limit = self.value("limit", cx).parse::<u8>().unwrap_or(0);
        let model = self.value("model", cx);
        let state = &self.view.settings;
        let settings = json!({"name":name.trim(),"coordinator_name":(!coordinator_name.trim().is_empty()).then_some(coordinator_name.trim()),
 "coordinator":state.server.then(||json!({"provider":state.provider,"model":model.trim()})),
 "repository_id":repo,"runtime":self.view.runtime,"run_limit":limit});
        let changed = dep.is_some_and(|d| {
            !self
                .view
                .data
                .index
                .departments
                .iter()
                .any(|m| m.id == d.id && (saved(m) == saved(d) || saved(m) == settings))
        });
        let disabled = changed
            || !enabled
            || self.busy
            || self.poll_error.is_some()
            || (state.server
                && !state
                    .keys
                    .as_ref()
                    .is_some_and(|k| k.available && configured(k, &state.provider)));
        let invalid = if !valid(name.trim(), 120) {
            Some("department")
        } else if !coordinator_name.trim().is_empty() && !valid(coordinator_name.trim(), 120) {
            Some("coordinator")
        } else if state.server
            && (!valid(model.trim(), 240) || model.contains(['\u{2028}', '\u{2029}']))
        {
            Some("model")
        } else if limit == 0 {
            Some("limit")
        } else {
            None
        };
        let payload = if let Some(d) = dep {
            json!({"action":"save_department","department_id":d.id,"expected_settings":saved(d),"settings":settings})
        } else {
            json!({"action":"create_department","settings":settings})
        };
        let button = self.button(
            if dep.is_some() {
                self.tr("Save changes", "변경 사항 저장")
            } else {
                self.tr("Create department", "부서 만들기")
            },
            cx,
            move |a, w, cx| {
                if let Some(key) = invalid {
                    a.view.settings.invalid = Some(key);
                    if let Some(field) = a.fields.get(key) {
                        field.read(cx).focus_handle(cx).focus(w, cx);
                    }
                } else {
                    a.submit(payload.clone(), cx);
                }
            },
        );
        let actions = section(c)
            .when(changed, |d| {
                d.child(self.small(self.tr(
                    "Settings changed elsewhere. Reloading discards your edits.",
                    "다른 곳에서 설정이 변경되었습니다. 다시 불러오면 편집한 내용이 사라집니다.",
                )))
                .child(self.button(
                    self.tr("Reload settings", "설정 다시 불러오기"),
                    cx,
                    |a, _, cx| a.edit(a.view.route.department, cx),
                ))
            })
            .child(row().child(self.primary(button).size(ButtonSize::Default).disabled(disabled))
                .child(self.button(self.tr("Cancel","취소"),cx,|a,_,_| {
                    a.navigate(Route{department:a.view.route.department,..Default::default()});
                }).size(ButtonSize::Default)))
            .child(self.small(self.tr("Departments organize work. Agents on a machine share the daemon user’s access to files and logins.","부서는 업무를 구분합니다. 에이전트는 같은 머신에서 데몬을 실행하는 사용자 계정의 파일과 로그인 정보를 공유합니다.")));
        column()
            .w_full()
            .max_w(px(560.))
            .gap_0()
            .child(basic)
            .child(coordinator)
            .child(workers)
            .child(actions)
    }
}

impl Desktop {
    fn coordinator_options(&mut self, machine: &str, w: &mut Window, cx: &mut Cx) -> Div {
        let mut panel = col().gap(px(16.));
        let server = self.view.settings.server;
        let t = self.travel("server-fields", f32::from(server), w, cx);
        let s = &self.view.settings;
        let Some(keys) = s.keys.clone() else {
            if !self.busy {
                panel = panel.child(self.button(
                    self.tr(
                        "Retry loading coordinator options",
                        "코디네이터 옵션 다시 불러오기",
                    ),
                    cx,
                    |a, _, cx| a.providers(cx),
                ));
            }
            return panel;
        };
        if !keys.available
            && !s.server
            && s.base
                .as_ref()
                .is_none_or(|d| d.coordinator_config.is_none())
        {
            return panel;
        }
        let c = self.c();
        let mut choices = col()
            .border_1()
            .border_color(c.border)
            .rounded(px(16.))
            .overflow_hidden()
            .id("place")
            .role(Role::RadioGroup)
            .aria_label(self.tr("Run coordinator on", "코디네이터 실행 위치"));
        for remote in [false, true] {
            let caption = if remote {
                self.tr("Run on server", "서버에서 실행").to_string()
            } else if self.ko {
                format!("{machine}에서 실행")
            } else {
                format!("Run on {machine}")
            };
            let help = if remote {
                self.tr("Answers while the machine is offline. Can’t read code. Your API key is billed.","머신이 꺼져 있어도 답합니다. 코드는 읽지 못하고, 내 API 키로 요금이 나갑니다.")
            } else {
                self.tr(
                    "Can read repository code. The machine must be online to answer.",
                    "저장소 코드를 읽을 수 있습니다. 머신이 켜져 있어야 답합니다.",
                )
            };
            let disabled = self.busy || (remote && !keys.available);
            let selected = s.server == remote;
            choices = choices.child(
                row()
                    .gap(px(12.))
                    .p(px(12.))
                    .items_start()
                    .when(remote, |d| d.border_t_1().border_color(c.border))
                    .child(
                        div()
                            .size(px(16.))
                            .mt(px(3.))
                            .rounded_full()
                            .border(px(if selected { 5. } else { 1.5 }))
                            .border_color(if selected { c.ink } else { c.sub }),
                    )
                    .child(
                        col()
                            .flex_1()
                            .child(div().font_weight(FontWeight::MEDIUM).child(caption.clone()))
                            .child(self.small(help)),
                    )
                    .id(if remote { "server" } else { "machine" })
                    .role(Role::RadioButton)
                    .aria_label(caption)
                    .focusable()
                    .tab_stop(!disabled && selected)
                    .focus_visible(|s| s.border_2().border_color(c.ink))
                    .when(!disabled, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(c.muted))
                            .on_key_down(cx.listener(move |a, e: &KeyDownEvent, w, cx| {
                                match e.keystroke.key.as_str() {
                                    "left" | "right" | "up" | "down" if keys.available => {
                                        a.view.settings.server = !remote;
                                        a.view.settings.key = None;
                                        a.models(cx);
                                        if remote {
                                            w.focus_prev(cx)
                                        } else {
                                            w.focus_next(cx)
                                        }
                                        cx.stop_propagation();
                                        cx.notify();
                                    }
                                    _ => {}
                                }
                            }))
                            .on_click(cx.listener(move |a, _, _, cx| {
                                a.view.settings.server = remote;
                                a.view.settings.key = None;
                                a.models(cx);
                                cx.notify();
                            }))
                    }),
            );
        }
        panel = panel.child(choices);
        if (server || t > 0.) && keys.available {
            let p = s.provider.clone();
            let providers = Select::new("provider", self.stack.clone())
                .aria_label(self.tr("Provider", "제공업체"))
                .theme(self.theme())
                .value(p.clone())
                .option("openai", "OpenAI")
                .option("anthropic", "Anthropic")
                .disabled(self.busy)
                .on_change(cx.processor(|a, p: SharedString, _, cx| {
                    a.view.settings.provider = p.to_string();
                    a.fields.remove("model");
                    a.view.settings.key = None;
                    a.models(cx);
                    cx.notify();
                }));
            let phone = w.viewport_size().width <= px(820.);
            let mut pair = row()
                .gap(px(12.))
                .items_start()
                .when(phone, |d| d.flex_col())
                .child(
                    field(self.tr("Provider", "제공업체"))
                        .when(!phone, |d| d.w(px(180.)))
                        .when(phone, |d| d.w_full())
                        .child(providers),
                );
            let message;
            if configured(&keys, &p) {
                let default = s
                    .base
                    .as_ref()
                    .and_then(|d| d.coordinator_config.as_ref())
                    .filter(|v| v.provider == p)
                    .map(|v| v.model.clone())
                    .unwrap_or_default();
                let mut model = self
                    .field("model", self.tr("Model", "모델"), &default, w, cx)
                    .when(!phone, |d| d.flex_1())
                    .when(phone, |d| d.w_full());
                if std::mem::take(&mut self.view.settings.focus_model) {
                    self.fields["model"].read(cx).focus_handle(cx).focus(w, cx);
                }
                if self.view.settings.model_failed {
                    model = model.child(self.small(self.tr(
                        "Couldn’t load models. Enter an ID.",
                        "모델을 불러오지 못했습니다. ID를 입력하세요.",
                    )));
                }
                pair = pair.child(self.model_picker(model, w, cx));
                message = if self.ko {
                    format!(
                        "채팅과 이슈 내용이 {}{} 전송됩니다.",
                        label(&p),
                        if p == "openai" { "로" } else { "으로" }
                    )
                } else {
                    format!("Chat and issue content is sent to {}.", label(&p))
                };
            } else {
                let key = self
                    .view
                    .settings
                    .key
                    .get_or_insert_with(|| {
                        cx.new(|cx| InputState::builder().masked(true).build(w, cx))
                    })
                    .clone();
                let id = if p == "openai" { "openai" } else { "anthropic" };
                pair = pair.child(self.key_editor(id, key, false, None, cx));
                message=self.tr("Saved keys are never shown again. Save the key to choose a model.","저장한 키는 다시 표시되지 않습니다. 키를 저장하면 모델을 고를 수 있습니다.").into();
            }
            let height = self.view.settings.server_height.clone();
            let body = col()
                .flex_none()
                .pt(px(16.))
                .gap(px(16.))
                .child(pair)
                .child(self.small(message));
            panel = panel.child(
                col()
                    .mt(-px(16.))
                    .when(t < 1., |d| d.overflow_hidden().h(height.get() * t))
                    .on_children_prepainted(move |bounds, _, _| {
                        if let Some(b) = bounds.first() {
                            height.set(b.size.height);
                        }
                    })
                    .child(body),
            );
        } else if server {
            panel=panel.child(self.small(self.tr("Server coordinators are disabled on this instance and can’t answer. Switch to the machine to resume chat.","이 인스턴스에서 서버 코디네이터가 비활성화되어 답변할 수 없습니다. 머신으로 전환하세요.")));
        }
        panel.child(
            row().child(
                self.button(
                    self.tr("Manage API keys", "API 키 관리"),
                    cx,
                    |a, w, cx| a.manage_keys(w, cx),
                )
                .disabled(self.busy),
            ),
        )
    }
    pub(super) fn model_input(&mut self, event: &TextEvent) {
        let s = &mut self.view.settings;
        match event {
            TextEvent::Blur => {
                s.model_open = false;
                s.model_filter = false;
            }
            TextEvent::Change(_) => {
                s.model_open = true;
                s.model_filter = true;
            }
            _ => return,
        }
        s.active_model = None;
    }

    fn choose_model(&mut self, name: Option<String>, w: &mut Window, cx: &mut Cx) {
        if let Some(name) = name {
            self.fields["model"].update(cx, |f, cx| f.set_value(name, w, cx));
            self.view.settings.invalid = None;
        }
        self.model_input(&TextEvent::Blur);
        cx.notify();
    }

    fn model_picker(&self, model: Div, w: &Window, cx: &Cx) -> Stateful<Div> {
        let c = self.c();
        let s = &self.view.settings;
        let query = self.value("model", cx).to_lowercase();
        let options: Vec<_> = s
            .models
            .iter()
            .filter(|x| !s.model_filter || x.to_lowercase().contains(&query))
            .collect();
        let n = options.len();
        let active = s.active_model.filter(|i| *i < n);
        let visible = s.model_open && n > 0 && !self.busy;
        let mut picker = model
            .relative()
            .id("model-picker")
            .aria_expanded(visible)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|a, _, _, cx| {
                    a.view.settings.model_open = true;
                    cx.notify();
                }),
            )
            .capture_action(
                cx.listener(move |a, _: &gpui_component::input::MoveDown, _, cx| {
                    if n > 0 && !a.fields["model"].read(cx).is_composing(cx) {
                        let next = active.map_or(0, |i| (i + 1) % n);
                        let s = &mut a.view.settings;
                        s.model_open = true;
                        s.active_model = Some(next);
                        s.model_scroll.scroll_to_item(next);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .capture_action(
                cx.listener(move |a, _: &gpui_component::input::MoveUp, _, cx| {
                    if n > 0 && !a.fields["model"].read(cx).is_composing(cx) {
                        let next = (active.unwrap_or(0) + n - 1) % n;
                        let s = &mut a.view.settings;
                        s.model_open = true;
                        s.active_model = Some(next);
                        s.model_scroll.scroll_to_item(next);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            );
        if !visible {
            return picker;
        }
        let mut list = col()
            .absolute()
            .left_0()
            .right_0()
            .top(relative(1.))
            .occlude()
            .max_h((w.viewport_size().height * 0.3).min(px(240.)))
            .p(px(4.))
            .bg(c.bg)
            .border_1()
            .border_color(c.border)
            .rounded(px(12.))
            .id("model-options")
            .role(Role::ListBox)
            .aria_label(self.tr("Model", "모델"))
            .track_scroll(&s.model_scroll)
            .overflow_y_scroll();
        for (i, name) in options.iter().enumerate() {
            let value = (*name).clone();
            list = list.child(
                div()
                    .flex_none()
                    .id(("option", i))
                    .role(Role::ListBoxOption)
                    .aria_selected(active == Some(i))
                    .child(value.clone())
                    .cursor_pointer()
                    .p(px(8.))
                    .rounded(px(12.))
                    .when(active == Some(i), |d| {
                        d.bg(c.muted).aria_active_descendant()
                    })
                    .hover(move |d| d.bg(c.muted))
                    .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                    .on_click(
                        cx.listener(move |a, _, w, cx| a.choose_model(Some(value.clone()), w, cx)),
                    ),
            );
        }
        let selected = active.map(|i| options[i].clone());
        picker = picker
            .capture_action(
                cx.listener(move |a, _: &gpui_component::input::Enter, w, cx| {
                    if !a.fields["model"].read(cx).is_composing(cx) {
                        a.choose_model(selected.clone(), w, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .capture_key_down(cx.listener(|a, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" && !e.keystroke.is_ime_in_progress() {
                    a.choose_model(None, w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(deferred(list));
        picker
    }

    fn key_editor(
        &self,
        id: &'static str,
        input: Entity<InputState>,
        remove: bool,
        modal: Option<KeyDialog>,
        cx: &Cx,
    ) -> Div {
        let caption = if remove {
            self.tr("Confirm deletion", "삭제 확인")
        } else {
            self.tr("Check and save", "확인 후 저장")
        };
        let mut group = row().items_end();
        if !remove {
            group = group.child(
                col().flex_1().child(
                    Input::new(
                        if modal.is_some() {
                            "api-key-dialog"
                        } else {
                            "api-key-inline"
                        },
                        &input,
                    )
                    .label(format!("{} {}", label(id), self.tr("API key", "API 키")))
                    .show_check(false)
                    .min_height(px(if self.view.product.phone { 44. } else { 36. }))
                    .theme(self.theme())
                    .disabled(self.busy),
                ),
            );
        }
        let generation = self.auth.generation;
        let route = self.view.route;
        let field = input.clone();
        let save = move |a: &mut Desktop, w: &mut Window, cx: &mut Cx| {
            if a.busy || a.auth.generation != generation || a.view.route != route {
                return;
            }
            if remove && (a.view.data.index.partial || a.poll_error.is_some()) {
                return;
            }
            let Some(owner) = a.view.client.clone() else {
                return;
            };
            // Never put a key in action history, draft storage or a retry payload.
            let value = (!remove).then(|| input.read(cx).value(cx).trim().to_owned());
            if value.as_ref().is_some_and(String::is_empty) {
                input.read(cx).focus_handle(cx).focus(w, cx);
                return;
            }
            let editor = input.clone();
            let dialog = modal.clone();
            if let Some(d) = &dialog {
                d.handle.set_error(None, w);
                d.handle.set_busy(true, w);
            }
            a.task(cx, move || Ok(owner.save_key(id, value.as_deref())), move |a, result,w,cx| {
                if let Some(d)=&dialog {
                    d.handle.set_busy(false,w);
                }
                if a.view.route != route {return;}
                if let Err(error)=result {
                    if let Some(d) = dialog {
                        if matches!(error,Error::Ended) {
                            d.handle.close(w,cx);
                            a.failure(error);
                            return;
                        }
                        let text = if remove {
                            a.tr("Couldn’t confirm deletion. Check the key status and try again.", "삭제를 확인하지 못했습니다. 키 상태를 확인하고 다시 시도하세요.")
                        } else {
                            a.tr("Couldn’t verify the key. Check it and try again.", "키를 확인하지 못했습니다. 키를 확인하고 다시 시도하세요.")
                        };
                        d.handle.set_error(Some(text.into()),w);
                    } else {
                        a.failure(error);
                    }
                    return;
                }
                editor.update(cx, |f,cx|f.set_value("",w,cx));
                let s = &mut a.view.settings;
                if let Some(keys) = &mut s.keys {
                    let provider = if id=="openai" { &mut keys.openai } else { &mut keys.anthropic };
                    provider.configured = !remove;
                }
                let selected = s.server && s.provider == id;
                if selected {
                    s.key = None;
                    s.focus_model = !remove;
                }
                if let Some(d)=dialog {
                    d.editing.update(cx,|edit,_|*edit=None);
                    if selected && !remove {
                        d.handle.close(w,cx);
                    } else {
                        d.close.focus(w,cx);
                    }
                }
                if selected {a.models(cx);}
            });
        };
        let enter = save.clone();
        let button = self
            .button(caption, cx, save)
            .disabled(self.busy)
            .size(ButtonSize::Default)
            .when(remove, |b| {
                b.theme(self.theme().customize(|t| t.foreground = t.destructive))
            });
        col()
            .when(self.view.product.phone, |d| d.w_full())
            .when(!self.view.product.phone, |d| d.flex_1())
            .child(
                group
                    .child(button)
                    .id("save-key")
                    .capture_key_down(cx.listener(move |a, e: &KeyDownEvent, w, cx| {
                        if e.keystroke.key == "enter" && !remove && !field.read(cx).is_composing(cx)
                        {
                            cx.stop_propagation();
                            enter(a, w, cx);
                            cx.notify();
                        }
                    })),
            )
    }

    fn manage_keys(&mut self, w: &mut Window, cx: &mut Cx) {
        let target = cx.weak_entity();
        let generation = self.auth.generation;
        let focus = w.focused(cx).unwrap_or_else(|| self.focus.clone());
        let dialog = KeyDialog {
            handle: DialogHandle::default(),
            close: cx.focus_handle().tab_stop(true),
            editing: cx.new(|_| None),
        };
        let footer = dialog.clone();
        let theme = self.theme();
        let close = self.tr("Close", "닫기");
        crate::product::dialog(self.tr("API keys","API 키"))
            .theme(theme)
            .controlled(&dialog.handle)
            .style(DialogStyle {
                width: Some(px(440.).min(w.viewport_size().width-px(32.))),
                sheet_below:px(0.),
                gap:Some(px(16.)),
                padding:Some(px(24.).into()),
                ..Default::default()
            })
            .show_close_button(false)
            .description(self.tr(
                "All departments in this workspace share these keys. Deleting a key stops coordinators using it from answering.",
                "이 워크스페이스의 모든 부서가 함께 씁니다. 키를 지우면 그 업체를 쓰는 코디네이터가 답할 수 없습니다.",
            ))
            .body(move|_,cx|target.update(cx,|a,cx|{
                if generation!=a.auth.generation {return col();}
                a.key_rows(&dialog,cx)
            }).unwrap_or_else(|_|col()))
            .footer(move|_,_|{
                let action=footer.handle.clone();
                row().justify_end().flex_none().child(
                    Button::new("close-keys").theme(theme).track_focus(&footer.close)
                    .disabled(footer.handle.is_busy()).label(close)
                    .on_click(move|_,w,cx|action.close(w,cx)))
            })
            .open(&self.stack,focus,w,cx);
    }

    fn key_rows(&self, dialog: &KeyDialog, cx: &Cx) -> Div {
        let c = self.c();
        let mut rows = dialog_picture(move || {
            col()
                .flex_none()
                .border_1()
                .border_color(c.border)
                .rounded(px(16.))
        });
        let Some(keys) = &self.view.settings.keys else {
            return rows;
        };
        for p in ["openai", "anthropic"] {
            let has = configured(keys, p);
            let used = self
                .view
                .data
                .index
                .departments
                .iter()
                .filter(|d| {
                    d.coordinator_config
                        .as_ref()
                        .is_some_and(|s| s.provider == p)
                })
                .map(|d| d.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let mut status = if has {
                self.tr("Saved", "저장됨")
            } else {
                self.tr("No key", "키 없음")
            }
            .to_string();
            if !used.is_empty() {
                status.push_str(&if self.ko {
                    format!(" · {used}에서 사용 중")
                } else {
                    format!(" · Used by {used}")
                });
            }
            let mut section = dialog_picture(move || {
                col()
                    .flex_none()
                    .gap(px(16.))
                    .p(px(12.))
                    .when(p == "anthropic", |d| d.border_t_1().border_color(c.border))
            });
            let mut line = row().child(dialog_picture(move || {
                col()
                    .flex_1()
                    .child(div().font_weight(FontWeight::MEDIUM).child(label(p)))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(c.sub)
                            .child(status.clone()),
                    )
            }));
            if let Some((id, remove, editor)) = dialog.editing.read(cx).clone()
                && id == p
            {
                let d = dialog.clone();
                line = line.child(
                    self.keyed_button(
                        format!("cancel-{p}"),
                        self.tr("Cancel", "취소"),
                        cx,
                        move |_, w, cx| {
                            d.editing.update(cx, |s, _| *s = None);
                            d.handle.set_error(None, w);
                            d.close.focus(w, cx);
                            cx.notify();
                        },
                    )
                    .disabled(self.busy)
                    .size(ButtonSize::Default),
                );
                section = section.child(line);
                if remove {
                    let mut warning = if self.ko {
                        format!("{} 키를 삭제할까요?", label(p))
                    } else {
                        format!("Delete the {} key?", label(p))
                    };
                    if !used.is_empty() {
                        warning.push_str(&if self.ko {
                            format!(" {used}에서 답변할 수 없게 됩니다.")
                        } else {
                            format!(" {used} will no longer be able to answer.")
                        });
                    }
                    section = section.child(
                        dialog_picture(move || div().child(warning.clone()))
                            .id("delete-warning")
                            .role(Role::Alert),
                    );
                }
                if remove && (self.view.data.index.partial || self.poll_error.is_some()) {
                    let text = self.tr(
                        "Couldn’t check all departments. Reload before deleting.",
                        "모든 부서를 확인할 수 없습니다. 삭제하기 전에 다시 불러오세요.",
                    );
                    section = section.child(dialog_picture(move || {
                        div().text_size(px(13.)).text_color(c.sub).child(text)
                    }));
                } else {
                    section =
                        section.child(self.key_editor(p, editor, remove, Some(dialog.clone()), cx));
                }
            } else {
                for remove in [false, true] {
                    if (remove && !has) || (!remove && !keys.available) {
                        continue;
                    }
                    let caption = if remove {
                        self.tr("Delete", "삭제")
                    } else if has {
                        self.tr("Replace", "교체")
                    } else {
                        self.tr("Add", "추가")
                    };
                    let d = dialog.clone();
                    line = line.child(
                        self.keyed_button(
                            format!("key-{p}-{remove}"),
                            caption,
                            cx,
                            move |a, w, cx| {
                                d.handle.set_error(None, w);
                                let placeholder =
                                    format!("{} {}", label(p), a.tr("API key", "API 키"));
                                let editor = cx.new(|cx| {
                                    InputState::builder()
                                        .placeholder(placeholder)
                                        .masked(true)
                                        .build(w, cx)
                                });
                                if !remove {
                                    editor.read(cx).focus_handle(cx).focus(w, cx);
                                }
                                d.editing.update(cx, |s, _| *s = Some((p, remove, editor)));
                                cx.notify();
                            },
                        )
                        .aria_label(format!("{caption} · {}", label(p)))
                        .disabled(self.busy)
                        .size(ButtonSize::Default)
                        .when(remove, |b| {
                            b.theme(self.theme().customize(|t| t.foreground = t.destructive))
                        }),
                    );
                }
                section = section.child(line);
            }
            rows = rows.child(section);
        }
        rows
    }
}
