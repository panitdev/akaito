import type {
  ComposerProps,
  FrameProps,
  Group,
  IssueItem,
  LoadedIssuePageProps,
  IssueRef,
  IssueState,
  IssuesPageProps,
  Person,
  LoadedQuickIssueProps,
  Reply,
  RoomProps,
  TextPart,
  TimelineItem,
  UnloadedIssueProps,
} from "./types";

// Made-up data for the preview page. It shows the finished idea, including
// parts that have no source in the API yet.
export function sample(language: "en" | "ko", now = Date.now()) {
  const t = (en: string, ko: string) => (language === "ko" ? ko : en);
  const ago = (minutes: number) => now - minutes * 60_000;
  const nothing = () => {};
  const person = (kind: Person["kind"], name: string): Person => ({
    id: name.toLowerCase(),
    kind,
    name,
  });

  const mina = person("human", "Mina");
  const backend = person("coordinator", "Backend");
  const web = person("coordinator", "Web");
  const infrastructure = person("coordinator", "Infrastructure");
  const tansy = person("worker", "Tansy");
  const juniper = person("worker", "Juniper");
  const sorrel = person("worker", "Sorrel");
  const alder = person("worker", "Alder");
  const rowan = person("worker", "Rowan");
  const clover = person("worker", "Clover");
  const hazel = person("worker", "Hazel");
  const linden = person("worker", "Linden");

  function issue(
    room: Person,
    number: number,
    title: string,
    worker: Person | null,
    group: Group,
    status: IssueState,
    state: string,
    minutes: number,
  ): IssueItem {
    const id = `${room.id}-${number}`;
    return {
      id,
      number,
      title,
      href: "#quick",
      departmentId: room.id,
      departmentName: room.name,
      worker,
      group,
      status,
      state,
      openedBy: room,
      initiatedBy: mina,
      updatedAt: ago(minutes),
    };
  }
  const reconnect = issue(
    backend,
    14,
    t("Resume work after a lost connection", "연결이 끊겨도 하던 일 이어가기"),
    tansy,
    "working",
    "running",
    t("Tansy is working", "Tansy가 일하는 중"),
    5,
  );
  const duplicate = issue(
    backend,
    15,
    t("Never assign the same work twice", "같은 일을 두 번 맡지 않게 하기"),
    juniper,
    "needs_you",
    "waiting_approval",
    t("Juniper is waiting for permission", "Juniper가 허용을 기다려요"),
    2,
  );
  const pairing = issue(
    backend,
    12,
    t("Expire pairing codes after 10 minutes", "페어링 코드 10분 뒤 만료"),
    sorrel,
    "needs_you",
    "in_review",
    t("Ready for your review", "내가 보면 끝나요"),
    4,
  );
  const history = issue(
    backend,
    16,
    t("Find an issue’s history faster", "이슈별 기록 빨리 찾기"),
    alder,
    "next",
    "queued",
    t("Alder starts when a slot is free", "자리가 나면 Alder가 시작해요"),
    30,
  );
  const credentials = issue(
    backend,
    9,
    t("Store credentials safely", "자격 증명 안전하게 저장"),
    rowan,
    "done",
    "done",
    t("Finished", "마무리했어요"),
    1500,
  );
  const reading = issue(
    web,
    7,
    t("Keep your place when messages arrive", "메시지가 와도 읽던 자리 지키기"),
    clover,
    "working",
    "running",
    t("Clover is working", "Clover가 일하는 중"),
    12,
  );
  const scrolling = issue(
    web,
    8,
    t("Smoother lists on phones", "휴대폰에서 목록 부드럽게"),
    hazel,
    "needs_you",
    "failed",
    t("Hazel got stuck and stopped", "Hazel이 막혀서 멈췄어요"),
    10,
  );
  const deploy = issue(
    infrastructure,
    5,
    t("Deploy staging automatically", "스테이징 자동 배포"),
    linden,
    "next",
    "queued",
    t(
      "Linden starts when home-server is on",
      "home-server가 켜지면 Linden이 시작해요",
    ),
    50,
  );
  const issues = [
    duplicate,
    pairing,
    scrolling,
    reconnect,
    reading,
    history,
    deploy,
    credentials,
  ];

  const open: Reply = { id: "open", label: t("Open issue", "이슈 열기") };
  const review: Reply[] = [
    { id: "mark_done", label: t("Mark done", "마무리하기"), primary: true },
    open,
  ];
  const approval: Reply[] = [
    { id: "allow_once", label: t("Allow once", "이번만 허용"), primary: true },
    { id: "deny", label: t("Deny", "거절") },
  ];
  const resume: Reply[] = [
    { id: "continue", label: t("Continue", "이어서 하기"), primary: true },
    open,
  ];

  let serial = 0;
  function say(
    from: Person,
    minutes: number,
    body: TextPart[],
    more: { to?: Person | Person[] } & Partial<
      Omit<Extract<TimelineItem, { type: "message" }>, "to">
    > = {},
  ): TimelineItem {
    return {
      type: "message",
      id: `message-${++serial}`,
      from,
      at: ago(minutes),
      body,
      ...more,
      to: more.to ? [more.to].flat() : [],
    };
  }
  function event(
    kind: Extract<TimelineItem, { type: "event" }>["kind"],
    by: Person | null,
    minutes: number,
    text: string,
    more: {
      status?: Extract<TimelineItem, { type: "event" }>["status"];
      issue?: IssueRef;
    } = {},
  ): TimelineItem {
    return {
      type: "event",
      id: `event-${++serial}`,
      kind,
      by,
      at: ago(minutes),
      text,
      ...more,
    };
  }
  function composer(
    to: Person | null,
    recipients: Person[],
    note?: string,
    mentions = recipients,
  ): ComposerProps {
    return {
      draft: "",
      onDraft: nothing,
      to,
      recipients,
      mentions,
      onTo: nothing,
      onSend: async () => ({ animate: true, prompt: true }),
      state: "ready",
      note,
    };
  }

  const reviewText = t(
    "Pairing codes now expire after 10 minutes. Could you take a look?",
    "페어링 코드가 10분 뒤 만료되게 했어요. 봐 주실래요?",
  );
  const permissionText = t(
    "May I run this command on desktop?",
    "desktop에서 이 명령을 실행해도 될까요?",
  );

  const command = "cargo install sqlx-cli";
  const timeLeft = t("28 minutes left to answer", "28분 안에 답해 주세요");

  const room: RoomProps = {
    name: backend.name,
    coordinator: backend,
    onNew: nothing,
    members: [backend, tansy, juniper, sorrel, alder],
    place: t("Works on desktop · on", "desktop에서 일해요 · 켜짐"),
    settingsHref: "#settings",
    backHref: "#rooms",
    items: [
      say(
        mina,
        16,
        [
          t(
            "Work stops when my laptop sleeps, and sometimes two workers take the same job.",
            "노트북이 잠들면 하던 일이 끊기고, 같은 일을 두 명이 맡기도 해요.",
          ),
        ],
        { to: backend },
      ),
      say(
        backend,
        14,
        [
          t(
            "I’ll split this into two issues, for Tansy and Juniper.",
            "이슈 두 개로 나눌게요. Tansy와 Juniper가 맡아요.",
          ),
        ],
        { to: mina, issues: [reconnect, duplicate] },
      ),
      {
        type: "exchange",
        id: "exchange-1",
        people: [tansy, backend, juniper],
        summary: t(
          "Backend passed Tansy’s question to Juniper",
          "Tansy가 물어본 것을 Backend가 Juniper에게 전했어요",
        ),
        lines: [
          {
            id: "line-1",
            from: tansy,
            to: backend,
            issue: reconnect,
            body: [
              { mention: backend },
              t(
                " After a reconnect the same request may be sent again. Can #15 filter it?",
                " 다시 연결되면 같은 요청을 또 보낼 수 있어요. #15에서 걸러 줄 수 있을까요?",
              ),
            ],
          },
          {
            id: "line-2",
            from: backend,
            to: juniper,
            issue: duplicate,
            body: [
              { mention: juniper },
              t(
                " If the request number is the same, return the first result.",
                " 요청 번호가 같으면 처음 결과를 그대로 돌려주세요.",
              ),
            ],
          },
          {
            id: "line-3",
            from: backend,
            to: tansy,
            issue: reconnect,
            body: [
              { mention: tansy },
              t(
                " #15 will filter it. Save the number and send it again unchanged.",
                " #15에서 걸러요. 번호를 저장해 뒀다가 그대로 다시 보내 주세요.",
              ),
            ],
          },
        ],
      },
      say(sorrel, 4, [reviewText], {
        to: mina,
        source: pairing,
        replies: review,
      }),
      say(juniper, 2, [permissionText], {
        to: mina,
        source: duplicate,
        code: command,
        feedback: timeLeft,
        replies: approval,
      }),
    ],
    live: t("Tansy is working", "Tansy가 일하는 중"),
    issues: issues.filter((item) => item.departmentId === backend.id),
    panelOpen: true,
    onPanel: nothing,
    onReply: nothing,
    composer: composer(
      backend,
      [backend, tansy, juniper, sorrel, alder],
      t("Backend will get this", "Backend에게 보내요"),
    ),
  };

  const firstRoom: RoomProps = {
    ...room,
    members: [backend],
    items: [
      say(mina, 1, [t("Hi.", "안녕.")], { to: backend }),
      say(
        backend,
        0,
        [
          t(
            "Hello! What should we look at first today?",
            "안녕하세요! 오늘은 무엇부터 같이 볼까요?",
          ),
        ],
        { to: mina },
      ),
    ],
    live: null,
    issues: [],
    panelOpen: false,
    composer: composer(
      backend,
      [backend],
      t("Backend will get this", "Backend에게 보내요"),
    ),
  };

  const offlineRoom: RoomProps = {
    ...room,
    name: infrastructure.name,
    coordinator: infrastructure,
    members: [infrastructure, linden],
    place: t("Works on home-server · off", "home-server에서 일해요 · 꺼짐"),
    items: [
      say(
        mina,
        52,
        [
          t(
            "Please deploy staging automatically.",
            "스테이징 배포를 자동으로 돌려 주세요.",
          ),
        ],
        { to: infrastructure },
      ),
      say(
        infrastructure,
        50,
        [
          t(
            "I gave this to Linden. Work starts when home-server is on.",
            "Linden에게 맡겼어요. home-server가 켜지면 바로 시작할게요.",
          ),
        ],
        { to: mina, issues: [deploy] },
      ),
      say(mina, 1, [t("Any news?", "어떻게 됐어요?")], {
        to: infrastructure,
        delivery: t("Waiting for the machine", "머신을 기다리는 중"),
      }),
    ],
    live: null,
    issues: [deploy],
    notices: [
      {
        id: "offline",
        text: t("home-server is off.", "home-server가 꺼져 있어요."),
        link: { label: t("Machines", "머신"), href: "#machines" },
      },
      {
        id: "wakeup",
        text: t(
          "Infrastructure continues when it is back on.",
          "다시 켜지면 Infrastructure가 이어서 해요.",
        ),
        action: { id: "cancel_wakeup", label: t("Cancel", "취소") },
      },
    ],
    onNotice: nothing,
    composer: composer(infrastructure, [infrastructure, linden]),
  };

  const log = [
    event(
      "started",
      backend,
      28,
      t(
        "Backend started this with Sorrel",
        "Backend가 Sorrel에게 맡기고 시작했어요",
      ),
    ),
    say(
      backend,
      28,
      [
        { mention: sorrel },
        t(
          " Please make pairing codes expire after 10 minutes.",
          " 페어링 코드가 10분 뒤에 만료되게 해 주세요.",
        ),
      ],
      { to: sorrel },
    ),
    say(
      sorrel,
      20,
      [
        { mention: backend },
        t(" Can I store the code as it is?", " 코드를 그대로 저장해도 될까요?"),
      ],
      { to: backend },
    ),
    say(
      backend,
      19,
      [
        { mention: sorrel },
        t(
          " No. Do it the way #9 stores credentials.",
          " 아니요. #9에서 자격 증명을 저장한 방식과 똑같이 해 주세요.",
        ),
      ],
      { to: sorrel },
    ),
    say(sorrel, 4, [reviewText], { to: mina }),
  ];

  const quickIssue: LoadedQuickIssueProps = {
    issue: pairing,
    people: [sorrel, backend],
    items: log,
    live: null,
    actions: [
      { id: "mark_done", label: t("Mark done", "마무리하기"), primary: true },
      { id: "start", label: t("Continue", "이어서 하기") },
      {
        id: "start_fresh",
        label: t("Start fresh", "새로 시작"),
        confirm: {
          title: t("Start fresh?", "새로 시작할까요?"),
          body: t(
            "This retires Sorrel and assigns a new worker. The existing worktree stays in place.",
            "Sorrel의 배정을 종료하고 새 작업자를 배정합니다. 기존 작업 트리는 유지합니다.",
          ),
        },
      },
    ],
    onAction: async () => true,
    onReply: nothing,
    detailHref: "#issue",
    closeHref: "#room",
    composer: composer(
      sorrel,
      [sorrel],
      t("Sorrel will get this", "Sorrel에게 보내요"),
    ),
  };

  const issuePage: LoadedIssuePageProps = {
    issue: pairing,
    title: { value: pairing.title, onChange: async () => true },
    description: {
      value: t(
        "A pairing code keeps working once it is made.\nMake it stop after 10 minutes, and never accept a used code again.",
        "페어링 코드가 한 번 만들면 계속 살아 있어요.\n10분이 지나면 못 쓰게 하고, 이미 쓴 코드도 다시 못 쓰게 해 주세요.",
      ),
      onChange: async () => true,
    },
    properties: {
      status: { value: "in_review", onChange: async () => true },
      priority: { value: "medium", onChange: async () => true },
      worker: sorrel,
      labels: {
        value: [t("Security", "보안")],
        known: [
          t("Security", "보안"),
          t("Bug", "버그"),
          t("Performance", "성능"),
        ],
        onChange: async () => true,
      },
      room: { name: backend.name, href: "#room" },
      related: {
        items: [credentials],
        onRemove: nothing,
        add: {
          query: "",
          onQuery: nothing,
          found: [duplicate, reconnect, history, reading, scrolling, deploy],
          onAdd: async () => true,
        },
      },
      facts: [
        { label: t("Repository", "저장소"), value: "orders-api" },
        { label: t("Branch", "브랜치"), value: "akaito/issue-12" },
        { label: t("Machine", "머신"), value: "desktop" },
      ],
    },
    tab: "activity",
    activityHref: "#issue",
    logHref: "#issue-log",
    comments: 3,
    activity: {
      items: [
        event(
          "created",
          backend,
          29,
          t("Backend created this issue", "Backend가 이슈를 만들었어요"),
        ),
        event(
          "started",
          backend,
          28,
          t(
            "Backend started this with Sorrel",
            "Backend가 Sorrel에게 맡기고 시작했어요",
          ),
        ),
        say(mina, 23, [
          t(
            "Machines that are already paired must not be affected.",
            "이미 연결된 컴퓨터는 영향이 없어야 해요.",
          ),
        ]),
        say(
          backend,
          22,
          [
            t(
              "Right, they stay connected. ",
              "네, 코드가 만료돼도 연결은 그대로 둘게요. ",
            ),
            { mention: sorrel },
            t(" Please check that too.", " 이 조건도 확인해 주세요."),
          ],
          { to: sorrel },
        ),
        event(
          "relation",
          backend,
          19,
          t(
            "Backend added #9 as a related issue",
            "Backend가 관련 이슈로 #9를 더했어요",
          ),
          { issue: credentials },
        ),
        event(
          "status",
          sorrel,
          4,
          t(
            "Sorrel moved this to In review",
            "Sorrel이 상태를 검토 중으로 바꿨어요",
          ),
          { status: "in_review" },
        ),
        say(sorrel, 4, [
          t(
            "Codes expire after 10 minutes and work once. Paired machines stay connected.",
            "코드는 10분 뒤 만료되고 한 번만 쓸 수 있어요. 연결된 컴퓨터는 그대로예요.",
          ),
        ]),
      ],
      onReply: nothing,
      composer: composer(
        null,
        [],
        t(
          "Without a mention, Backend gets this",
          "멘션이 없으면 Backend가 받아요",
        ),
        [backend, sorrel],
      ),
    },
    log: {
      items: log,
      onReply: nothing,
      composer: quickIssue.composer,
      live: null,
      onRunDetails: nothing,
    },
    actions: quickIssue.actions,
    onAction: async () => true,
    closeHref: "#room",
  };

  const labels: Record<Group, string> = {
    needs_you: t("Needs you", "확인 필요"),
    working: t("Working", "작업 중"),
    next: t("Next", "다음"),
    done: t("Done", "완료"),
  };
  const ask = (item: IssueItem, minutes: number) => ({
    id: item.id,
    issue: item,
    from: item.worker ?? undefined,
    href: item.href,
    at: ago(minutes),
  });
  const issuesPage: IssuesPageProps = {
    waiting: [
      {
        ...ask(duplicate, 2),
        says: [permissionText],
        code: command,
        feedback: timeLeft,
        replies: approval,
      },
      { ...ask(pairing, 4), says: [reviewText], replies: review },
      {
        ...ask(scrolling, 10),
        says: [
          t(
            "The tests took over 10 minutes, so I stopped.",
            "테스트가 10분을 넘겨서 멈췄어요.",
          ),
        ],
        replies: resume,
      },
    ],
    groupBy: "state",
    onGroupBy: nothing,
    groups: (Object.keys(labels) as Group[]).map((id) => ({
      id,
      label: labels[id],
      items: issues.filter((item) => item.group === id),
    })),
    onReply: nothing,
    onNew: nothing,
  };

  const frame: Omit<FrameProps, "children"> = {
    tab: "rooms",
    roomsHref: "#rooms",
    issuesHref: "#issues",
    needsYou: issues.filter((item) => item.group === "needs_you").length,
    rooms: [backend, web, infrastructure].map((lead) => {
      const own = issues.filter((item) => item.departmentId === lead.id);
      const latest = own.reduce((a, b) => (b.updatedAt > a.updatedAt ? b : a));
      return {
        id: lead.id,
        name: lead.name,
        person: lead,
        href: lead === infrastructure ? "#room-offline" : "#room",
        current: lead === backend,
        preview: latest.state,
        at: latest.updatedAt,
        needsYou: own.filter((item) => item.group === "needs_you").length,
        issues: own.filter(
          (item) => item.group === "needs_you" || item.group === "working",
        ),
      };
    }),
    newRoomHref: "#new",
    account: {
      name: mina.name,
      workspaceName: "Studio",
      links: [
        { label: t("Machines", "머신"), href: "#machines" },
        { label: t("API keys", "API 키"), href: "#keys" },
      ],
      onSignOut: nothing,
    },
  };

  const loadingIssue: UnloadedIssueProps = {
    issue: null,
    loading: true,
    closeHref: "#room",
  };

  return {
    frame,
    loadingIssue,
    room,
    firstRoom,
    offlineRoom,
    quickIssue,
    issuePage,
    issuesPage,
  };
}
