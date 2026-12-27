package dev.akaito.ui

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.*
import dev.akaito.*
import kotlin.math.roundToInt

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
    val style = if (actor.kind == "coordinator") Curve.small else CircleShape
    val accent =
        if (actor.department_id == null) colors.primary
        else
            listOf(Color(0xff4664b4), Color(0xff047e63), Color(0xff7453a3), Color(0xff376e84))[
                actor.department_id.hashCode().and(3)]
    val ink = if (actor.department_id == null) colors.onPrimary else Color.White
    Box(
        Modifier.size(32.dp)
            .clip(style)
            .background(if (outline) colors.secondaryContainer else accent)
            .border(1.dp, accent, style)
            .clearAndSetSemantics {},
        contentAlignment = Alignment.Center,
    ) {
        Ink(
            actor.name.take(if (actor.name.firstOrNull()?.isHighSurrogate() == true) 2 else 1),
            color = if (outline) colors.onSecondaryContainer else ink,
            style = Type.meta,
            maxLines = 1,
        )
    }
}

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
        horizontalArrangement = Arrangement.spacedBy(Gap.s),
    ) {
        Mark(actor)
        val request =
            if (initiator != null && initiator.id != actor.id)
                t(" · for ", " · 요청자 ") + initiator.name
            else ""
        val group =
            if (department != null && actor.kind == "worker") t(" in ", " · ") + department else ""
        Ink(
            prefix +
                actor.name +
                " · " +
                label(actor.kind) +
                group +
                request +
                (time?.let { " · " + localTime(it) } ?: ""),
            style = Type.meta,
            color = muted,
        )
    }
}

@Composable
fun Arrival(room: Room, id: String, tail: Boolean = false, content: @Composable () -> Unit) {
    val initial =
        remember(id) { room.arrivals[id]?.let { System.nanoTime() - it < 160_000_000L } == true }
    val value = remember(id) { Animatable(if (initial) 0f else 1f, visibilityThreshold = .0005f) }
    LaunchedEffect(id) {
        if (initial) {
            room.arrivals.remove(id)
            value.animateTo(1f, Motion.settle())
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
