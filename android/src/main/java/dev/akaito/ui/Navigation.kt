package dev.akaito.ui

import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.*
import dev.akaito.*
import kotlin.math.roundToInt

val barHeight = 72.dp

@Composable
fun Modifier.reserveBar(): Modifier {
    val ime = WindowInsets.ime
    val nav = WindowInsets.navigationBars
    return layout { measurable, constraints ->
        val extra = (ime.getBottom(this) - nav.getBottom(this)).coerceAtLeast(0)
        val reserve = (barHeight.roundToPx() - extra).coerceAtLeast(0)
        val child = measurable.measure(constraints.offset(vertical = -reserve))
        layout(child.width, constraints.constrainHeight(child.height + reserve)) {
            child.place(0, 0)
        }
    }
}

@Composable
fun BoxScope.FloatingBar(visible: Boolean, content: @Composable () -> Unit) {
    val ime = WindowInsets.ime
    val nav = WindowInsets.navigationBars
    Box(
        Modifier.align(Alignment.BottomCenter).layout { measurable, constraints ->
            val child = measurable.measure(constraints)
            val extra = (ime.getBottom(this) - nav.getBottom(this)).coerceAtLeast(0)
            layout(child.width, (child.height - extra).coerceAtLeast(0)) {
                if (extra < child.height) child.placeWithLayer(0, 0) { clip = extra > 0 }
            }
        }
    ) {
        // Keep the measured bar through a back gesture. Composing all four
        // tabs on the release frame used to stall the outgoing page.
        val hidden by
            animateFloatAsState(
                if (visible) 0f else 1f,
                Motion.travel(.0005f),
                label = "navigation",
            )
        Box(
            Modifier.graphicsLayer {
                    translationY = hidden * (size.height + nav.getBottom(this))
                    alpha = if (hidden >= 1f) 0f else 1f
                }
                .then(if (visible) Modifier else Modifier.clearAndSetSemantics {})
        ) {
            content()
        }
    }
}

@Composable
fun Count(count: Int, ink: Color = if (count > 0) colors.tertiary else muted) {
    AnimatedContent(
        count,
        transitionSpec = {
            val direction = if (targetState > initialState) 1 else -1
            (slideInVertically(Motion.settle()) { direction * it } togetherWith
                    slideOutVertically(Motion.settle()) { -direction * it })
                .using(SizeTransform { _, _ -> Motion.settle() })
        },
        label = "count",
    ) { value ->
        Ink(value.toString(), Modifier.padding(start = Gap.xs), Type.meta, ink)
    }
}

@Composable
fun BottomBar(
    screen: Screen,
    count: Int,
    expanded: Boolean,
    select: (Screen) -> Unit,
    toggle: () -> Unit,
) {
    val haptic = LocalHapticFeedback.current
    val index =
        when {
            expanded -> 3
            screen == Screen.Chat -> 0
            screen == Screen.Inbox -> 2
            else -> 1
        }
    val tabWidth = 64.dp
    val x by animateDpAsState(tabWidth * index, Motion.travel(), label = "tab")
    Box(
        Modifier.height(barHeight)
            .padding(bottom = Gap.s, top = Gap.s)
            .shadow(12.dp, Curve.large)
            .background(colors.surfaceContainerLow)
            .padding(horizontal = Gap.s, vertical = Gap.xs)
    ) {
        Box(
            Modifier.offset { IntOffset(x.roundToPx(), 0) }
                .width(tabWidth)
                .height(targetSize)
                .background(colors.primaryContainer, Curve.large)
                .testTag("selection")
        )
        Row(verticalAlignment = Alignment.CenterVertically) {
            @Composable
            fun Tab(glyph: Glyph, name: String, chosen: Boolean, click: () -> Unit) {
                Row(
                    Modifier.width(tabWidth)
                        .semantics {
                            contentDescription = name
                            selected = chosen
                        }
                        .press(
                            shape = Curve.large,
                            fullRow = true,
                            ink = if (chosen) colors.onSurface else muted,
                        ) {
                            if (!chosen)
                                haptic.performHapticFeedback(HapticFeedbackType.SegmentTick)
                            click()
                        }
                        .padding(horizontal = Gap.xs),
                    horizontalArrangement = Arrangement.Center,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Crossfade(glyph, animationSpec = Motion.settle(), label = "tab glyph") {
                        Symbol(it, if (chosen) colors.onSurface else muted)
                    }
                    if (glyph == Glyph.Inbox) Count(count)
                }
            }
            Tab(Glyph.Chat, t("Chat", "대화"), screen == Screen.Chat) { select(Screen.Chat) }
            Tab(Glyph.Issues, t("Issues", "이슈"), screen == Screen.Board || screen == Screen.All) {
                select(Screen.Board)
            }
            Tab(Glyph.Inbox, t("Needs you", "내 확인 필요"), screen == Screen.Inbox) {
                select(Screen.Inbox)
            }
            Tab(
                if (expanded) Glyph.Close else Glyph.Menu,
                if (expanded) t("Close", "닫기") else t("Open navigation", "탐색 열기"),
                expanded,
                toggle,
            )
        }
    }
}

@Composable
fun BoxScope.ExpandedMenu(
    expanded: Boolean,
    close: () -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) {
    val growth =
        animateFloatAsState(if (expanded) 1f else 0f, Motion.travel(.0005f), label = "menu")
    if (!expanded && growth.value <= 0f) return
    Box(
        Modifier.matchParentSize()
            .graphicsLayer { alpha = growth.value }
            .background(colors.surface.copy(alpha = .7f))
            .clickable(interactionSource = null, indication = null, onClick = close)
    )
    Column(
        Modifier.align(Alignment.BottomCenter)
            .padding(horizontal = Gap.l, vertical = Gap.s)
            .widthIn(max = 380.dp)
            .fillMaxWidth()
            .shadow(14.dp, Curve.large)
            .background(colors.surfaceContainerLow)
            .layout { measurable, constraints ->
                val child = measurable.measure(constraints)
                val w = 272.dp.roundToPx().coerceAtMost(child.width)
                val h = 56.dp.roundToPx().coerceAtMost(child.height)
                val fraction = growth.value.coerceIn(0f, 1f)
                val width = w + ((child.width - w) * fraction).roundToInt()
                val height = h + ((child.height - h) * fraction).roundToInt()
                layout(width, height) { child.place((width - child.width) / 2, 0) }
            }
            .padding(bottom = barHeight)
            .verticalScroll(rememberScrollState())
            .graphicsLayer { alpha = growth.value }
            .padding(vertical = Gap.l, horizontal = Gap.s),
        content = content,
    )
}
