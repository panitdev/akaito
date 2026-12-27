package dev.akaito

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.*
import androidx.compose.ui.layout.layout
import androidx.compose.ui.text.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.unit.*
import dev.akaito.ui.Action
import dev.akaito.ui.Count
import dev.akaito.ui.Glyph
import dev.akaito.ui.Symbol
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@Composable
fun RunCard(room: Room, run: Run, target: Route, department: String?) {
    val progress = room.progress[run.id]
    val expanded = room.expanded[run.id] ?: run.active
    Column(Modifier.fillMaxWidth()) {
        By(run.actor, run.initiated_by, department = department, time = run.created_at)
        Column(
            Modifier.fillMaxWidth()
                .padding(top = 6.dp)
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
                val angle by
                    animateFloatAsState(if (expanded) 180f else 0f, change(), label = "steps")
                Box(Modifier.rotate(angle)) { Symbol(Glyph.Down) }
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
                    if (progress == null) Box(Modifier.height(24.dp)) { Loading() }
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
                    Arrival(room, request.id, tail = true) {
                        Box(Modifier.padding(top = 6.dp)) {
                            ApprovalCard(room, request, run.status == "waiting_approval")
                        }
                    }
                }
            }
    }
}

@Composable
private fun Stream(text: String) {
    // Each append owns its fade. Later updates cannot cancel a suffix already in flight.
    var previous by remember { mutableStateOf(text) }
    val fades = remember {
        mutableStateMapOf<Int, Pair<Int, Animatable<Float, AnimationVector1D>>>()
    }
    val ink = colors.onSurface
    val prefix = if (text.startsWith(previous)) previous.length else text.length
    val scope = rememberCoroutineScope()
    SideEffect {
        if (!text.startsWith(previous)) fades.clear()
        if (prefix < text.length) {
            val fade = Animatable(0f)
            fades[prefix] = text.length to fade
            scope.launch {
                fade.animateTo(1f, tween(90, easing = easing))
                if (fades[prefix]?.second === fade) fades.remove(prefix)
            }
        }
        previous = text
    }
    Text(
        buildAnnotatedString {
            append(text)
            for ((from, chunk) in fades) if (chunk.first <= prefix)
                addStyle(SpanStyle(color = ink.copy(alpha = chunk.second.value)), from, chunk.first)
            if (prefix < text.length)
                addStyle(SpanStyle(color = ink.copy(alpha = 0f)), prefix, text.length)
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
    val phase by animateFloatAsState(if (pending) 1f else 0f, change(), label = "approval")
    val background = lerp(colors.surfaceVariant, colors.tertiaryContainer, phase)
    // Each line keeps its own baseline and glyph size as the available space contracts.
    fun Modifier.share(fraction: Float, pills: Boolean = false) =
        clipToBounds().layout { measurable, constraints ->
            val child = measurable.measure(constraints)
            val height = (child.height * fraction).roundToInt()
            layout(child.width, height) {
                child.placeWithLayer(0, (height - child.height) / 2) {
                    alpha =
                        if (pills) kotlin.math.sqrt(fraction)
                        else ((fraction - .6f) / .4f).coerceIn(0f, 1f)
                }
            }
        }
    Column(
        Modifier.fillMaxWidth().background(background, shape).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        val title =
            if (approval.kind == "command") t("Command request", "명령 실행 요청")
            else t("Approval request", "승인 요청")
        Text(
            title,
            fontWeight = FontWeight.SemiBold,
            color = lerp(colors.onSurface, colors.onTertiaryContainer, phase),
        )
        SelectionContainer { Text(approval.summary, fontFamily = FontFamily.Monospace) }
        Column {
            if (phase > 0f)
                Column {
                    Row(Modifier.share(phase), verticalAlignment = Alignment.CenterVertically) {
                        Text(t("Automatically denied in ", "자동 거부까지 "), style = small)
                        Count(((remaining.coerceAtLeast(0) + 999) / 1000).toInt(), colors.onSurface)
                        Text(t(" s", "초"), style = small)
                    }
                    Row(
                        Modifier.share(phase, pills = true),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        val labelAlpha = ((phase - .46f) / .54f).coerceIn(0f, 1f)
                        Action(
                            t("Allow once", "한 번 허용"),
                            labelAlpha = labelAlpha,
                            solid = true,
                            enabled =
                                pending &&
                                    !room.busy &&
                                    room.client.mayDecide(approval, "allow_once"),
                        ) {
                            room.decide(approval, "allow_once")
                        }
                        Action(
                            t("Deny", "거부"),
                            labelAlpha = labelAlpha,
                            enabled =
                                pending && !room.busy && room.client.mayDecide(approval, "deny"),
                        ) {
                            room.decide(approval, "deny")
                        }
                    }
                }
            if (phase < 1f) {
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
                Box(Modifier.share(1 - phase)) { Text(actor + " · " + result, style = small) }
            }
        }
    }
}
