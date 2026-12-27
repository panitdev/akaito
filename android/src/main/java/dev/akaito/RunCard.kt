package dev.akaito

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.*
import androidx.compose.ui.text.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.unit.*
import dev.akaito.ui.Glyph
import dev.akaito.ui.Symbol
import kotlinx.coroutines.delay

@Composable
fun RunCard(room: Room, run: Run, target: Route, department: String?) {
    val progress = room.progress[run.id]
    val expanded = room.expanded[run.id] ?: run.active
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        By(run.actor, run.initiated_by, department = department, time = run.created_at)
        Column(
            Modifier.fillMaxWidth()
                .feedback {
                    room.expanded[run.id] = !expanded
                    if (!expanded) room.refresh()
                }
                .padding(12.dp)
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Status(if (run.status == "canceled") "stopped" else run.status)
                Spacer(Modifier.weight(1f))
                Text(
                    if (expanded) t("Hide steps", "단계 접기") else t("Show steps", "단계 보기"),
                    color = muted,
                    style = small,
                )
                Box(Modifier.rotate(if (expanded) 180f else 0f)) { Symbol(Glyph.Down) }
            }
            if (progress?.lost == true)
                Text(
                    t(
                        "History was unavailable. Started from recent messages.",
                        "기록을 복원하지 못해 최근 메시지로 시작했습니다.",
                    ),
                    style = small,
                )
            if (run.status == "unknown")
                Text(
                    t(
                        "The machine hasn’t confirmed a stop. Check it before restarting.",
                        "머신이 중지를 확인하지 않았습니다. 다시 시작하기 전에 확인하세요.",
                    ),
                    style = small,
                )
            AnimatedVisibility(
                expanded,
                enter = expandVertically(change()) + fadeIn(change()),
                exit = shrinkVertically(change()) + fadeOut(change()),
            ) {
                Column(verticalArrangement = Arrangement.spacedBy(5.dp)) {
                    if (progress == null) Text(t("Loading…", "불러오는 중…"), color = muted)
                    else {
                        if (progress.events.firstOrNull()?.seq?.let { it > 1 } == true)
                            Text(t("Recent steps only", "최근 단계만 표시"), style = small)
                        for (record in progress.events) {
                            val event = record.event
                            if (event.type.startsWith("tool_"))
                                event.summary?.let { Text("·  " + it, style = small) }
                        }
                        val stream = progress.events.joinToString("") { it.event.text.orEmpty() }
                        if (stream.isNotBlank()) Stream(stream)
                    }
                }
            }
        }
        progress
            ?.approvals
            ?.filter { it.matches(run, target.department.orEmpty(), target.issue) }
            ?.forEach { request ->
                key(request.id) {
                    Arrival(room, request.id) {
                        ApprovalCard(room, request, run.status == "waiting_approval")
                    }
                }
            }
    }
}

@Composable
private fun Stream(text: String) {
    var previous by remember { mutableStateOf(text) }
    val opacity = remember { Animatable(1f) }
    LaunchedEffect(text) {
        if (previous != text) {
            opacity.snapTo(0f)
            opacity.animateTo(1f, tween(90, easing = easing))
            previous = text
        }
    }
    val split = if (text.startsWith(previous)) previous.length else 0
    val ink = colors.onSurface
    Text(
        buildAnnotatedString {
            append(text, 0, split)
            withStyle(SpanStyle(color = ink.copy(alpha = opacity.value))) {
                append(text, split, text.length)
            }
        }
    )
}

@Composable
fun ApprovalCard(room: Room, approval: Approval, waiting: Boolean) {
    var remaining by
        remember(approval.expires_at) {
            mutableLongStateOf(approval.expires_at - System.currentTimeMillis())
        }
    LaunchedEffect(approval.id, approval.decision) {
        while (approval.decision == null && remaining > 0) {
            delay(minOf(remaining, 1000L))
            remaining = approval.expires_at - System.currentTimeMillis()
        }
    }
    val decision = approval.decision
    val pending = decision == null && remaining > 0 && waiting
    val background by
        animateColorAsState(
            if (pending) colors.tertiaryContainer else colors.surfaceVariant,
            change(),
            label = "decision",
        )
    Column(
        Modifier.fillMaxWidth()
            .background(background, shape)
            .animateContentSize(change())
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        val title =
            if (approval.kind == "command") t("Command request", "명령 실행 요청")
            else t("Approval request", "승인 요청")
        Text(
            title,
            fontWeight = FontWeight.SemiBold,
            color = if (pending) colors.onTertiaryContainer else colors.onSurface,
        )
        SelectionContainer { Text(approval.summary, fontFamily = FontFamily.Monospace) }
        AnimatedVisibility(
            pending,
            enter = expandVertically(change()) + fadeIn(change()),
            exit = shrinkVertically(change()) + fadeOut(change()),
        ) {
            Column {
                Text(
                    t("Automatically denied in ", "자동 거부까지 ") +
                        ((remaining.coerceAtLeast(0) + 999) / 1000) +
                        t(" s", "초"),
                    style = small,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(
                        { room.decide(approval, "allow_once") },
                        enabled =
                            pending && !room.busy && room.client.mayDecide(approval, "allow_once"),
                    ) {
                        Text(t("Allow once", "한 번 허용"))
                    }
                    OutlinedButton(
                        { room.decide(approval, "deny") },
                        enabled = pending && !room.busy && room.client.mayDecide(approval, "deny"),
                    ) {
                        Text(t("Deny", "거부"))
                    }
                }
            }
        }
        AnimatedVisibility(!pending, enter = fadeIn(change()), exit = fadeOut(change())) {
            val actor =
                if (approval.decided_by == room.workspace.actor_id)
                    room.owner + " · " + label("human")
                else label("system")
            val result =
                when {
                    decision == null && remaining > 0 -> t("Checking decision…", "결정 확인 중…")
                    decision == "allow_once" && approval.allowed == false ->
                        t("Allowed once, but not applied", "한 번 허용했지만 적용되지 않음")
                    decision == "allow_once" && approval.responded_at == null ->
                        t("Allowed once · waiting for machine", "한 번 허용 · 머신 응답 대기 중")
                    else -> label(decision ?: "expired")
                }
            Text(actor + " · " + result, style = small)
        }
    }
}
