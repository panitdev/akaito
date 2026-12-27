package dev.akaito

import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import dev.akaito.ui.*

@Composable
fun ThreadScreen(room: Room, target: Route, dept: Department?, detail: Detail?) {
    val index = room.index ?: return
    if (dept == null) return
    val thread = detail?.thread
    val latest = thread?.attempts?.items?.lastOrNull()
    val repository = detail?.repository ?: dept.repository
    val machine = index.machines.find { it.id == repository.daemon_id }
    Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
        Row(
            Modifier.widthIn(max = chatWidth)
                .fillMaxWidth()
                .padding(horizontal = Gap.xl, vertical = Gap.m),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Gap.m),
        ) {
            Mark(dept.coordinator)
            Column(Modifier.weight(1f)) {
                Ink(dept.name, Modifier.semantics { heading() }, Type.heading)
                val coordinator = dept.coordinator.name.takeUnless { it == dept.name }
                Ink(
                    listOfNotNull(
                            coordinator,
                            label("coordinator"),
                            when (dept.runtime) {
                                "fake" -> t("Simulation", "시뮬레이션")
                                "codex" -> "Codex"
                                "opencode" -> "OpenCode"
                                else -> dept.runtime
                            },
                            repository.daemon_name,
                        )
                        .joinToString(" · "),
                    style = Type.meta,
                    color = muted,
                )
            }
            if (latest?.active == true) Stop(room, latest)
        }
        Box(Modifier.widthIn(max = chatWidth).fillMaxWidth().padding(horizontal = Gap.xl)) {
            MachineNotice(machine)
        }
        val data = if (thread == null) emptyList() else history(thread)
        val position =
            threadPosition(room, target, latest, data.lastOrNull()?.first, thread != null)
        // The reversed list is anchored at its bottom. Reserve space at the
        // top so the jump action never covers text or moves the composer.
        if (thread != null) LatestMessage(position)
        Box(Modifier.weight(1f).widthIn(max = chatWidth).fillMaxWidth().clipToBounds()) {
            if (thread == null) {
                if (room.error == null) Loading()
            } else {
                val byOrigin =
                    remember(index.issues) { index.issues.groupBy { it.origin_message_id } }
                val byId = remember(index.issues) { index.issues.associateBy { it.id } }
                // An origin and later notices may refer to the same issue. Only
                // one row should own its travelling title on this page.
                val anchors =
                    remember(thread.messages, index.issues) {
                        val ids = thread.messages.items.mapTo(hashSetOf()) { it.id }
                        buildMap {
                            for (issue in index.issues) {
                                val origin = issue.origin_message_id
                                if (origin != null && origin in ids) put(issue.id, origin)
                            }
                            for (message in thread.messages.items) {
                                message.linked_issue_id?.let { putIfAbsent(it, message.id) }
                            }
                        }
                    }
                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    state = position,
                    reverseLayout = true,
                    contentPadding = PaddingValues(horizontal = Gap.xl, vertical = Gap.m),
                    verticalArrangement = Arrangement.Bottom,
                ) {
                    if (data.isEmpty() && machine?.status != "revoked") {
                        item {
                            Notice(
                                t("Send a message to start the conversation.", "메시지를 보내 대화를 시작하세요.")
                            )
                        }
                    }
                    itemsIndexed(data.asReversed(), key = { _, entry -> entry.first }) { i, entry ->
                        val previous = data.getOrNull(data.lastIndex - i - 1)?.third as? Message
                        Arrival(room, entry.first, tail = true) {
                            when (val item = entry.third) {
                                is Message -> {
                                    val notice =
                                        item.actor.kind == "system" || item.linked_issue_id != null
                                    val grouped =
                                        !notice &&
                                            previous != null &&
                                            previous.actor.id == item.actor.id &&
                                            previous.initiated_by.id == item.initiated_by.id &&
                                            previous.linked_issue_id == null
                                    Column(
                                        Modifier.fillMaxWidth()
                                            .padding(top = if (grouped) Gap.xs else Gap.l),
                                        horizontalAlignment =
                                            if (item.actor.id == room.workspace.actor_id)
                                                Alignment.End
                                            else Alignment.Start,
                                        verticalArrangement = Arrangement.spacedBy(Gap.s),
                                    ) {
                                        if (notice && item.linked_issue_id == null) {
                                            val text =
                                                item.text().ifBlank {
                                                    t("Issue updated", "이슈 업데이트")
                                                }
                                            Notice(
                                                text +
                                                    " · " +
                                                    item.actor.name +
                                                    " · " +
                                                    label(item.actor.kind) +
                                                    " · " +
                                                    localTime(item.created_at)
                                            )
                                        } else if (!notice) {
                                            if (!grouped)
                                                By(
                                                    item.actor,
                                                    item.initiated_by,
                                                    time = item.created_at,
                                                )
                                            else if (
                                                previous!!.created_at / 60000L !=
                                                    item.created_at / 60000L
                                            )
                                                Ink(
                                                    localTime(item.created_at),
                                                    style = Type.meta,
                                                    color = muted,
                                                )
                                            ChatBody(
                                                item.text(),
                                                item.actor.id == room.workspace.actor_id,
                                            )
                                            if (item.delivery != "none")
                                                Ink(
                                                    label(
                                                        if (item.delivery == "queued")
                                                            "queued_message"
                                                        else item.delivery
                                                    ),
                                                    style = Type.meta,
                                                    color = muted,
                                                )
                                        }
                                        for (issue in byOrigin[item.id].orEmpty()) {
                                            ChatIssue(issue) {
                                                room.navigate(
                                                    Route(
                                                        Screen.Issue,
                                                        issue.department_id,
                                                        issue.id,
                                                    )
                                                )
                                            }
                                        }
                                        item.linked_issue_id?.let { id ->
                                            val issue = byId[id]
                                            fun open() =
                                                room.navigate(
                                                    Route(
                                                        Screen.Issue,
                                                        issue?.department_id ?: dept.id,
                                                        id,
                                                    )
                                                )
                                            when {
                                                issue == null ->
                                                    Action(
                                                        t("Open issue", "이슈 열기"),
                                                        icon = Glyph.Issues,
                                                        onClick = ::open,
                                                    )
                                                issue.origin_message_id == item.id -> Unit
                                                anchors[id] == item.id -> ChatIssue(issue, ::open)
                                                else -> {
                                                    val status = item.source_status
                                                    Ink(
                                                        listOfNotNull(
                                                                "#${issue.number}",
                                                                item.source_worker_name,
                                                                if (status == null)
                                                                    t("Issue updated", "이슈 업데이트")
                                                                else
                                                                    label(
                                                                        if (status == "canceled")
                                                                            "stopped"
                                                                        else status
                                                                    ),
                                                            )
                                                            .joinToString(" · "),
                                                        Modifier.fillMaxWidth()
                                                            .press(
                                                                fullRow = true,
                                                                onClick = ::open,
                                                            ),
                                                        style = Type.meta,
                                                        color = muted,
                                                        maxLines = 1,
                                                    )
                                                }
                                            }
                                        }
                                    }
                                }
                                is Run ->
                                    Box(Modifier.padding(top = Gap.l)) {
                                        RunCard(room, item, target, dept.name)
                                    }
                                is Change ->
                                    Box(Modifier.padding(top = Gap.m)) {
                                        ActivityLine(item, thread.attempts.items)
                                    }
                            }
                        }
                    }
                    older(room, thread)
                }
            }
        }
        val value = room.drafts[dept.id].orEmpty()
        Row(
            Modifier.widthIn(max = chatWidth)
                .fillMaxWidth()
                .padding(start = Gap.xl, end = Gap.m, bottom = Gap.xs),
            horizontalArrangement = Arrangement.spacedBy(Gap.s),
            verticalAlignment = Alignment.Bottom,
        ) {
            Field(value, t("Message ", "메시지 보내기 · ") + dept.name, Modifier.weight(1f)) {
                room.drafts[dept.id] = it
            }
            Tool(
                Glyph.Send,
                t("Send", "보내기"),
                enabled = thread != null && value.isNotBlank() && !room.busy,
                solid = value.isNotBlank(),
            ) {
                room.send(dept.id, value, false)
            }
        }
    }
}

@Composable
internal fun history(thread: Timeline) =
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

@Composable
internal fun threadPosition(
    room: Room,
    target: Route,
    latest: Run?,
    tail: String?,
    loaded: Boolean = true,
): LazyListState {
    val position = room.positions.getOrPut(target) { LazyListState() }
    if (!loaded) return position
    val reversed = target.screen == Screen.Chat
    if (reversed) {
        var last by remember(position) { mutableStateOf(tail) }
        if (last != tail) {
            val atTail = !position.canScrollBackward && !position.isScrollInProgress
            SideEffect {
                last = tail
                if (atTail) position.requestScrollToItem(0)
            }
        }
        return position
    }
    // Sample the edge after initial layout and while the person scrolls. Content
    // growth alone must not disable following or move someone reading history.
    var follow by remember(position) { mutableStateOf(false) }
    val event = room.progress[latest?.id]?.events?.lastOrNull()?.seq
    LaunchedEffect(position) {
        var measured = false
        snapshotFlow {
                Triple(
                    position.layoutInfo.totalItemsCount,
                    position.isScrollInProgress,
                    !position.canScrollForward,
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

            position.scrollToItem((position.layoutInfo.totalItemsCount - 1).coerceAtLeast(0))
            val height = position.layoutInfo.visibleItemsInfo.lastOrNull()?.size ?: 0
            position.scrollBy(height.toFloat())
        }
    }
    return position
}
