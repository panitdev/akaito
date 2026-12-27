package dev.akaito.ui

import android.view.WindowManager.LayoutParams.FLAG_DIM_BEHIND
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.*
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.*
import dev.akaito.*
import kotlinx.coroutines.*

@Composable
fun Sheet(
    open: Boolean,
    title: String,
    close: () -> Unit,
    actions: (@Composable RowScope.() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    // Keep the dialog mounted while settling, including when a choice changes the page below it.
    var mounted by remember { mutableStateOf(false) }
    if (!open && !mounted) return
    val position = remember { Kinetic(1f) }
    var flight by remember { mutableStateOf<Job?>(null) }
    val scope = rememberCoroutineScope()
    val currentClose by rememberUpdatedState(close)
    var coordinates by remember { mutableStateOf<LayoutCoordinates?>(null) }
    var height by remember { mutableIntStateOf(1) }
    val margin = with(LocalDensity.current) { Gap.xxl.toPx() }
    val threshold = with(LocalDensity.current) { 640.dp.toPx() }
    fun settle(target: Float, done: () -> Unit = {}) {
        flight?.cancel()
        flight =
            scope.launch(start = CoroutineStart.UNDISPATCHED) {
                position.animateTo(target)
                done()
            }
    }
    LaunchedEffect(open) {
        mounted = true
        settle(if (open) 0f else 1f) { if (!open) mounted = false }
    }
    // Listen on the stationary parent. The local pointer on a translating sheet
    // can be unchanged between MOVEs even while the finger is travelling.
    val drag =
        Modifier.pointerInput(open, margin, threshold) {
            if (!open) return@pointerInput
            awaitEachGesture {
                val down = awaitFirstDown(false, PointerEventPass.Initial)
                if (coordinates?.boundsInRoot()?.contains(down.position) != true) {
                    if (waitForUpOrCancellation() != null) currentClose()
                    return@awaitEachGesture
                }
                val start = position.value.coerceIn(0f, 1f)
                val travel = height + margin
                val caught = position.running
                if (caught) {
                    down.consume()
                    flight?.cancel()
                    position.hold(start)
                }
                awaitPointerEvent(PointerEventPass.Main)
                val tracker = VelocityTracker()
                tracker.addPosition(down.uptimeMillis, down.position)
                var last = down
                var slop = 0f
                fun move(change: PointerInputChange) {
                    change.consume()
                    tracker.addPosition(change.uptimeMillis, change.position)
                    last = change
                    val distance = change.position.y - down.position.y - slop
                    position.hold((start + distance / travel).coerceIn(0f, 1f))
                }
                if (!caught) {
                    val first =
                        awaitVerticalTouchSlopOrCancellation(down.id) { change, over ->
                            slop = change.position.y - down.position.y - over
                            change.consume()
                        } ?: return@awaitEachGesture
                    move(first)
                }
                var speed = 0f
                var released = false
                while (true) {
                    val change =
                        awaitPointerEvent().changes.firstOrNull { it.id == down.id } ?: break
                    if (change.isConsumed) break
                    if (!change.pressed) {
                        released = true
                        change.consume()
                        if (change.uptimeMillis - last.uptimeMillis <= 40L) {
                            // A quick catch can have just one MOVE, too few for a quadratic fit.
                            val dt = last.uptimeMillis - down.uptimeMillis
                            speed =
                                if (last.previousUptimeMillis == down.uptimeMillis && dt > 0)
                                    (last.position.y - down.position.y) * 1000f / dt
                                else tracker.calculateVelocity().y
                        }
                        break
                    }
                    move(change)
                }
                // A user pulling a caught sheet back up needn't cross the threshold twice.
                val dismiss =
                    released &&
                        (speed > threshold ||
                            position.value > .35f && position.value >= start && speed > -threshold)
                position.hold(position.value, speed / travel)
                settle(if (dismiss) 1f else 0f) { if (dismiss) currentClose() }
            }
        }
    val configuration = LocalConfiguration.current
    Dialog(
        close,
        DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val window = (LocalView.current.parent as? DialogWindowProvider)?.window
        SideEffect {
            // The default Dialog zoom compounds the spring and runs even
            // when the user disables animator duration.
            window?.setWindowAnimations(0)
            window?.clearFlags(FLAG_DIM_BEHIND)
        }
        CompositionLocalProvider(LocalConfiguration provides configuration) {
            val scrim = colors.scrim
            Box(
                Modifier.fillMaxSize()
                    .drawBehind { drawRect(scrim, alpha = .24f * (1f - position.value)) }
                    .then(drag),
                contentAlignment = Alignment.BottomCenter,
            ) {
                Column(
                    Modifier.safeDrawingPadding()
                        .padding(Gap.m)
                        .widthIn(max = 520.dp)
                        .fillMaxWidth()
                        .onSizeChanged { height = it.height.coerceAtLeast(1) }
                        .graphicsLayer {
                            translationY = position.value.coerceIn(0f, 1f) * (height + margin)
                            alpha = (1f - position.value).coerceIn(0f, 1f)
                        }
                        .clip(Curve.large)
                        .background(colors.surfaceContainerHigh)
                        .semantics {
                            paneTitle = title
                            dismiss {
                                close()
                                true
                            }
                        }
                        .onGloballyPositioned { coordinates = it }
                ) {
                    Box(
                        Modifier.align(Alignment.CenterHorizontally)
                            .padding(top = Gap.m)
                            .size(32.dp, Gap.xs)
                            .background(colors.outlineVariant, Curve.large)
                    )
                    if (actions == null)
                        TopBar(title) { Tool(Glyph.Close, t("Close", "닫기"), onClick = close) }
                    else TopBar(title, close = close, compact = true, actions = actions)
                    Column(
                        Modifier.fillMaxWidth()
                            .verticalScroll(rememberScrollState())
                            .padding(start = Gap.m, end = Gap.m, bottom = Gap.l),
                        content = content,
                    )
                }
            }
        }
    }
}
