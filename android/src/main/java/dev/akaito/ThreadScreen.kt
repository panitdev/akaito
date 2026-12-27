package dev.akaito

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.*
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.serialization.json.*

@Composable
fun ThreadScreen(room: Room, target: Route, dept: Department?, detail: Detail?, open: () -> Unit) {
    val index = room.index ?: return
    val issue = detail?.issue ?: index.issues.find { it.id == target.issue }
    val isIssue = target.screen == Screen.Issue
    val latest = detail?.thread?.attempts?.items?.lastOrNull() ?: issue?.latest_run
    val repo = detail?.repository ?: dept?.repository
    val machine = index.machines.find { it.id == repo?.daemon_id }
    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(end = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            if (!isIssue && dept != null) {
                Menu(open)
                Mark(dept.coordinator)
                Column(Modifier.weight(1f)) {
                    Text(
                        dept.name,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        dept.coordinator.name +
                            " · " +
                            label("coordinator") +
                            " · " +
                            dept.runtime +
                            " · " +
                            dept.repository.daemon_name,
                        style = small,
                        color = muted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (latest?.active == true) Stop(room, latest)
                OutlinedButton(
                    { room.navigate(Route(Screen.Board, dept.id)) },
                    contentPadding = PaddingValues(horizontal = 12.dp),
                ) {
                    Text(t("Issues", "이슈"))
                }
            } else {
                Back(room)
                if (issue != null) {
                    Text(
                        "#" + issue.number,
                        style = small,
                        fontFamily = FontFamily.Monospace,
                        color = muted,
                    )
                    Box(Modifier.weight(1f)) {
                        var status by remember { mutableStateOf(false) }
                        TextButton({ status = true }, enabled = !room.busy) {
                            Text(label(issue.status) + " ▾")
                        }
                        DropdownMenu(status, { status = false }) {
                            for (choice in
                                listOf("open", "in_progress", "in_review", "done", "canceled")) {
                                DropdownMenuItem(
                                    { Status(choice) },
                                    {
                                        room.status(issue, choice)
                                        status = false
                                    },
                                    enabled = choice != issue.status,
                                )
                            }
                        }
                    }
                    if (latest?.active == true) Stop(room, latest)
                    else if (detail != null && machine?.status != "revoked") Start(room, issue)
                }
            }
        }
        HorizontalDivider()
        if (issue != null)
            Box(
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp)
                    .heightIn(max = 110.dp)
                    .verticalScroll(rememberScrollState())
            ) {
                IssueTitle(issue, true)
            }
        if (machine?.status == "offline")
            Text(
                t(
                    "○ Machine offline. Work will queue until it reconnects.",
                    "○ 머신 오프라인. 다시 연결될 때까지 작업이 대기합니다.",
                ),
                Modifier.padding(12.dp),
                style = small,
            )
        if (machine?.status == "revoked")
            Text(
                t(
                    "× Machine revoked. Select another repository on the web.",
                    "× 머신 연결이 해제되었습니다. 웹에서 다른 저장소를 선택하세요.",
                ),
                Modifier.padding(12.dp),
                style = small,
            )
        if (detail == null) {
            if (room.error == null) Loading()
            return@Column
        }
        val thread = detail.thread
        val data =
            remember(thread) {
                (thread.messages.items.map { Triple(it.id, it.created_at, it) } +
                        thread.attempts.items.map { Triple(it.id, it.created_at, it) } +
                        thread.activity.items
                            .filter {
                                it.action in
                                    setOf(
                                        "worker_assigned",
                                        "worker_retired",
                                        "run_queued",
                                        "run_stopping",
                                        "status_changed",
                                        "machine_revoked",
                                    )
                            }
                            .map { Triple(it.id, it.created_at, it) })
                    .sortedBy { it.second }
            }
        val position = room.positions.getOrPut(target) { LazyListState() }
        val reversed = !isIssue
        // Sample the edge after initial layout and while the person scrolls. Content
        // growth alone must not disable following or move someone reading history.
        var follow by remember(position) { mutableStateOf(false) }
        val tail = data.lastOrNull()?.first
        val event = room.progress[latest?.id]?.events?.lastOrNull()?.seq
        LaunchedEffect(position) {
            var measured = false
            snapshotFlow {
                    Triple(
                        position.layoutInfo.totalItemsCount,
                        position.isScrollInProgress,
                        if (reversed) !position.canScrollBackward else !position.canScrollForward,
                    )
                }
                .collect { (count, scrolling, atEdge) ->
                    if (count > 0 && (!measured || scrolling)) {
                        measured = true
                        follow = atEdge
                    }
                }
        }
        var observed by remember(position) { mutableStateOf(tail to event) }
        LaunchedEffect(tail, event) {
            val changed = observed != (tail to event)
            observed = tail to event
            if (changed && follow && !position.isScrollInProgress) {
                if (reversed) position.scrollToItem(0)
                else {
                    position.scrollToItem(
                        (position.layoutInfo.totalItemsCount - 1).coerceAtLeast(0)
                    )
                    val height = position.layoutInfo.visibleItemsInfo.lastOrNull()?.size ?: 0
                    position.scrollBy(height.toFloat())
                }
            }
        }
        val alpha = remember { Animatable(0f) }
        LaunchedEffect(Unit) { alpha.animateTo(1f, change()) }
        LazyColumn(
            modifier =
                Modifier.weight(1f).fillMaxWidth().graphicsLayer { this.alpha = alpha.value },
            state = position,
            reverseLayout = reversed,
            contentPadding = PaddingValues(15.dp),
            verticalArrangement =
                Arrangement.spacedBy(14.dp, if (reversed) Alignment.Bottom else Alignment.Top),
        ) {
            if (issue != null)
                item("facts") {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        By(issue.opened_by, issue.initiated_by, t("Opened by ", "등록자 "))
                        if (issue.worker == null)
                            Text(
                                t(
                                    "No worker yet. Start to assign one.",
                                    "아직 작업자가 없습니다. 시작하면 배정됩니다.",
                                ),
                                color = muted,
                                style = small,
                            )
                        else By(issue.worker, department = issue.department_name)
                        repo?.let {
                            Text(
                                listOfNotNull(it.name, it.daemon_name, detail.branch)
                                    .joinToString(" · "),
                                color = muted,
                                style = small,
                            )
                        }
                        if (detail.body.isNotEmpty()) SelectionContainer { Text(detail.body) }
                    }
                }
            fun LazyListScope.older() {
                if (thread.more)
                    item("older") {
                        if (room.depth < 6)
                            TextButton({
                                room.depth++
                                room.refresh()
                            }) {
                                Text(t("Load earlier activity", "이전 활동 불러오기"))
                            }
                        else
                            Text(
                                t("Showing the latest 300 items.", "최근 300개 항목을 표시합니다."),
                                style = small,
                            )
                    }
            }
            if (!reversed) older()
            if (data.isEmpty() && !isIssue)
                item {
                    Text(
                        t("Send a message to start the conversation.", "메시지를 보내 대화를 시작하세요."),
                        color = muted,
                    )
                }
            items(if (reversed) data.asReversed() else data, key = { it.first }) { entry ->
                Arrival(room, entry.first) {
                    when (val item = entry.third) {
                        is Message -> Bubble(room, item, index.issues, isIssue)
                        is Run -> RunCard(room, item, target, dept?.name ?: issue?.department_name)
                        is Change -> ActivityLine(item, thread.attempts.items)
                    }
                }
            }
            if (reversed) older()
        }
        Composer(
            room,
            checkNotNull(target.issue ?: target.department),
            isIssue,
            dept,
            issue?.worker,
            latest,
        )
    }
}

@Composable
private fun Stop(room: Room, run: Run) {
    when (run.status) {
        "unknown",
        "canceling" -> Status(run.status)
        else ->
            OutlinedButton(
                { room.act(payload("action" to "stop_run", "target_run_id" to run.id)) },
                enabled = !room.busy,
                contentPadding = PaddingValues(horizontal = 12.dp),
            ) {
                Text(t("Stop", "중지"))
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
    OutlinedButton(
        { launch(false) },
        enabled = !room.busy,
        contentPadding = PaddingValues(horizontal = 10.dp),
    ) {
        Text(if (issue.worker == null) t("Start", "시작") else t("Continue", "계속"))
    }
    if (issue.worker != null) {
        val text = t("Start fresh", "새로 시작")
        IconButton(
            { fresh = true },
            modifier = Modifier.semantics { contentDescription = text },
            enabled = !room.busy,
        ) {
            Text("↻", fontSize = 20.sp)
        }
        if (fresh)
            AlertDialog(
                onDismissRequest = { fresh = false },
                title = { Text(text) },
                text = {
                    Text(
                        t(
                            "Retire the current worker and keep this checkout?",
                            "현재 작업자의 배정을 종료하고 체크아웃을 유지할까요?",
                        )
                    )
                },
                confirmButton = {
                    TextButton({
                        launch(true)
                        fresh = false
                    }) {
                        Text(text)
                    }
                },
                dismissButton = { TextButton({ fresh = false }) { Text(t("Cancel", "취소")) } },
            )
    }
}

@Composable
private fun ActivityLine(change: Change, runs: List<Run>) {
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
    Text(
        label(change.actor.kind) + " · " + text + origin + " · " + localTime(change.created_at),
        style = small,
        color = muted,
    )
}

@Composable
private fun Bubble(room: Room, message: Message, issues: List<Issue>, issue: Boolean) {
    val mine = message.actor.id == room.workspace.actor_id
    Column(
        Modifier.fillMaxWidth(),
        horizontalAlignment = if (mine) Alignment.End else Alignment.Start,
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        By(message.actor, message.initiated_by, time = message.created_at)
        val background = if (mine) colors.secondaryContainer else colors.surfaceVariant
        val modifier =
            if (issue) Modifier
            else
                Modifier.widthIn(max = 460.dp)
                    .padding(start = if (mine) 28.dp else 0.dp, end = if (mine) 0.dp else 28.dp)
                    .background(background, RoundedCornerShape(20.dp))
                    .padding(horizontal = 15.dp, vertical = 11.dp)
        SelectionContainer { Text(message.text(), modifier) }
        if (message.delivery != "none")
            Text(
                label(if (message.delivery == "queued") "queued_message" else message.delivery),
                style = small,
                color = muted,
            )
        if (!issue) {
            val linked = issues.filter { it.origin_message_id == message.id }
            for (card in linked) IssueCard(room, card)
            val notice = message.linked_issue_id
            if (notice != null)
                TextButton({ room.navigate(Route(Screen.Issue, room.route.department, notice)) }) {
                    Text(issues.find { it.id == notice }?.title ?: t("Open issue", "이슈 열기"))
                }
        }
    }
}

@Composable
private fun Composer(
    room: Room,
    key: String,
    issue: Boolean,
    dept: Department?,
    worker: Actor?,
    latest: Run?,
) {
    val value = room.drafts[key].orEmpty()
    val hint =
        if (issue) t("Comment, or @ someone", "댓글 또는 @멘션")
        else t("Message ", "메시지 보내기 · ") + dept?.name.orEmpty()
    var mentions by remember { mutableStateOf(false) }
    val send = t("Send", "보내기")
    Column(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp)) {
        if (issue && latest?.active == true) {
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
            Text(
                availability,
                style = small,
                color = muted,
                modifier = Modifier.padding(bottom = 4.dp),
            )
        }
        Row(
            Modifier.border(1.dp, colors.outlineVariant, RoundedCornerShape(24.dp))
                .padding(end = 3.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (issue)
                Box {
                    val description = t("Mention someone", "멘션 추가")
                    IconButton(
                        { mentions = true },
                        modifier = Modifier.semantics { contentDescription = description },
                    ) {
                        Text("@", fontSize = 18.sp)
                    }
                    DropdownMenu(mentions, { mentions = false }) {
                        listOfNotNull(dept?.coordinator, worker).forEach { actor ->
                            DropdownMenuItem(
                                { By(actor) },
                                {
                                    val quoted =
                                        actor.name.replace("\\", "\\\\").replace("\"", "\\\"")
                                    room.drafts[key] =
                                        value +
                                            (if (value.isEmpty() || value.last().isWhitespace()) ""
                                            else " ") +
                                            "@\"" +
                                            quoted +
                                            "\" "
                                    mentions = false
                                },
                            )
                        }
                    }
                }
            BasicTextField(
                value,
                { room.drafts[key] = it },
                Modifier.weight(1f)
                    .heightIn(min = 50.dp)
                    .semantics { contentDescription = hint }
                    .padding(
                        start = if (issue) 0.dp else 15.dp,
                        end = 6.dp,
                        top = 13.dp,
                        bottom = 13.dp,
                    ),
                textStyle = MaterialTheme.typography.bodyLarge.copy(color = colors.onSurface),
                cursorBrush = SolidColor(colors.primary),
                maxLines = 5,
                decorationBox = { field ->
                    Box {
                        if (value.isEmpty())
                            Text(
                                hint,
                                color = muted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        field()
                    }
                },
            )
            FilledIconButton(
                { room.send(key, value, issue) },
                enabled = value.isNotBlank() && !room.busy,
                modifier = Modifier.size(48.dp).semantics { contentDescription = send },
            ) {
                Text("↑", fontSize = 22.sp)
            }
        }
    }
}
