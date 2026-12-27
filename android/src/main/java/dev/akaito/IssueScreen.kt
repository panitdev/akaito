package dev.akaito

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import dev.akaito.ui.*
import kotlinx.serialization.json.*

@Composable
internal fun IssueScreen(room: Room, target: Route, dept: Department?, detail: Detail?) {
    val index = room.index ?: return
    val issue = detail?.issue ?: index.issues.find { it.id == target.issue }
    val latest = detail?.thread?.attempts?.items?.lastOrNull() ?: issue?.latest_run
    val repo = detail?.repository ?: dept?.repository
    val machine = index.machines.find { it.id == repo?.daemon_id }
    Column(Modifier.fillMaxSize()) {
        TopBar(
            issue?.let { "#${it.number} · ${it.department_name}" } ?: t("Issue", "이슈"),
            room::back,
        ) {
            if (latest?.active == true) Stop(room, latest)
            else if (issue != null && detail != null && machine?.status != "revoked")
                Start(room, issue)
        }
        if (issue == null) {
            if (room.error == null) Loading()
            return@Column
        }
        val thread = detail?.thread
        val data = if (thread != null) history(thread) else emptyList()
        val position =
            threadPosition(room, target, latest, data.lastOrNull()?.first, thread != null)
        LazyColumn(
            Modifier.fillMaxWidth().weight(1f),
            state = position,
            contentPadding = PaddingValues(horizontal = Gap.l, vertical = Gap.s),
        ) {
            item("facts") {
                Column(verticalArrangement = Arrangement.spacedBy(Gap.m)) {
                    Ink(issue.title, style = Type.title)
                    Properties(room, issue, repo, detail?.branch)
                    MachineNotice(machine)
                    if (detail != null && detail.body.isNotBlank())
                        SelectionContainer { Ink(detail.body) }
                    if (detail != null)
                        Ink(
                            t("Activity", "활동"),
                            Modifier.padding(top = Gap.s, bottom = Gap.xs),
                            style = Type.label,
                        )
                }
            }
            if (thread == null) {
                if (room.error == null) item { Loading() }
            } else {
                item("opened") {
                    TimelineItem(data.isEmpty()) {
                        By(issue.opened_by, issue.initiated_by, t("Opened by ", "등록자 "))
                    }
                }
                older(room, thread)
                itemsIndexed(data, key = { _, entry -> entry.first }) { i, entry ->
                    TimelineItem(i == data.lastIndex) {
                        Arrival(room, entry.first) {
                            when (val item = entry.third) {
                                is Message -> Comment(item)
                                is Run -> RunCard(room, item, target, issue.department_name)
                                is Change -> ActivityLine(item, thread.attempts.items)
                            }
                        }
                    }
                }
            }
        }
        CommentComposer(room, issue, dept, latest, detail != null)
    }
}

@Composable
private fun Properties(room: Room, issue: Issue, repo: Repository?, branch: String?) {
    var status by remember { mutableStateOf(false) }
    var repository by remember { mutableStateOf(false) }
    var worker by remember { mutableStateOf(false) }
    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(Gap.s),
        verticalArrangement = Arrangement.spacedBy(Gap.xs),
    ) {
        Chip(
            label(issue.status),
            status = issue.status,
            onClick = if (room.busy) null else ({ status = true }),
        )
        Chip(issue.worker?.name ?: t("No worker", "작업자 없음"), Glyph.Worker) { worker = true }
        if (repo != null) Chip(repo.name, Glyph.Repo) { repository = true }
    }
    if (status)
        Sheet(t("Status", "상태"), { status = false }) {
            for (choice in listOf("open", "in_progress", "in_review", "done", "canceled")) {
                Choice(label(choice), choice == issue.status, choice) {
                    if (choice != issue.status && !room.busy) room.status(issue, choice)
                    status = false
                }
            }
        }
    if (worker)
        Sheet(label("worker"), { worker = false }) {
            if (issue.worker == null)
                Ink(t("No worker yet. Start to assign one.", "아직 작업자가 없습니다. 시작하면 배정됩니다."))
            else By(issue.worker, department = issue.department_name)
        }
    if (repository && repo != null)
        Sheet(t("Repository", "저장소"), { repository = false }) {
            SelectionContainer {
                Column(verticalArrangement = Arrangement.spacedBy(Gap.s)) {
                    Ink(repo.name, style = Type.heading)
                    Ink(listOfNotNull(repo.daemon_name, branch).joinToString(" · "), color = muted)
                }
            }
        }
}

@Composable
internal fun MachineNotice(machine: Machine?) {
    when (machine?.status) {
        "offline" ->
            Notice(
                t(
                    "Machine offline. Work will queue until it reconnects.",
                    "머신 오프라인. 다시 연결될 때까지 작업이 대기합니다.",
                )
            )
        "revoked" ->
            Notice(
                t(
                    "Machine revoked. Select another repository on the web.",
                    "머신 연결이 해제되었습니다. 웹에서 다른 저장소를 선택하세요.",
                ),
                error = true,
            )
    }
}

internal fun LazyListScope.older(room: Room, thread: Timeline) {
    if (thread.more)
        item("older") {
            if (room.depth < 6)
                Action(t("Load earlier activity", "이전 활동 불러오기")) {
                    room.depth++
                    room.refresh()
                }
            else Ink(t("Showing the latest 300 items.", "최근 300개 항목을 표시합니다."), style = Type.meta)
        }
}

@Composable
internal fun Stop(room: Room, run: Run) {
    when (run.status) {
        "unknown",
        "canceling" -> Status(run.status)
        else ->
            Action(t("Stop", "중지"), enabled = !room.busy, icon = Glyph.Stop) {
                room.act(payload("action" to "stop_run", "target_run_id" to run.id))
            }
    }
}

@Composable
private fun Start(room: Room, issue: Issue) {
    var fresh by remember { mutableStateOf(false) }
    fun launch(reset: Boolean) {
        room.act(
            buildJsonObject {
                put("action", "start_issue")
                put("issue_id", issue.id)
                put("fresh", reset)
            }
        )
    }

    Action(
        if (issue.worker == null) t("Start", "시작") else t("Continue", "계속"),
        enabled = !room.busy,
        icon = Glyph.Play,
    ) {
        launch(false)
    }
    if (issue.worker != null) {
        val text = t("Start fresh", "새로 시작")
        Tool(Glyph.Refresh, text, enabled = !room.busy) { fresh = true }
        if (fresh)
            Sheet(text, { fresh = false }) {
                Ink(
                    t(
                        "Retire the current worker and keep this checkout?",
                        "현재 작업자의 배정을 종료하고 체크아웃을 유지할까요?",
                    )
                )
                FlowRow(horizontalArrangement = Arrangement.spacedBy(Gap.s)) {
                    Action(t("Cancel", "취소")) { fresh = false }
                    Action(text, enabled = !room.busy, solid = true) {
                        launch(true)
                        fresh = false
                    }
                }
            }
    }
}

@Composable
internal fun ActivityLine(change: Change, runs: List<Run>) {
    val who = change.actor.name
    val worker =
        runs.find { it.actor.id == (change.after ?: change.before) }?.actor?.name
            ?: t("worker", "작업자")
    val start = runs.find { it.id == change.after }?.actor?.name ?: t("worker", "작업자")
    val text =
        when (change.action) {
            "worker_assigned" -> t("$who assigned $worker", "$who 님이 $worker 님을 배정했습니다")
            "worker_retired" -> t("$who retired $worker", "$who 님이 $worker 님의 배정을 종료했습니다")
            "run_queued" -> t("$who requested work from $start", "$who 님이 $start 님에게 작업을 요청했습니다")
            "run_stopping" -> t("$who requested a stop", "$who 님이 중지를 요청했습니다")
            "status_changed" -> {
                val status = label(change.after.orEmpty())
                t("$who changed status to $status", "$who 님이 상태를 ‘$status’(으)로 변경했습니다")
            }
            else -> t("$who revoked machine access", "$who 님이 머신 연결을 해제했습니다")
        }
    val origin =
        if (change.actor.id != change.initiated_by.id)
            t(" · for ", " · 요청자 ") + change.initiated_by.name
        else ""
    Ink(
        label(change.actor.kind) + " · " + text + origin + " · " + localTime(change.created_at),
        style = Type.meta,
        color = muted,
    )
}

@Composable
private fun Comment(message: Message) {
    Column(verticalArrangement = Arrangement.spacedBy(Gap.s)) {
        By(message.actor, message.initiated_by, time = message.created_at)
        SelectionContainer { Ink(message.text()) }
        if (message.delivery != "none")
            Ink(
                label(if (message.delivery == "queued") "queued_message" else message.delivery),
                style = Type.meta,
                color = muted,
            )
    }
}

@Composable
private fun CommentComposer(
    room: Room,
    issue: Issue,
    dept: Department?,
    latest: Run?,
    loaded: Boolean,
) {
    val key = issue.id
    val value = room.drafts[key].orEmpty()
    var mentions by remember { mutableStateOf(false) }
    Column(Modifier.fillMaxWidth().padding(horizontal = Gap.m, vertical = Gap.s)) {
        if (latest?.active == true) {
            val availability =
                when {
                    latest.status == "unknown" ->
                        t(
                            "Ownership unknown. Check the machine before continuing.",
                            "실행 상태가 불명확합니다. 머신을 확인하세요.",
                        )
                    latest.status == "canceling" ->
                        t("Waiting for the machine to stop.", "머신이 중지할 때까지 기다리는 중입니다.")
                    room.progress[latest.id]?.canSteer == true ->
                        t("The worker can receive this right away.", "작업자에게 바로 보낼 수 있습니다.")
                    else -> t("Queued for the worker’s next turn.", "다음 차례에 작업자에게 전달됩니다.")
                }
            Ink(
                availability,
                style = Type.meta,
                color = muted,
                modifier = Modifier.padding(bottom = Gap.xs),
            )
        }

        val description = t("Mention someone", "멘션 추가")
        val people = listOfNotNull(dept?.coordinator, issue.worker)
        Entry {
            Tool(Glyph.Mention, description, enabled = people.isNotEmpty()) { mentions = true }
            Field(value, t("Comment, or @ someone", "댓글 또는 @멘션"), Modifier.weight(1f)) {
                room.drafts[key] = it
            }
            Tool(
                Glyph.Send,
                t("Send", "보내기"),
                enabled = loaded && value.isNotBlank() && !room.busy,
                solid = true,
            ) {
                room.send(key, value, true)
            }
        }
        if (mentions)
            Sheet(description, { mentions = false }) {
                people.forEach { actor ->
                    Choice(actor.name + " · " + label(actor.kind), false) {
                        val quoted = actor.name.replace("\\", "\\\\").replace("\"", "\\\"")
                        room.drafts[key] =
                            value +
                                (if (value.isEmpty() || value.last().isWhitespace()) "" else " ") +
                                "@\"" +
                                quoted +
                                "\" "
                        mentions = false
                    }
                }
            }
    }
}
