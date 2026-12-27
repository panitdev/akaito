use super::*;
use local::Operation;

impl Desktop {
    pub(super) fn machines(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let mut body = column()
            .child(self.small(self.tr("Departments organize work, not access. Agents share the daemon user's files and logins.","부서는 작업을 구분하지만 접근을 격리하지 않습니다. 에이전트는 데몬 사용자의 파일과 로그인을 공유합니다.")));
        let owner = self.view.client.clone().unwrap();
        if self.view.data.index.machines.is_empty() {
            body = body.child(title(self.tr("Pair your first machine", "첫 기기 연결")));
        }
        for machine in &self.view.data.index.machines {
            let id = machine.id;
            let mut card = self
                .box_card()
                .id(SharedString::from(id.to_string()))
                .child(
                    row()
                        .child(title(&machine.name))
                        .child(space())
                        .child(self.status_icon(&machine.status))
                        .child(self.status(&machine.status)),
                );
            for repo in &machine.repositories {
                card = card.child(self.small(format!(
                    "{} · {}",
                    repo.name,
                    self.tr("Registered", "등록됨")
                )));
            }
            if machine.status != "revoked" {
                if self.view.confirm == Some(id) {
                    let api = owner.clone();
                    card = card.child(
                        col()
                            .gap_2()
                            .child(self.tr(
                                "Permanently disconnect this machine and its runs?",
                                "이 기기와 실행 중인 작업의 연결을 영구 해제할까요?",
                            ))
                            .child(
                                row()
                                    .child(self.button(
                                        self.tr("Cancel", "취소"),
                                        cx,
                                        |a, _, _| a.view.confirm = None,
                                    ))
                                    .child(self.button(
                                        self.tr("Revoke access", "접근 권한 해제"),
                                        cx,
                                        move |a, _, cx| {
                                            let api = api.clone();
                                            a.task(
                                                cx,
                                                move || api.revoke(id),
                                                |a, _, _, _| a.view.confirm = None,
                                            );
                                        },
                                    )),
                            )
                            .with_animation(
                                "confirm",
                                Animation::new(Duration::from_millis(160)),
                                |v, t| v.opacity(t),
                            ),
                    );
                } else {
                    card = card.child(row().child(self.button(
                        self.tr("Revoke", "연결 해제"),
                        cx,
                        move |a, _, _| a.view.confirm = Some(id),
                    )));
                }
            }
            body = body.child(card);
        }
        let mut pair = row().flex_wrap().child(self.primary(self.button(
            self.tr("Generate code", "연결 코드 발급"),
            cx,
            move |a, _, cx| {
                let api = owner.clone();
                a.task(
                    cx,
                    move || api.pair(),
                    |a, code, _, _| {
                        if a.view.route.page == Page::Machines {
                            a.view.pairing = Some(code)
                        }
                    },
                );
            },
        )));
        if let Some(code) = &self.view.pairing {
            pair = pair
                .child(title(&code.code))
                .child(self.small(format!("{} s", (code.expires_at - now()).max(0) / 1000)))
                .child(self.button(
                    self.tr("Pair this machine", "이 기기 연결"),
                    cx,
                    |a, _, cx| {
                        if !a.busy
                            && let Some(code) = a.view.pairing.take()
                            && code.expires_at > now()
                        {
                            a.local(
                                Operation::Pair {
                                    server: a.session.as_ref().unwrap().server().into(),
                                    code: code.code,
                                },
                                cx,
                            );
                        }
                    },
                ))
                .child(self.button("×", cx, |a, _, _| a.view.pairing = None));
        }
        let warning=self.tr(
            "One use in ten minutes. Pairing codes can appear briefly in the process list.",
            "10분 동안 한 번 사용할 수 있습니다. 연결 코드가 프로세스 목록에 잠시 표시될 수 있습니다.",
        );
        let destination=self.tr(
            "Install a trusted Linux CLI binary into ~/.local/bin/akaito. Existing files are never replaced.",
            "신뢰하는 Linux CLI 실행 파일을 ~/.local/bin/akaito에 설치합니다. 기존 파일은 덮어쓰지 않습니다.",
        );
        let install = self.button(self.tr("Install CLI", "CLI 설치"), cx, |a, _, cx| {
            a.local(Operation::Install(a.value("binary", cx)), cx);
        });
        let register = self.button(
            self.tr("Register repository", "저장소 등록"),
            cx,
            |a, _, cx| {
                a.local(Operation::Register(a.value("repository", cx)), cx);
            },
        );
        let start = self.button(self.tr("Start daemon", "데몬 시작"), cx, |a, _, cx| {
            a.local(Operation::Start, cx)
        });
        body = body
            .child(pair)
            .child(self.small(warning))
            .child(title(self.tr("Local daemon", "로컬 데몬")).mt_3())
            .child(self.small(destination))
            .child(self.field(
                "binary",
                self.tr("Absolute path to akaito", "akaito 절대 경로"),
                "",
                w,
                cx,
            ))
            .child(row().child(install))
            .child(self.field(
                "repository",
                self.tr(
                    "Absolute path to a trusted Git checkout",
                    "신뢰하는 Git 저장소의 절대 경로",
                ),
                "",
                w,
                cx,
            ))
            .child(row().flex_wrap().child(register).child(start));
        pane()
            .child(
                self.bar()
                    .child(title(self.tr("Machines", "기기")))
                    .child(
                        self.button(self.tr("＋ Department", "＋ 부서"), cx, |a, _, _| {
                            a.edit(false)
                        }),
                    ),
            )
            .child(scroll("machines").child(body))
    }
    pub(super) fn edit(&mut self, existing: bool) {
        for field in ["department", "coordinator", "limit"] {
            self.fields.remove(field);
        }
        let dep = self
            .view
            .data
            .index
            .departments
            .iter()
            .find(|d| existing && Some(d.id) == self.view.route.department);
        self.view.repository = dep.map(|d| d.repository.id);
        self.view.runtime = dep
            .map(|d| d.runtime.clone())
            .unwrap_or_else(|| "fake".into());
        self.navigate(Route {
            department: dep.map(|d| d.id),
            page: if existing {
                Page::Edit
            } else {
                Page::Department
            },
            issue: None,
        });
    }
    pub(super) fn form(&mut self, w: &mut Window, cx: &mut Cx) -> Div {
        let route = self.view.route;
        let mut body = column();
        let header = match route.page {
            Page::NewIssue => self.tr("New issue", "새 이슈"),
            Page::Edit => self.tr("Department settings", "부서 설정"),
            _ => self.tr("New department", "새 부서"),
        };
        if route.page == Page::NewIssue {
            let create = self.button(
                self.tr("Create issue", "이슈 만들기"),
                cx,
                move |a, _, cx| {
                    let title = a.value("title", cx);
                    let body = a.value("body", cx);
                    a.submit(
                        json!({
                            "action":"create_issue",
                            "department_id":route.department,
                            "title":title,
                            "body":body,
                        }),
                        cx,
                    );
                },
            );
            body = body
                .child(self.field("title", self.tr("Title", "제목"), "", w, cx))
                .child(self.field("body", self.tr("Description", "설명"), "", w, cx))
                .child(row().child(self.primary(create)));
        } else {
            let dep = self
                .view
                .data
                .index
                .departments
                .iter()
                .find(|d| Some(d.id) == route.department)
                .cloned();
            let override_name = dep
                .as_ref()
                .filter(|d| d.name_overridden)
                .map_or("", |d| &d.coordinator.name);
            body = body
                .child(self.field(
                    "department",
                    self.tr("Department", "부서"),
                    dep.as_ref().map_or("", |d| &d.name),
                    w,
                    cx,
                ))
                .child(self.field(
                    "coordinator",
                    self.tr("Coordinator · optional", "코디네이터 · 선택 사항"),
                    override_name,
                    w,
                    cx,
                ))
                .child(self.field(
                    "limit",
                    self.tr("Concurrent issue runs", "동시 이슈 실행 수"),
                    &dep.as_ref().map_or(2, |d| d.run_limit).to_string(),
                    w,
                    cx,
                ))
                .child(title(self.tr("Repository", "저장소")));
            let mut has_repo = false;
            for machine in self
                .view
                .data
                .index
                .machines
                .iter()
                .filter(|m| m.status != "revoked")
            {
                for repo in &machine.repositories {
                    let id = repo.id;
                    has_repo = true;
                    let selected = self.view.repository == Some(id);
                    let line = row()
                        .p_2()
                        .rounded_lg()
                        .when(selected, |v| v.bg(self.c().muted))
                        .child(if selected { "●" } else { "○" })
                        .child(clip(format!("{} / {}", machine.name, repo.name)));
                    body = body.child(self.hit(line, id.to_string(), cx, move |a, _, _, _| {
                        a.view.repository = Some(id)
                    }));
                    if selected {
                        let mut options = row().flex_wrap();
                        for runtime in &machine.runtimes {
                            let key = runtime.clone();
                            let name = if key == "fake" {
                                self.tr("Simulation", "시뮬레이션")
                            } else {
                                runtime.as_str()
                            };
                            options = options.child(self.button(
                                format!(
                                    "{} {}",
                                    if *runtime == self.view.runtime {
                                        "●"
                                    } else {
                                        "○"
                                    },
                                    name
                                ),
                                cx,
                                move |a, _, _| a.view.runtime = key.clone(),
                            ));
                        }
                        body = body.child(options);
                    }
                }
            }
            if !has_repo {
                body = body
                    .child(self.small(self.tr(
                        "Pair a machine and register a repository first.",
                        "먼저 기기를 연결하고 저장소를 등록하세요.",
                    )))
                    .child(self.button(self.tr("Machines", "기기"), cx, |a, _, _| {
                        a.navigate(Route {
                            page: Page::Machines,
                            ..Default::default()
                        })
                    }));
            }
            if let Some(repo) = self.view.repository {
                let label = if dep.is_some() {
                    self.tr("Save", "저장")
                } else {
                    self.tr("Create department", "부서 만들기")
                };
                let save = self.button(label, cx, move |a, _, cx| {
                    let settings = json!({
                       "name":a.value("department",cx),
                       "coordinator_name":a.value("coordinator",cx),
                       "repository_id":repo,
                       "runtime":a.view.runtime,
                       "run_limit":a.value("limit",cx).parse::<u8>().unwrap_or(0),
                    });
                    let action = if let Some(id) = route.department {
                        json!({"action":"update_department","department_id":id,"settings":settings})
                    } else {
                        json!({"action":"create_department","settings":settings})
                    };
                    a.submit(action, cx);
                });
                body = body.child(row().child(self.primary(save)));
            }
        }
        pane()
            .child(
                self.bar()
                    .child(self.button("‹", cx, |a, _, _| a.back()))
                    .child(title(header)),
            )
            .child(scroll("form").child(body))
    }
}
