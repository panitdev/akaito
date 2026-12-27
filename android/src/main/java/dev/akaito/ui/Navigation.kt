package dev.akaito.ui

import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.*
import androidx.compose.animation.core.*
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.*
import dev.akaito.*
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
fun Pages(route: Route, previous: Route?, back: () -> Unit, content: @Composable (Route) -> Unit) {
    val state = remember { SeekableTransitionState(route) }
    val transition = rememberTransition(state, label = "navigation")
    val scope = rememberCoroutineScope()
    LaunchedEffect(route) { state.animateTo(route) }
    PredictiveBackHandler(enabled = previous != null) { events ->
        try {
            events.collect { event ->
                if (
                    previous != null &&
                        kotlin.coroutines.coroutineContext[MotionDurationScale]?.scaleFactor != 0f
                )
                    state.seekTo(event.progress, previous)
            }
            back()
        } catch (cancel: CancellationException) {
            scope.launch { state.animateTo(route) }
            throw cancel
        }
    }
    transition.AnimatedContent(
        modifier = Modifier.fillMaxSize(),
        transitionSpec = {
            val direction = if (targetState.screen.ordinal < initialState.screen.ordinal) -1 else 1
            slideInHorizontally(Motion.travel()) { it * direction } togetherWith
                slideOutHorizontally(Motion.travel()) { -it * direction }
        },
    ) { target ->
        content(target)
    }
}

val barHeight = 72.dp

@Composable
fun BoxScope.FloatingBar(visible: Boolean, content: @Composable () -> Unit) {
    AnimatedVisibility(
        visible,
        Modifier.align(Alignment.BottomCenter),
        enter = slideInVertically(Motion.travel()) { it } + fadeIn(Motion.settle()),
        exit = slideOutVertically(Motion.travel()) { it } + fadeOut(Motion.settle()),
    ) {
        content()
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
    Row(
        Modifier.height(barHeight)
            .padding(bottom = Gap.s, top = Gap.s)
            .shadow(12.dp, Curve.large)
            .background(colors.surfaceContainerLow)
            .padding(horizontal = Gap.s, vertical = Gap.xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        @Composable
        fun Tab(glyph: Glyph, name: String, chosen: Boolean, click: () -> Unit) {
            val tint =
                animateColorAsState(
                    if (chosen) colors.surfaceVariant
                    else androidx.compose.ui.graphics.Color.Transparent,
                    Motion.settle(),
                    label = "selection",
                )
            Row(
                Modifier.widthIn(min = 60.dp)
                    .semantics {
                        contentDescription = name
                        selected = chosen
                    }
                    .press(shape = Curve.large) {
                        if (!chosen) haptic.performHapticFeedback(HapticFeedbackType.SegmentTick)
                        click()
                    }
                    .background(tint.value)
                    .padding(horizontal = Gap.m),
                horizontalArrangement = Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Symbol(glyph, if (chosen) colors.onSurface else muted)
                if (glyph == Glyph.Inbox)
                    Ink(
                        count.toString(),
                        Modifier.padding(start = Gap.xs),
                        Type.meta,
                        if (count > 0) colors.tertiary else muted,
                    )
            }
        }
        Tab(Glyph.Chat, t("Chat", "대화"), screen == Screen.Chat) { select(Screen.Chat) }
        Tab(Glyph.Issues, t("Issues", "이슈"), screen == Screen.Board || screen == Screen.All) {
            select(Screen.Board)
        }
        Tab(Glyph.Inbox, t("Needs you", "내 확인 필요"), screen == Screen.Inbox) { select(Screen.Inbox) }
        Tab(
            if (expanded) Glyph.Close else Glyph.Menu,
            if (expanded) t("Close", "닫기") else t("Open navigation", "탐색 열기"),
            expanded,
            toggle,
        )
    }
}

@Composable
fun BoxScope.ExpandedMenu(
    expanded: Boolean,
    close: () -> Unit,
    content: @Composable ColumnScope.() -> Unit,
) {
    AnimatedVisibility(
        expanded,
        Modifier.align(Alignment.BottomCenter),
        enter =
            fadeIn(Motion.settle()) +
                expandVertically(Motion.travel(), expandFrom = Alignment.Bottom),
        exit =
            fadeOut(Motion.settle()) +
                shrinkVertically(Motion.travel(), shrinkTowards = Alignment.Bottom),
    ) {
        Box(Modifier.fillMaxSize()) {
            Box(
                Modifier.matchParentSize()
                    .background(colors.surface.copy(alpha = .7f))
                    .clickable(interactionSource = null, indication = null, onClick = close)
            )
            Column(
                Modifier.align(Alignment.BottomCenter)
                    .padding(bottom = barHeight)
                    .padding(horizontal = Gap.l, vertical = Gap.s)
                    .widthIn(max = 380.dp)
                    .fillMaxWidth()
                    .shadow(14.dp, Curve.large)
                    .background(colors.surfaceContainerLow)
                    .verticalScroll(rememberScrollState())
                    .padding(Gap.l),
                content = content,
            )
        }
    }
}
