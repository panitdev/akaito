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
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.*
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalInputModeManager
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
    ink: Color = colors.onSurface,
    compact: Boolean = false,
    onClick: () -> Unit,
): Modifier = feedback(enabled, shape, ink, compact, !fullRow, onClick)

@Composable
private fun Modifier.feedback(
    enabled: Boolean,
    shape: Shape,
    ink: Color,
    compact: Boolean = false,
    scaleButton: Boolean = false,
    onClick: (() -> Unit)? = null,
): Modifier {
    val input = LocalInputModeManager.current
    val scope = rememberCoroutineScope()
    val reduced = scope.coroutineContext[MotionDurationScale]?.scaleFactor == 0f
    val waves = remember { MutableInteractionSource() }
    val clicks = remember { MutableInteractionSource() }
    var focused by remember { mutableStateOf(false) }
    var pointerFocus by remember { mutableStateOf(false) }
    var hover by remember { mutableStateOf(false) }
    var surface by remember { mutableStateOf(IntSize.Zero) }
    val pressed by waves.collectIsPressedAsState()
    val keyboard = focused && !pointerFocus && input.inputMode == InputMode.Keyboard
    // Forward keyboard activation only. Pointer feedback starts on down even
    // when clickable waits for a scrolling parent to decide the gesture.
    if (keyboard && onClick != null)
        LaunchedEffect(clicks) {
            clicks.interactions.collect { if (it is PressInteraction) waves.emit(it) }
        }
    val scale by
        animateFloatAsState(
            if (scaleButton && enabled && pressed && !reduced) .975f else 1f,
            Motion.press(),
            visibilityThreshold = .00005f,
            label = "press scale",
        )
    return sizeIn(minWidth = targetSize, minHeight = targetSize)
        .onFocusChanged {
            focused = it.isFocused
            if (!focused) pointerFocus = false
        }
        .onPreviewKeyEvent {
            pointerFocus = false
            false
        }
        .pointerInput(enabled) {
            if (!enabled) return@pointerInput
            try {
                awaitPointerEventScope {
                    while (true) {
                        val event = awaitPointerEvent(PointerEventPass.Initial)
                        val change = event.changes.first()
                        hover =
                            change.type != PointerType.Touch &&
                                !change.pressed &&
                                (event.type == PointerEventType.Enter ||
                                    event.type == PointerEventType.Move)
                        if (!change.changedToDownIgnoreConsumed()) continue
                        pointerFocus = focused
                        val inset = Alignment.Center.align(surface, size, LayoutDirection.Ltr)
                        val point = change.position - inset.toOffset()
                        val down =
                            PressInteraction.Press(
                                Offset(
                                    point.x.coerceIn(0f, surface.width.toFloat()),
                                    point.y.coerceIn(0f, surface.height.toFloat()),
                                )
                            )
                        waves.tryEmit(down)
                        var up = false
                        try {
                            up = waitForUpOrCancellation(PointerEventPass.Initial) != null
                        } finally {
                            // Give even a sub-frame tap a draw before releasing
                            // the native ripple. Never delay clickable or a cancellation.
                            if (up)
                                scope.launch {
                                    withFrameNanos {}
                                    withFrameNanos {}
                                    waves.emit(PressInteraction.Release(down))
                                }
                            else waves.tryEmit(PressInteraction.Cancel(down))
                        }
                    }
                }
            } finally {
                hover = false
            }
        }
        .then(
            if (onClick == null) Modifier
            else
                Modifier.clickable(
                    interactionSource = clicks,
                    indication = null,
                    enabled = enabled,
                    role = Role.Button,
                    onClick = onClick,
                )
        )
        .then(if (compact) Modifier.wrapContentSize() else Modifier)
        .onSizeChanged { surface = it }
        .graphicsLayer {
            scaleX = if (reduced) 1f else scale
            scaleY = scaleX
            alpha = if (enabled) 1f else .42f
        }
        .clip(shape)
        .then(if (enabled && keyboard) Modifier.border(2.dp, ink, shape) else Modifier)
        .drawWithContent {
            drawContent()
            if (enabled && hover && !pressed) drawRect(ink, alpha = .055f)
        }
        .indication(waves, ripple(bounded = true, color = ink))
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
    Row(
        Modifier.press(enabled, Curve.large, ink = ink, compact = true, onClick = onClick)
            .background(if (solid) colors.primary else colors.surfaceVariant)
            .padding(horizontal = Gap.l, vertical = Gap.s),
        horizontalArrangement = Arrangement.spacedBy(Gap.s),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) Symbol(icon, ink, 18.dp)
        Ink(text, style = Type.label, color = ink.copy(alpha = labelAlpha))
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
    val ink = if (solid) colors.onPrimary else colors.onSurface
    Box(
        Modifier.semantics { contentDescription = description }
            .press(enabled, Curve.large, ink = ink, compact = true, onClick = onClick)
            .size(38.dp)
            .background(if (solid) colors.primary else colors.surfaceVariant),
        contentAlignment = Alignment.Center,
    ) {
        Symbol(glyph, ink)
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
    val target =
        if (onClick != null) Modifier.press(shape = Curve.small, compact = true, onClick = onClick)
        else Modifier.heightIn(min = targetSize).wrapContentSize().clip(Curve.small)
    Row(
        target
            .animateContentSize(Motion.settle())
            .background(colors.surfaceVariant)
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
    horizontalPadding: Dp = 0.dp,
    onChange: (String) -> Unit,
) {
    BasicTextField(
        value,
        onChange,
        modifier.feedback(enabled, Curve.small, colors.onSurface).semantics {
            contentDescription = hint
        },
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
            Box(
                Modifier.padding(horizontal = horizontalPadding),
                contentAlignment = Alignment.CenterStart,
            ) {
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
