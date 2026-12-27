package dev.akaito

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import dev.akaito.ui.*

// Local preview only. The synthetic room is closed before composition so
// even confirmation controls cannot send an action.
@Composable
internal fun Review(screen: String) {
    val scope = rememberCoroutineScope()
    val owner = Actor("me", "human", t("Mina", "민아"))
    val lead = Actor("lead", "coordinator", t("Backend", "백엔드"), "d")
    val worker = Actor("worker", "worker", t("Juniper", "주니퍼"), "d")
    val dept =
        Department("d", lead.name, lead, Repository("orders-api", "machine", "desktop"), "fake", 1)
    val mobile =
        dept.copy(
            id = "mobile",
            name = t("Mobile", "모바일"),
            coordinator =
                lead.copy(id = "mobile-lead", name = t("Mobile", "모바일"), department_id = "mobile"),
        )
    val workspace = Workspace("w", t("Design studio", "디자인 스튜디오"), owner.id)
    val session = remember { Session() }
    val now = remember { System.currentTimeMillis() }
    val run = Run("r", worker, owner, "waiting_approval", now)
    val command =
        "orders-api $ ./gradlew testDebugUnitTest --tests dev.akaito.ReconnectTest.retryAfterDisconnect"
    val request =
        Approval(
            "approval",
            "r",
            "i",
            "d",
            "worker",
            "command",
            command,
            now + 120000,
            null,
            null,
            null,
            null,
        )
    val issue =
        Issue(
            "i",
            "d",
            dept.name,
            14,
            t("Resume work after reconnecting", "다시 연결하면 작업 재개"),
            "in_progress",
            lead,
            owner,
            "request",
            worker,
            run,
        )
    val other =
        issue.copy(
            id = "j",
            number = 12,
            title = t("Index run events by issue", "이슈별 실행 이벤트 색인 만들기"),
            status = "in_review",
            latest_run = null,
            origin_message_id = null,
        )
    val issueRoute = Route(Screen.Issue, "d", "i")
    val chat = Route(department = "d")
    val question = t("Can you check the reconnect flow?", "다시 연결할 때 어떤 일이 생기는지 확인해 줄래요?")
    val answer =
        t(
            "I opened an issue. Juniper is checking the event journal.",
            "이슈를 열었습니다. 주니퍼 님이 이벤트 기록을 확인하고 있습니다.",
        )
    val note = t("Ready for review", "검토할 준비가 되었습니다")
    val first = Message("request", owner, owner, question, null, "none", emptyList(), now - 10000)
    val message =
        first.copy(
            id = "log",
            body = "\u0060client.reconnect(lastEventId)\u0060",
            created_at = now - 9000,
        )
    val reply = first.copy(id = "reply", actor = lead, body = answer, created_at = now - 8000)
    val notice =
        first.copy(
            id = "notice",
            actor = Actor("s", "system", "Akaito"),
            body = note,
            linked_issue_id = other.id,
            created_at = now - 5000,
        )
    val steps =
        listOf(
            Record(1, Event("tool_started", summary = t("Read the event journal", "이벤트 기록 읽기"))),
            Record(
                2,
                Event("text", text = t("Checking for duplicate events.", "중복 이벤트를 확인하고 있습니다.")),
            ),
        )
    val transcript = listOf(first, message, reply, notice)
    val messages =
        when (screen) {
            "empty",
            "offline",
            "revoked" -> emptyList()
            "history" ->
                List(30) {
                    first.copy(
                        id = "m$it",
                        actor = if (it % 2 == 0) owner else lead,
                        body = if (it % 2 == 0) question else answer,
                        created_at = now + it,
                    )
                }
            else -> transcript
        }
    val retry = t("Retry offline requests", "오프라인 요청 다시 시도")
    val body = t("Replay only the unacknowledged events.", "확인되지 않은 이벤트만 재생합니다.")
    val room =
        remember(screen) {
            val room = Room(Api("http://127.0.0.1"), workspace, owner.name, scope) {}
            room.close()
            room.route =
                when (screen) {
                    "board",
                    "new",
                    "menu" -> Route(Screen.Board, "d")
                    "inbox" -> Route(Screen.Inbox)
                    "all" -> Route(Screen.All)
                    "issue",
                    "status" -> issueRoute
                    else -> chat
                }
            room.index =
                Index(
                    listOf(dept, mobile),
                    listOf(
                        issue,
                        other,
                        other.copy(
                            id = "k",
                            number = 9,
                            title = retry,
                            status = "open",
                            worker = null,
                        ),
                    ),
                    listOf(request),
                    listOf(Machine("machine", "desktop", screen)),
                )
            room.detail =
                if (room.route.screen == Screen.Issue)
                    Detail(
                        Timeline(Page(), Page(listOf(run)), Page()),
                        issue = issue,
                        body = body,
                        repository = dept.repository,
                    )
                else Detail(Timeline(Page(messages), Page(), Page()), department = dept)
            room.progress =
                mapOf(
                    "r" to Progress(steps, listOf(request)),
                    "resumed" to Progress(steps, lost = true),
                    "queued" to Progress(),
                    "canceling" to Progress(),
                    "unknown" to Progress(),
                )
            room
        }
    when (screen) {
        "signin" -> SignIn(session)
        "picker" ->
            Picker(
                session,
                Account(
                    "account",
                    owner.name,
                    listOf(workspace, workspace.copy(id = "two", name = t("Engineering", "개발팀"))),
                ),
            ) {}
        "new" -> CreateIssue(room, dept, true, {})
        "run",
        "approval",
        "states",
        "recovery",
        "expired" ->
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(Gap.l),
                verticalArrangement = Arrangement.spacedBy(Gap.l),
            ) {
                if (screen == "recovery") {
                    RunCard(
                        room,
                        run.copy(id = "resumed", status = "running"),
                        issueRoute,
                        dept.name,
                    )
                    for (status in listOf("unknown", "interrupted")) RunCard(
                        room,
                        run.copy(id = status, status = status),
                        issueRoute,
                        dept.name,
                    )
                } else if (screen == "states")
                    for (status in listOf("queued", "canceling", "canceled", "failed")) {
                        RunCard(room, run.copy(id = status, status = status), issueRoute, dept.name)
                    }
                else if (screen == "expired")
                    ApprovalCard(room, request.copy(expires_at = 1), false, worker)
                else RunCard(room, run, issueRoute, dept.name)
            }
        else -> WorkspaceScreen(room, {}, {})
    }
}
