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
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.*
import androidx.compose.ui.unit.*
import dev.akaito.ui.*
import java.text.DateFormat
import java.util.Date
import kotlin.math.roundToInt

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
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Gap.xs),
    ) {
        StatusIcon(status)
        Crossfade(status, animationSpec = Motion.settle(), label = "status label") {
            Ink(label(it), style = Type.meta, color = statusTone(it))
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
    return border(1.dp, colors.outlineVariant, shape).press(onClick = onClick)
}

@Composable
fun Arrival(room: Room, id: String, tail: Boolean = false, content: @Composable () -> Unit) {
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
        Modifier.then(
                if (tail && initial)
                    Modifier.clipToBounds().layout { measurable, constraints ->
                        val child = measurable.measure(constraints)
                        layout(child.width, (child.height * value.value).roundToInt()) {
                            child.place(0, 0)
                        }
                    }
                else Modifier
            )
            .graphicsLayer {
                alpha = value.value
                translationY = if (tail) 0f else (1f - value.value) * 6.dp.toPx()
            }
    ) {
        content()
    }
}
