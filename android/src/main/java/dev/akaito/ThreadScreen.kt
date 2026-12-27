package dev.akaito

import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.*
import androidx.compose.foundation.shape.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import dev.akaito.ui.*

@Composable
fun ThreadScreen(room: Room, target: Route, dept: Department?, detail: Detail?) {
    val index = room.index ?: return

    if (dept == null) return
    val latest = detail?.thread?.attempts?.items?.lastOrNull()
    val machine = index.machines.find { it.id == (detail?.repository ?: dept.repository).daemon_id }
    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = Gap.l),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Gap.s),
        ) {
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
        }
        HorizontalDivider()
        MachineNotice(machine)
        if (detail == null) {
            if (room.error == null) Loading()
            return@Column
        }
        val thread = detail.thread
        val data = history(thread)
        val position = threadPosition(room, target, latest, data.lastOrNull()?.first)
        val alpha = remember { Animatable(0f) }
        LaunchedEffect(Unit) { alpha.animateTo(1f, change()) }
        LazyColumn(
            modifier =
                Modifier.weight(1f).fillMaxWidth().graphicsLayer { this.alpha = alpha.value },
            state = position,
            reverseLayout = true,
            contentPadding = PaddingValues(15.dp),
            verticalArrangement = Arrangement.Bottom,
        ) {
            if (data.isEmpty())
                item {
                    Text(
                        t("Send a message to start the conversation.", "메시지를 보내 대화를 시작하세요."),
                        color = muted,
                    )
                }
            items(data.asReversed(), key = { it.first }) { entry ->
                Arrival(room, entry.first, tail = true) {
                    Box(Modifier.padding(top = 14.dp)) {
                        when (val item = entry.third) {
                            is Message -> Bubble(room, item, index.issues)
                            is Run -> RunCard(room, item, target, dept.name)
                            is Change -> ActivityLine(item, thread.attempts.items)
                        }
                    }
                }
            }

            older(room, thread)
        }
        Composer(room, dept)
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

@Composable
private fun Bubble(room: Room, message: Message, issues: List<Issue>) {
    val mine = message.actor.id == room.workspace.actor_id
    Column(
        Modifier.fillMaxWidth(),
        horizontalAlignment = if (mine) Alignment.End else Alignment.Start,
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        By(message.actor, message.initiated_by, time = message.created_at)
        val background = if (mine) colors.secondaryContainer else colors.surfaceVariant
        val modifier =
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
        val linked = issues.filter { it.origin_message_id == message.id }
        for (card in linked) IssueCard(room, card)
        val notice = message.linked_issue_id
        if (notice != null)
            TextButton({ room.navigate(Route(Screen.Issue, room.route.department, notice)) }) {
                Text(issues.find { it.id == notice }?.title ?: t("Open issue", "이슈 열기"))
            }
    }
}

@Composable
private fun Composer(room: Room, dept: Department) {
    val value = room.drafts[dept.id].orEmpty()
    Column(Modifier.fillMaxWidth().padding(horizontal = Gap.m, vertical = Gap.s)) {
        Entry {
            Spacer(Modifier.width(Gap.l))
            Field(value, t("Message ", "메시지 보내기 · ") + dept.name, Modifier.weight(1f)) {
                room.drafts[dept.id] = it
            }
            Tool(
                Glyph.Send,
                t("Send", "보내기"),
                enabled = value.isNotBlank() && !room.busy,
                solid = true,
            ) {
                room.send(dept.id, value, false)
            }
        }
    }
}
