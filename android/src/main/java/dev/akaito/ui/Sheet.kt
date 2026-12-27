package dev.akaito.ui

import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.gestures.*
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.*
import dev.akaito.*
import kotlinx.coroutines.launch

@Composable
fun Sheet(
    open: Boolean,
    title: String,
    close: () -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) {
    // Keep the dialog mounted while settling, including when a choice changes the page below it.
    var mounted by remember { mutableStateOf(false) }
    if (!open && !mounted) return
    val position = remember { Animatable(1f) }
    val scope = rememberCoroutineScope()
    var height by remember { mutableIntStateOf(1) }
    val margin = with(LocalDensity.current) { Gap.xxl.toPx() }
    val threshold = with(LocalDensity.current) { 640.dp.toPx() }
    LaunchedEffect(open) {
        mounted = true
        if (open || position.value < 1f) position.animateTo(if (open) 0f else 1f, Motion.travel())
        if (!open) mounted = false
    }
    val configuration = LocalConfiguration.current
    Dialog(
        close,
        DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false),
    ) {
        val window = (LocalView.current.parent as? DialogWindowProvider)?.window
        SideEffect { window?.setDimAmount(.24f) }
        CompositionLocalProvider(LocalConfiguration provides configuration) {
            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.BottomCenter) {
                Box(
                    Modifier.matchParentSize()
                        .clickable(interactionSource = null, indication = null, onClick = close)
                        .clearAndSetSemantics {}
                )
                Column(
                    Modifier.safeDrawingPadding()
                        .padding(Gap.m)
                        .widthIn(max = 520.dp)
                        .fillMaxWidth()
                        .onSizeChanged { height = it.height.coerceAtLeast(1) }
                        .graphicsLayer {
                            translationY = position.value * (height + margin)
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
                        .draggable(
                            rememberDraggableState { delta ->
                                scope.launch {
                                    position.snapTo(
                                        (position.value + delta / (height + margin)).coerceIn(
                                            0f,
                                            1f,
                                        )
                                    )
                                }
                            },
                            Orientation.Vertical,
                            enabled = open,
                            startDragImmediately = position.isRunning,
                            onDragStarted = { position.stop() },
                            onDragStopped = { speed ->
                                val dismiss =
                                    speed > threshold || position.value > .35f && speed > -threshold
                                scope.launch {
                                    position.animateTo(
                                        if (dismiss) 1f else 0f,
                                        Motion.travel(),
                                        speed / (height + margin),
                                    )
                                    if (dismiss) close()
                                }
                            },
                        )
                ) {
                    Box(
                        Modifier.align(Alignment.CenterHorizontally)
                            .padding(top = Gap.m)
                            .size(32.dp, Gap.xs)
                            .background(colors.outlineVariant, Curve.large)
                    )
                    TopBar(title) { Tool(Glyph.Close, t("Close", "닫기"), onClick = close) }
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
