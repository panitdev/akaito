package dev.akaito.ui

import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicText
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.*
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.*
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import dev.akaito.*
import kotlin.math.roundToInt
import kotlin.math.sqrt
import kotlinx.coroutines.launch

@Composable
internal fun RunSteps(
    status: String,
    expanded: Boolean,
    toggle: () -> Unit,
    notice: @Composable ColumnScope.() -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) {
    val phase by
        animateFloatAsState(
            if (expanded) 1f else 0f,
            Motion.settle(),
            visibilityThreshold = .0001f,
            label = "steps",
        )
    val title = if (expanded) t("Hide steps", "단계 접기") else t("Show steps", "단계 보기")
    val surface = lerp(colors.surface, colors.surfaceContainerLow, phase)
    Column(
        Modifier.fillMaxWidth()
            .background(surface, Curve.medium)
            .border(1.dp, colors.outlineVariant, Curve.medium)
    ) {
        Row(
            Modifier.fillMaxWidth()
                .semantics { contentDescription = title }
                .press(fullRow = true, onClick = toggle)
                .padding(horizontal = Gap.m, vertical = Gap.s),
            horizontalArrangement = Arrangement.spacedBy(Gap.s),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.weight(1f)) { Status(status) }
            Box(Modifier.rotate(180f * phase)) { Symbol(Glyph.Down, muted) }
        }
        Column(
            Modifier.fillMaxWidth().animateContentSize(Motion.settle()).padding(horizontal = Gap.m),
            content = notice,
        )
        if (expanded || phase > 0f)
            Column(
                Modifier.fillMaxWidth()
                    .share(phase)
                    .padding(start = Gap.m, end = Gap.m, bottom = Gap.m),
                verticalArrangement = Arrangement.spacedBy(Gap.xs),
                content = content,
            )
    }
}

@Composable
internal fun RunStep(summary: String, last: Boolean) {
    val line = colors.outlineVariant
    val dot = muted
    Ink(
        summary,
        Modifier.fillMaxWidth()
            .drawBehind {
                val x = Gap.xs.toPx()
                val y = Gap.m.toPx()
                drawCircle(dot, 2.dp.toPx(), Offset(x, y))
                if (!last)
                    drawLine(
                        line,
                        Offset(x, y + Gap.xs.toPx()),
                        Offset(x, size.height + Gap.s.toPx()),
                        1.dp.toPx(),
                    )
            }
            .padding(start = Gap.l, top = Gap.xs, bottom = Gap.xs),
        style = Type.meta,
        color = muted,
    )
}

@Composable
internal fun StreamText(text: String) {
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
                fade.animateTo(1f, tween(90, easing = CubicBezierEasing(.2f, 0f, 0f, 1f)))
                if (fades[prefix]?.second === fade) fades.remove(prefix)
            }
        }
        previous = text
    }
    BasicText(
        buildAnnotatedString {
            append(text)
            for ((from, chunk) in fades) if (chunk.first <= prefix)
                addStyle(SpanStyle(color = ink.copy(alpha = chunk.second.value)), from, chunk.first)
            if (prefix < text.length)
                addStyle(SpanStyle(color = ink.copy(alpha = 0f)), prefix, text.length)
        },
        style = Type.body.copy(color = ink),
    )
}

@Composable
internal fun ApprovalText(summary: String) {
    // Preserve the complete review text, including command arguments, directory and reason.
    SelectionContainer {
        BasicText(
            summary,
            Modifier.fillMaxWidth().background(colors.surface, Curve.small).padding(Gap.s),
            style = Type.label.copy(fontFamily = FontFamily.Monospace, color = colors.onSurface),
            softWrap = true,
        )
    }
}

// One spring partitions the area between the pending controls and receipt.
// Keep natural glyph proportions. Reveal steps from their heading.
private fun Modifier.share(fraction: Float, center: Boolean = false, pills: Boolean = false) =
    clipToBounds().layout { measurable, constraints ->
        val child = measurable.measure(constraints)
        val height = (child.height * fraction).roundToInt()
        layout(child.width, height) {
            child.placeWithLayer(0, if (center) (height - child.height) / 2 else 0) {
                alpha =
                    when {
                        !center -> fraction
                        pills -> sqrt(fraction)
                        else -> ((fraction - .6f) / .4f).coerceIn(0f, 1f)
                    }
            }
        }
    }

@Composable
internal fun ApprovalPanel(
    title: String,
    summary: String,
    pending: Boolean,
    seconds: Int,
    canAllow: Boolean,
    canDeny: Boolean,
    choose: (String) -> Unit,
    result: @Composable () -> Unit,
) {
    val phase by
        animateFloatAsState(
            if (pending) 1f else 0f,
            Motion.settle(),
            visibilityThreshold = .0005f,
            label = "approval",
        )
    val background = lerp(colors.surfaceVariant, colors.tertiaryContainer, phase)
    val tone = lerp(colors.onSurface, colors.onTertiaryContainer, phase)
    Column(
        Modifier.fillMaxWidth().background(background, Curve.medium).padding(Gap.m),
        verticalArrangement = Arrangement.spacedBy(Gap.s),
    ) {
        Ink(title, Modifier.semantics { heading() }, style = Type.label, color = tone)
        ApprovalText(summary)
        Column {
            if (phase > 0f) {
                FlowRow(
                    Modifier.fillMaxWidth().share(phase, center = true),
                    horizontalArrangement = Arrangement.spacedBy(Gap.xs),
                ) {
                    Ink(t("Automatically denied in", "자동 거부까지"), style = Type.meta, color = tone)
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Count(seconds, tone)
                        Ink(t(" s", "초"), style = Type.meta, color = tone)
                    }
                }
                FlowRow(
                    Modifier.fillMaxWidth()
                        .share(phase, center = true, pills = true)
                        .padding(top = Gap.s),
                    horizontalArrangement = Arrangement.spacedBy(Gap.l),
                    verticalArrangement = Arrangement.spacedBy(Gap.s),
                ) {
                    val labelAlpha = ((phase - .46f) / .54f).coerceIn(0f, 1f)
                    Action(
                        t("Allow once", "한 번 허용"),
                        enabled = canAllow,
                        solid = true,
                        labelAlpha = labelAlpha,
                    ) {
                        choose("allow_once")
                    }
                    Action(t("Deny", "거부"), enabled = canDeny, labelAlpha = labelAlpha) {
                        choose("deny")
                    }
                }
            }
            if (phase < 1f)
                Box(Modifier.fillMaxWidth().share(1f - phase, center = true)) { result() }
        }
    }
}

@Composable
internal fun ApprovalActions(
    cancel: () -> Unit,
    confirm: String,
    enabled: Boolean,
    onConfirm: () -> Unit,
) {
    FlowRow(
        Modifier.fillMaxWidth().padding(top = Gap.l),
        horizontalArrangement = Arrangement.spacedBy(Gap.l, Alignment.End),
        verticalArrangement = Arrangement.spacedBy(Gap.s),
    ) {
        Action(t("Cancel", "취소"), onClick = cancel)
        Action(confirm, enabled = enabled, solid = true, onClick = onConfirm)
    }
}
