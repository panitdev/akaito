//! Department settings. Polls can replace the index during an edit. Retain
//! the original settings to compare on save, including on a lost receipt.
use super::*;
use akaito_desktop::tokens::{QUIET, STRONG};
use std::sync::LazyLock;

#[derive(Default)]
pub(crate) struct Settings {
    base: Option<Department>,
    server: bool,
    provider: String,
    keys: Option<Providers>,
    models: Vec<String>,
    pub(crate) key: Option<Entity<InputState>>,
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
 let Ok(list)=result else{return};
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
        let mut repos = Select::new("repository", self.stack.clone())
            .theme(self.theme())
            .placeholder(self.tr("Select a repository", "저장소 선택"));
        let mut agents = Select::new("runtime", self.stack.clone())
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
                let mut name = format!("{} · {}", r.name, machine.name);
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
                            if rt == "fake" {
                                self.tr("Simulation", "시뮬레이션").to_string()
                            } else {
                                rt.clone()
                            },
                        );
                    }
                }
            }
        }
        let enabled = selected.is_some_and(|m| m.runtimes.contains(&self.view.runtime));
        let machine = selected.map_or_else(
            || self.tr("machine", "머신").to_string(),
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
                field(self.tr("Repository", "저장소")).child(repos.disabled(self.busy).on_change(
                    cx.processor(|a, id: SharedString, _, cx| {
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
                    }),
                )),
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
        let workers = section(c)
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
                    .gap(px(12.))
                    .child(field(self.tr("Agent", "에이전트")).w(px(180.)).child(
                        agents.disabled(self.busy).on_change(cx.processor(
                            |a, value: SharedString, _, cx| {
                                a.view.runtime = value.to_string();
                                cx.notify();
                            },
                        )),
                    ))
                    .child(
                        self.field(
                            "limit",
                            self.tr("Issues running at once", "동시에 실행할 이슈 수"),
                            &dep.map_or(2, |d| d.run_limit).to_string(),
                            w,
                            cx,
                        )
                        .flex_1(),
                    ),
            )
            .when(!enabled, |d| {
                d.child(self.small(self.tr(
                    "Pair a machine and register a repository first.",
                    "먼저 머신을 연결하고 저장소를 등록하세요.",
                )))
                .child(self.button(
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
        let invalid = !valid(name.trim(), 120)
            || (!coordinator_name.trim().is_empty() && !valid(coordinator_name.trim(), 120))
            || limit == 0
            || (state.server
                && (!valid(model.trim(), 240) || model.contains(['\u{2028}', '\u{2029}'])));
        let payload = if let Some(d) = dep {
            json!({"action":"save_department","department_id":d.id,"expected_settings":saved(d),"settings":settings})
        } else {
            json!({"action":"create_department","settings":settings})
        };
        let button = self.button(
            if dep.is_some() {
                self.tr("Save", "저장")
            } else {
                self.tr("Create department", "부서 만들기")
            },
            cx,
            move |a, _, cx| {
                if invalid {
                    a.error = Some(Error::Invalid);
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
                    self.tr("Reload", "다시 불러오기"),
                    cx,
                    |a, _, cx| a.edit(a.view.route.department, cx),
                ))
            })
            .child(row().child(self.primary(button).disabled(disabled)));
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
        let mut panel = col().gap(px(12.));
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
            .overflow_hidden();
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
                            .border(px(if selected { 5. } else { 1. }))
                            .border_color(if selected { c.primary } else { c.border }),
                    )
                    .child(
                        col()
                            .flex_1()
                            .child(caption.clone())
                            .child(self.small(help)),
                    )
                    .id(if remote { "server" } else { "machine" })
                    .role(Role::RadioButton)
                    .aria_label(caption)
                    .tab_stop(!disabled)
                    .when(!disabled, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(c.muted))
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
        if s.server && keys.available {
            let p = s.provider.clone();
            let providers = Select::new("provider", self.stack.clone())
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
            let mut pair = row().gap(px(12.)).items_start().child(
                field(self.tr("Provider", "제공업체"))
                    .w(px(180.))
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
                    .flex_1();
                let query = self.value("model", cx).to_lowercase();
                if let Some(editor) = self.fields.get("model")
                    && editor.read(cx).focus_handle(cx).is_focused(w)
                {
                    let mut list = col()
                        .id("model-options")
                        .max_h(px(180.))
                        .overflow_y_scroll();
                    for name in self
                        .view
                        .settings
                        .models
                        .iter()
                        .filter(|x| x.to_lowercase().contains(&query))
                    {
                        let name = name.clone();
                        list = list.child(
                            div()
                                .id(SharedString::from(name.clone()))
                                .child(name.clone())
                                .cursor_pointer()
                                .p(px(6.))
                                .hover(move |d| d.bg(c.muted))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |a, _, w, cx| {
                                        if let Some(field) = a.fields.get("model") {
                                            field.update(cx, |f, cx| {
                                                f.set_value(name.clone(), w, cx)
                                            });
                                        }
                                        cx.notify();
                                    }),
                                ),
                        );
                    }
                    model = model.child(list);
                }
                pair = pair.child(model);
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
                pair = pair.child(self.key_editor(id, key, false, false, cx));
                message=self.tr("Saved keys are never shown again. Save the key to choose a model.","저장한 키는 다시 표시되지 않습니다. 키를 저장하면 모델을 고를 수 있습니다.").into();
            }
            panel = panel.child(pair).child(self.small(message));
        } else if s.server {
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
    fn key_editor(
        &self,
        id: &'static str,
        input: Entity<InputState>,
        remove: bool,
        modal: bool,
        cx: &Cx,
    ) -> Div {
        let caption = if remove {
            self.tr("Delete", "삭제")
        } else {
            self.tr("Save key", "키 저장")
        };
        let mut group = row().flex_1().items_end();
        if !remove {
            group = group.child(
                col().flex_1().child(
                    Input::new(
                        if modal {
                            "api-key-dialog"
                        } else {
                            "api-key-inline"
                        },
                        &input,
                    )
                    .label(format!("{} {}", label(id), self.tr("API key", "API 키")))
                    .theme(self.theme())
                    .disabled(self.busy),
                ),
            );
        }
        let generation = self.auth.generation;
        let route = self.view.route;
        group.child(
            self.button(caption, cx, move |a, _, cx| {
                if a.busy || a.auth.generation != generation || a.view.route != route {
                    return;
                }
                if remove && (a.view.data.index.partial || a.poll_error.is_some()) {
                    a.error = Some(Error::Invalid);
                    return;
                }
                let Some(owner) = a.view.client.clone() else {
                    return;
                };
                let value = (!remove).then(|| input.read(cx).value(cx).trim().to_owned());
                if value.as_ref().is_some_and(String::is_empty) {
                    return;
                }
                // Never put a key in action history, draft storage or a retry payload.
                let editor = input.clone();
                a.task(
                    cx,
                    move || owner.save_key(id, value.as_deref()),
                    move |a, (), w, cx| {
                        editor.update(cx, |f, cx| f.set_value("", w, cx));
                        if a.view.route != route {
                            return;
                        }
                        if modal {
                            a.stack.close(w, cx);
                        }
                        a.view.settings.key = None;
                        a.providers(cx);
                    },
                );
            })
            .disabled(self.busy),
        )
    }
    fn manage_keys(&mut self, w: &mut Window, cx: &mut Cx) {
        let target = cx.weak_entity();
        let generation = self.auth.generation;
        let focus = w.focused(cx).unwrap_or_else(|| self.focus.clone());
        let editing = cx.new(|_| None::<(&'static str, bool, Entity<InputState>)>);
        charlotte_gpui::Dialog::new(self.tr("API keys","API 키")).theme(self.theme()).show_close_button(false)
 .description(self.tr("All departments in this workspace share these keys. Deleting a key stops coordinators using it from answering.","이 워크스페이스의 모든 부서가 함께 씁니다. 키를 지우면 그 업체를 쓰는 코디네이터가 답할 수 없습니다."))
 .body(move|_,cx|target.update(cx,|a,cx|{
 let mut rows=col().gap(px(12.));
 if generation!=a.auth.generation{return rows}
 let Some(keys)=&a.view.settings.keys else{return rows};
 for p in ["openai","anthropic"]{
 let has=configured(keys,p);
 let used=a.view.data.index.departments.iter().filter(|d|d.coordinator_config.as_ref().is_some_and(|s|s.provider==p)).map(|d|d.name.as_str()).collect::<Vec<_>>().join(", ");
 let mut status=if has{a.tr("Saved","저장됨")}else{a.tr("No key","키 없음")}.to_string();
 if !used.is_empty(){status.push_str(&if a.ko{format!(" · {used}에서 사용 중")}else{format!(" · Used by {used}")});}
 let mut line=row().child(col().flex_1().child(title(label(p))).child(a.small(status)));
 if let Some((id,remove,editor))=editing.read(cx).clone()&&id==p{
 let state=editing.clone();
 line=line.child(a.keyed_button(format!("cancel-{p}"),a.tr("Cancel","취소"),cx,move|_,_,cx|{state.update(cx,|s,_|*s=None);cx.notify();}).disabled(a.busy));
 rows=rows.child(line);
 if remove{
 rows=rows.child(if a.ko{format!("{} 키를 삭제할까요?",label(p))}else{format!("Delete the {} key?",label(p))});
 if a.view.data.index.partial||a.poll_error.is_some(){rows=rows.child(a.small(a.tr("Couldn’t check all departments. Reload before deleting.","모든 부서를 확인할 수 없습니다. 삭제하기 전에 다시 불러오세요.")));continue}
 }
 rows=rows.child(a.key_editor(p,editor,remove,true,cx));
 }else{
 for remove in [false,true]{
 if (remove&&!has)||(!remove&&!keys.available){continue}
 let caption=if remove{a.tr("Delete","삭제")}else if has{a.tr("Replace","교체")}else{a.tr("Add","추가")};
 let state=editing.clone();
 line=line.child(a.keyed_button(format!("key-{p}-{remove}"),caption,cx,move|_,w,cx|{
 let editor=cx.new(|cx|InputState::builder().masked(true).build(w,cx));
 state.update(cx,|s,_|*s=Some((p,remove,editor)));cx.notify();
 }).aria_label(format!("{caption} · {}",label(p))).disabled(a.busy));
 }
 rows=rows.child(line);
 }
 }
 rows
 }).unwrap_or_else(|_|col())).cancel_label(self.tr("Close","닫기")).open(&self.stack,focus,w,cx);
    }
}
