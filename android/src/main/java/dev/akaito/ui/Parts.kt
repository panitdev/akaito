package dev.akaito.ui

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.interaction.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.*
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.*
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import dev.akaito.*
import kotlinx.coroutines.launch

val targetSize = 48.dp

@Composable
fun Ink(
    text: String,
    modifier: Modifier = Modifier,
    style: TextStyle = Type.body,
    color: Color = colors.onSurface,
    maxLines: Int = Int.MAX_VALUE,
) {
    Text(
        text,
        modifier,
        color,
        style = style,
        maxLines = maxLines,
        overflow = TextOverflow.Ellipsis,
    )
}

@Composable
fun Modifier.press(
    enabled: Boolean = true,
    shape: Shape = Curve.medium,
    fullRow: Boolean = false,
    onClick: () -> Unit,
): Modifier {
    val source = remember { MutableInteractionSource() }
    val focus by source.collectIsFocusedAsState()
    val hover by source.collectIsHoveredAsState()
    val pressed by source.collectIsPressedAsState()
    val scope = rememberCoroutineScope()
    val amount = remember { Animatable(0f) }
    var touching by remember { mutableStateOf(false) }
    LaunchedEffect(focus, hover, pressed, enabled) {
        if (!touching)
            amount.animateTo(
                if (!enabled) 0f else if (pressed) 1f else if (focus || hover) .5f else 0f,
                Motion.press(),
            )
    }
    // The immediate tint also covers a tap shorter than one frame. Size
    // starts at rest and responds only to the continuous press spring.
    val scale by
        animateFloatAsState(
            if (!fullRow && enabled && (touching || pressed)) .975f else 1f,
            Motion.press(),
            visibilityThreshold = .00005f,
            label = "press scale",
        )
    val ink = colors.onSurface
    return sizeIn(minWidth = targetSize, minHeight = targetSize)
        .graphicsLayer {
            scaleX = scale
            scaleY = scaleX
            alpha = if (enabled) 1f else .42f
        }
        .clip(shape)
        .then(if (focus) Modifier.border(2.dp, ink, shape) else Modifier)
        .drawWithContent {
            drawContent()
            drawRect(ink, alpha = .1f * amount.value)
        }
        .pointerInput(enabled) {
            if (enabled)
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    touching = true
                    scope.launch {
                        // Mark a new touch before the first spring frame, including in a scrolling
                        // parent.
                        if (amount.value == 0f) amount.snapTo(.32f)
                        amount.animateTo(1f, Motion.press())
                    }
                    try {
                        waitForUpOrCancellation()
                    } finally {
                        touching = false
                        scope.launch { amount.animateTo(0f, Motion.press()) }
                    }
                }
        }
        .clickable(
            interactionSource = source,
            indication = null,
            enabled = enabled,
            role = Role.Button,
            onClick = onClick,
        )
}

@Composable
fun Action(
    text: String,
    enabled: Boolean = true,
    solid: Boolean = false,
    icon: Glyph? = null,
    labelAlpha: Float = 1f,
    onClick: () -> Unit,
) {
    val ink = if (solid) colors.onPrimary else colors.primary
    Box(
        Modifier.press(enabled, Curve.large, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Row(
            Modifier.background(if (solid) colors.primary else colors.surfaceVariant, Curve.large)
                .padding(horizontal = Gap.l, vertical = Gap.s),
            horizontalArrangement = Arrangement.spacedBy(Gap.s),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (icon != null) Symbol(icon, ink, 18.dp)
            Ink(text, style = Type.label, color = ink.copy(alpha = labelAlpha))
        }
    }
}

@Composable
fun Tool(
    glyph: Glyph,
    description: String,
    enabled: Boolean = true,
    solid: Boolean = false,
    onClick: () -> Unit,
) {
    Box(
        Modifier.size(targetSize)
            .semantics { contentDescription = description }
            .press(enabled, Curve.large, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            Modifier.size(38.dp)
                .background(if (solid) colors.primary else colors.surfaceVariant, Curve.large),
            contentAlignment = Alignment.Center,
        ) {
            Symbol(glyph, if (solid) colors.onPrimary else colors.onSurface)
        }
    }
}

@Composable
fun TopBar(
    title: String,
    back: (() -> Unit)? = null,
    compact: Boolean = false,
    close: (() -> Unit)? = null,
    actions: @Composable RowScope.() -> Unit = {},
) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = Gap.m),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (close != null) Tool(Glyph.Close, t("Close", "닫기"), onClick = close)
        else if (back != null) Tool(Glyph.Back, t("Back", "뒤로"), onClick = back)
        Ink(
            title,
            Modifier.weight(1f).padding(horizontal = Gap.s).semantics { heading() },
            if (compact) Type.label else Type.heading,
            maxLines = 1,
        )
        actions()
    }
}

@Composable
fun IssueRow(
    title: String,
    status: String,
    worker: String,
    number: String,
    id: String = number,
    onClick: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth()
            .padding(horizontal = Gap.s)
            .press(shape = Curve.small, fullRow = true, onClick = onClick)
            .padding(horizontal = Gap.m, vertical = Gap.s),
        horizontalArrangement = Arrangement.spacedBy(Gap.m),
    ) {
        Box(Modifier.padding(top = Gap.xs)) { StatusIcon(status) }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Gap.xs)) {
            IssueTitle(id, title, false)
            Row(horizontalArrangement = Arrangement.spacedBy(Gap.s)) {
                Ink(worker, Modifier.weight(1f, fill = false), Type.meta, muted, 1)
                Crossfade(status, animationSpec = Motion.settle(), label = "label") {
                    Ink(label(it), style = Type.meta, color = statusTone(it), maxLines = 1)
                }
                Ink(number, style = Type.meta, color = muted, maxLines = 1)
            }
        }
    }
}

@Composable
fun Chip(text: String, icon: Glyph? = null, status: String? = null, onClick: (() -> Unit)? = null) {
    Box(
        if (onClick != null) Modifier.press(onClick = onClick)
        else Modifier.heightIn(min = targetSize),
        contentAlignment = Alignment.Center,
    ) {
        Row(
            Modifier.animateContentSize(Motion.settle())
                .background(colors.surfaceVariant, Curve.small)
                .padding(horizontal = Gap.m, vertical = Gap.s),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Gap.xs),
        ) {
            if (status != null) StatusIcon(status)
            if (icon != null && icon != Glyph.Down) Symbol(icon, muted, 18.dp)
            Crossfade(text, Modifier.weight(1f, false), Motion.settle(), label = "value") {
                Ink(it, style = Type.label, maxLines = 1)
            }
            if (icon == Glyph.Down || status != null) Symbol(Glyph.Down, muted, 16.dp)
        }
    }
}

@Composable
fun Choice(
    text: String,
    selected: Boolean,
    status: String? = null,
    icon: Glyph? = null,
    onClick: () -> Unit,
) {
    val feedback = LocalHapticFeedback.current
    Row(
        Modifier.fillMaxWidth()
            .semantics { this.selected = selected }
            .press(fullRow = true) {
                if (!selected) feedback.performHapticFeedback(HapticFeedbackType.SegmentTick)
                onClick()
            }
            .background(if (selected) colors.surfaceVariant else Color.Transparent)
            .padding(Gap.m),
        horizontalArrangement = Arrangement.spacedBy(Gap.m),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (status != null) StatusIcon(status)
        if (icon != null)
            Box(Modifier.width(Gap.xxl), contentAlignment = Alignment.Center) {
                Symbol(icon, muted)
            }
        Ink(text, Modifier.weight(1f))
        if (selected) Symbol(Glyph.Check)
    }
}

@Composable
fun Notice(text: String, error: Boolean = false, retry: (() -> Unit)? = null) {
    val tone = if (error) colors.error else muted
    Row(
        Modifier.fillMaxWidth().padding(vertical = Gap.s),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Gap.s),
    ) {
        Symbol(if (error) Glyph.Alert else Glyph.Info, tone, 18.dp)
        Ink(text, Modifier.weight(1f), Type.label, tone)
        if (retry != null) Action(t("Retry", "다시 시도"), onClick = retry)
    }
}

@Composable
fun Entry(content: @Composable RowScope.() -> Unit) {
    Row(
        Modifier.fillMaxWidth().background(colors.surfaceVariant, Curve.large).padding(Gap.xs),
        verticalAlignment = Alignment.CenterVertically,
        content = content,
    )
}

@Composable
fun Field(
    value: String,
    hint: String,
    modifier: Modifier = Modifier,
    singleLine: Boolean = false,
    enabled: Boolean = true,
    secret: Boolean = false,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default,
    minLines: Int = 1,
    maxLines: Int = 5,
    placeholder: String = hint,
    onChange: (String) -> Unit,
) {
    BasicTextField(
        value,
        onChange,
        modifier.heightIn(min = targetSize).semantics { contentDescription = hint },
        textStyle = Type.body.copy(color = colors.onSurface),
        cursorBrush = SolidColor(colors.primary),
        singleLine = singleLine,
        minLines = if (singleLine) 1 else minLines,
        maxLines = if (singleLine) 1 else maxLines,
        enabled = enabled,
        visualTransformation =
            if (secret) PasswordVisualTransformation() else VisualTransformation.None,
        keyboardOptions = keyboardOptions,
        keyboardActions = keyboardActions,
        decorationBox = { field ->
            Box(contentAlignment = Alignment.CenterStart) {
                if (value.isEmpty() && placeholder.isNotEmpty())
                    Ink(placeholder, color = muted, maxLines = 1)
                field()
            }
        },
    )
}

@Composable
fun TimelineItem(last: Boolean, content: @Composable () -> Unit) {
    val line = colors.outlineVariant
    val dot = colors.outline
    Box(
        Modifier.fillMaxWidth()
            .drawBehind {
                val x = Gap.xs.toPx()
                val y = Gap.m.toPx()
                drawLine(line, Offset(x, 0f), Offset(x, if (last) y else size.height), 1.dp.toPx())
                drawCircle(dot, 3.dp.toPx(), Offset(x, y))
            }
            .padding(start = Gap.xl, bottom = Gap.xl)
    ) {
        content()
    }
}
