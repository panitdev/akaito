package dev.akaito

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.interaction.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import java.text.DateFormat
import java.util.Date

@Composable
fun label(status: String): String =
    when (status) {
        "open" -> t("Open", "열림")
        "in_progress" -> t("In progress", "진행 중")
        "in_review" -> t("In review", "검토 중")
        "done" -> t("Done", "완료")
        "canceled" -> t("Canceled", "취소됨")
        "queued" -> t("Queued", "대기 중")
        "starting" -> t("Starting", "시작 중")
        "running" -> t("Running", "실행 중")
        "waiting_approval" -> t("Needs approval", "승인 필요")
        "canceling" -> t("Stopping", "중지 중")
        "succeeded" -> t("Succeeded", "성공")
        "failed" -> t("Failed", "실패")
        "stopped" -> t("Stopped", "중지됨")
        "interrupted" -> t("Interrupted", "중단됨")
        "expired" -> t("Expired · automatically denied", "만료되어 자동 거부됨")
        "allow_once" -> t("Allowed once", "한 번 허용됨")
        "deny" -> t("Denied", "거부됨")
        "human" -> t("Person", "사람")
        "coordinator" -> t("Coordinator", "코디네이터")
        "worker" -> t("Worker", "작업자")
        "system" -> t("System", "시스템")
        "queued_message" -> t("Queued for delivery", "전달 대기 중")
        "steer",
        "prompt" -> t("Awaiting delivery", "전달 확인 중")
        "delivered" -> t("Delivered", "전달됨")
        else -> t("Unknown", "상태 불명")
    }

@Composable
fun Status(status: String) {
    Crossfade(status, animationSpec = change(), label = "status") { value ->
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(5.dp),
        ) {
            val symbol =
                when (value) {
                    "running" -> "∿"
                    "queued" -> "◌"
                    "starting" -> "▷"
                    "waiting_approval" -> "!"
                    "in_review" -> "◎"
                    "succeeded",
                    "done" -> "✓"
                    "failed" -> "×"
                    "canceling" -> "◧"
                    "canceled",
                    "stopped" -> "■"
                    "interrupted" -> "Ⅱ"
                    "in_progress" -> "◐"
                    "open" -> "○"
                    else -> "?"
                }
            val night = colors.surface.luminance() < .5
            val tone =
                when (value) {
                    "running" -> if (night) Color(0xffff6067) else Color(0xffd41534)
                    "waiting_approval",
                    "in_review" -> colors.onTertiaryContainer
                    "done",
                    "succeeded" -> if (night) Color(0xff67ca94) else Color(0xff167347)
                    else -> muted
                }
            val animation =
                if (value == "running")
                    rememberInfiniteTransition(label = "running")
                        .animateFloat(
                            1f,
                            .45f,
                            infiniteRepeatable(tween(600, easing = easing), RepeatMode.Reverse),
                            label = "pulse",
                        )
                else null
            Text(
                symbol,
                Modifier.clearAndSetSemantics {}.graphicsLayer { alpha = animation?.value ?: 1f },
                color = tone,
                fontWeight = FontWeight.Bold,
                fontSize = 16.sp,
            )
            Text(label(value), style = small, color = tone)
        }
    }
}

@Composable
fun Mark(actor: Actor) {
    val outline = actor.kind == "worker"
    val style = if (actor.kind == "coordinator") RoundedCornerShape(8.dp) else CircleShape
    val accent =
        if (actor.department_id == null) colors.primary
        else
            listOf(Color(0xff4664b4), Color(0xff047e63), Color(0xff7453a3), Color(0xff376e84))[
                actor.department_id.hashCode().and(3)]
    val ink = if (actor.department_id == null) colors.onPrimary else Color.White
    Box(
        Modifier.size(28.dp)
            .clip(style)
            .background(if (outline) colors.secondaryContainer else accent)
            .border(1.dp, accent, style)
            .clearAndSetSemantics {},
        contentAlignment = Alignment.Center,
    ) {
        Text(
            actor.name.take(if (actor.name.firstOrNull()?.isHighSurrogate() == true) 2 else 1),
            color = if (outline) colors.onSecondaryContainer else ink,
            style = small,
            fontWeight = FontWeight.Bold,
        )
    }
}

fun localTime(time: Long): String = DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(time))

@Composable
fun By(
    actor: Actor,
    initiator: Actor? = null,
    prefix: String = "",
    department: String? = null,
    time: Long? = null,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        Mark(actor)
        val request =
            if (initiator != null && initiator.id != actor.id)
                t(" · for ", " · 요청자 ") + initiator.name
            else ""
        val group =
            if (department != null && actor.kind == "worker") t(" in ", " · ") + department else ""
        Text(
            prefix +
                actor.name +
                " · " +
                label(actor.kind) +
                group +
                request +
                (time?.let { " · " + localTime(it) } ?: ""),
            style = small,
            color = muted,
        )
    }
}

@Composable
fun Modifier.feedback(onClick: () -> Unit): Modifier {
    val interactions = remember { MutableInteractionSource() }
    val pressed by interactions.collectIsPressedAsState()
    val hovered by interactions.collectIsHoveredAsState()
    val focused by interactions.collectIsFocusedAsState()
    val opacity by
        animateFloatAsState(
            if (pressed) .14f else if (focused || hovered) .08f else 0f,
            tween(90, easing = easing),
            label = "feedback",
        )
    return clip(shape)
        .background(colors.primary.copy(alpha = opacity))
        .border(
            if (focused) 2.dp else 1.dp,
            if (focused) colors.primary else colors.outlineVariant,
            shape,
        )
        .clickable(interactionSource = interactions, indication = null, onClick = onClick)
}

@Composable
fun Arrival(room: Room, id: String, content: @Composable () -> Unit) {
    val initial =
        remember(id) { room.arrivals[id]?.let { System.nanoTime() - it < 160_000_000L } == true }
    val value = remember(id) { Animatable(if (initial) 0f else 1f) }
    LaunchedEffect(id) {
        if (initial) {
            room.arrivals.remove(id)
            value.animateTo(1f, change())
        }
    }
    Box(
        Modifier.graphicsLayer {
            alpha = value.value
            translationY = (1f - value.value) * 6.dp.toPx()
        }
    ) {
        content()
    }
}

val LocalShared = staticCompositionLocalOf<SharedTransitionScope> { error("Missing transition") }
val LocalScene = staticCompositionLocalOf<AnimatedVisibilityScope> { error("Missing scene") }

@Composable
fun IssueTitle(issue: Issue, large: Boolean = false) {
    val modifier =
        with(LocalShared.current) {
            Modifier.sharedBounds(
                rememberSharedContentState(issue.id),
                LocalScene.current,
                enter = fadeIn(change()),
                exit = fadeOut(change()),
                boundsTransform = { _, _ -> move() },
            )
        }
    Row(
        modifier,
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        issue.worker?.let { Mark(it) }
        Text(
            issue.title,
            fontWeight = FontWeight.SemiBold,
            style =
                if (large) MaterialTheme.typography.titleLarge
                else MaterialTheme.typography.bodyMedium,
        )
    }
}

@Composable
fun IssueCard(room: Room, issue: Issue) {
    Column(
        Modifier.fillMaxWidth()
            .feedback { room.navigate(Route(Screen.Issue, issue.department_id, issue.id)) }
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        IssueTitle(issue)
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                "#" + issue.number,
                style = small,
                color = muted,
                fontFamily = FontFamily.Monospace,
            )
            Status(issue.displayStatus)
            Text(
                issue.worker?.name ?: t("No worker", "작업자 없음"),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                style = small,
                color = muted,
            )
        }
        Text(
            issue.department_name +
                " · " +
                t("Opened by ", "등록자 ") +
                issue.opened_by.name +
                " · " +
                label(issue.opened_by.kind),
            color = muted,
            style = small,
        )
    }
}
