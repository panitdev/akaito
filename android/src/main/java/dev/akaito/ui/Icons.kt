package dev.akaito.ui

import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.*
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.*
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.unit.*
import dev.akaito.*

private const val ring = "M12 3a9 9 0 1 1 0 18a9 9 0 1 1 0 -18"

enum class Glyph(data: String) {
    Workspace("M3 5h18v14H3ZM9 5v14M12 10h5M12 14h3"),
    Logout("M10 4H4v16h6M9 12h12M16 7l5 5 -5 5"),
    Back("M15 5l-7 7 7 7"),
    Add("M5 12h14M12 5v14"),
    Check("M4 12l5 5 11 -11"),
    Close("M6 6l12 12M6 18L18 6"),
    Send("M12 20V4M5 11l7 -7 7 7"),
    Mention("M16 8v6q0 4 4 1Q23 4 12 3a9 9 0 1 0 4 17M16 12a4 4 0 1 1 -8 0a4 4 0 1 1 8 0"),
    Refresh("M20 4v6h-6M20 10a8 8 0 1 0 0 5"),
    Worker("M8 8a4 4 0 1 0 8 0a4 4 0 1 0 -8 0M4 20q1 -6 8 -6t8 6"),
    Repo("M5 18V6q0 -3 3 -3h11v14H8a2 2 0 0 0 0 4h11M10 7h5"),
    Down("M6 9l6 6 6 -6"),
    Alert(ring + "M12 7v6M12 16v.2"),
    Play("M6 4l14 8 -14 8Z"),
    Stop("M5 5h14v14H5Z"),
    Chat("M3 8q0 -4 4 -4h10q4 0 4 4v6q0 4 -4 4H9l-6 3Z M8 10h8M8 14h4"),
    Issues("M10 6h10M10 12h10M10 18h10M3 6l1 1 2 -2M3 12l1 1 2 -2M4 18h1"),
    Inbox("M3 13l3 -8h12l3 8v6H3ZM3 13h5l2 3h4l2 -3h5"),
    Menu("M4 10l8 -6 8 6M4 15l8 5 8 -5"),
    Info(ring + "M12 11v5M12 7.5v.2"),
    Open(ring),
    Progress(ring + "M12 6v12a6 6 0 0 0 0 -12"),
    Review(ring + "M8 12a4 4 0 1 0 8 0a4 4 0 1 0 -8 0"),
    Done(ring + "M7.5 12l3 3 6 -6"),
    Canceled(ring + "M6 18L18 6"),
    Running(ring + "M5 12h4l2 -5 3 10 2 -5h3"),
    Queued(ring + "M12 6v6l4 2"),
    Starting(ring + "M10 8l6 4 -6 4Z"),
    Success("M2 12l4 4 9 -10M10 14l3 3 9 -10"),
    Failed(ring + "M9 9l6 6M9 15l6 -6"),
    Stopping(ring + "M9 9h6v6H9Z"),
    Interrupted(ring + "M10 9v6M14 9v6"),
    Unknown(ring + "M9 9q0 -3 3 -3t3 3q0 2 -3 4M12 16v.2");

    val path = PathParser().parsePathString(data).toPath()
}

@Composable
fun Symbol(
    glyph: Glyph,
    color: Color = colors.onSurface,
    size: Dp = 22.dp,
    opacity: () -> Float = { 1f },
) {
    Canvas(Modifier.size(size)) {
        val factor = this.size.width / 24f
        scale(factor, factor, androidx.compose.ui.geometry.Offset.Zero) {
            drawPath(
                glyph.path,
                color,
                alpha = opacity(),
                style = Stroke(1.9f, cap = StrokeCap.Round, join = StrokeJoin.Round),
            )
        }
    }
}

@Composable
fun statusTone(status: String): Color {
    val night = colors.surface.luminance() < .5f
    return when (status) {
        "running" -> if (night) Color(0xffff6971) else Color(0xffca1334)
        "in_review",
        "waiting_approval" -> colors.tertiary
        "done",
        "succeeded" -> if (night) Color(0xff67ca94) else Color(0xff167347)
        "failed" -> colors.error
        else -> muted
    }
}

@Composable
fun StatusIcon(status: String) {
    Crossfade(status, animationSpec = Motion.settle(), label = "status") { value ->
        val glyph =
            when (value) {
                "open" -> Glyph.Open
                "in_progress" -> Glyph.Progress
                "in_review" -> Glyph.Review
                "waiting_approval" -> Glyph.Alert
                "running" -> Glyph.Running
                "queued" -> Glyph.Queued
                "starting" -> Glyph.Starting
                "succeeded" -> Glyph.Success
                "done" -> Glyph.Done
                "failed" -> Glyph.Failed
                "canceling" -> Glyph.Stopping
                "stopped" -> Glyph.Stop
                "canceled" -> Glyph.Canceled
                "interrupted" -> Glyph.Interrupted
                else -> Glyph.Unknown
            }
        val pulse =
            if (value == "running")
                rememberInfiniteTransition(label = "running")
                    .animateFloat(
                        1f,
                        .5f,
                        infiniteRepeatable(tween(600), RepeatMode.Reverse),
                        label = "pulse",
                    )
            else null
        Symbol(glyph, statusTone(value), 18.dp) { pulse?.value ?: 1f }
    }
}
