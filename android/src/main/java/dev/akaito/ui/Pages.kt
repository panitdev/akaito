package dev.akaito.ui

import androidx.activity.BackEventCompat
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.animation.core.*
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.*
import androidx.compose.ui.platform.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.*
import dev.akaito.*
import kotlin.math.roundToInt
import kotlinx.coroutines.*

private class Slide(route: Route) {
    var left by mutableStateOf(route)
    var right by mutableStateOf<Route?>(null)
    val position = Animatable(0f, visibilityThreshold = .0005f)
    var spring: Job? = null
    var speed = 0f
    var dragging by mutableStateOf(false)
    var width = 1
    val anchors = mutableStateMapOf<Pair<Route, String>, Rect>()
    val moving by derivedStateOf { dragging || position.value != 0f && position.value != 1f }

    var target = 0f

    fun settle(scope: CoroutineScope, to: Float) {
        if (target == to && spring?.isActive == true) return
        target = to
        spring?.cancel()
        spring =
            scope.launch(start = CoroutineStart.UNDISPATCHED) {
                position.animateTo(to, Motion.travel(), initialVelocity = speed) {
                    speed = velocity
                }
                speed = 0f
            }
    }
}

private val LocalSlide = staticCompositionLocalOf<Slide?> { null }
private val LocalPage = staticCompositionLocalOf<Route?> { null }
private val LocalOrigin = staticCompositionLocalOf<MutableState<LayoutCoordinates?>?> { null }

@Composable
fun IssueTitle(id: String, title: String, large: Boolean) {
    val slide = LocalSlide.current
    val route = LocalPage.current
    val origin = LocalOrigin.current
    var modifier: Modifier = Modifier
    if (slide != null && route != null && origin != null) {
        val key = route to id
        DisposableEffect(key) { onDispose { slide.anchors.remove(key) } }
        modifier =
            modifier.onGloballyPositioned { node ->
                val page = origin.value
                if (page != null && page.isAttached) {
                    slide.anchors[key] =
                        Rect(page.localPositionOf(node, Offset.Zero), node.size.toSize())
                }
            }
        val active = slide.right?.issue == id
        val shared =
            active &&
                slide.moving &&
                slide.anchors.containsKey(slide.left to id) &&
                slide.anchors.containsKey((slide.right ?: route) to id)
        if (shared || (!slide.moving && (route == slide.right) != (slide.position.value == 1f)))
            modifier = modifier.graphicsLayer { alpha = 0f }.clearAndSetSemantics {}
    }
    Ink(
        title,
        modifier,
        if (large) Type.title else Type.body,
        maxLines = if (large) Int.MAX_VALUE else 2,
    )
}

@Composable
private fun FlyingTitle(slide: Slide, title: String) {
    val right = slide.right ?: return
    val id = right.issue ?: return
    if (!slide.moving) return
    val a = slide.anchors[slide.left to id] ?: return
    val b = slide.anchors[right to id] ?: return
    val p = slide.position.value.coerceIn(0f, 1f)
    val rect = androidx.compose.ui.geometry.lerp(a, b, p)
    val density = LocalDensity.current
    Ink(
        title,
        Modifier.offset { IntOffset(rect.left.roundToInt(), rect.top.roundToInt()) }
            .width(with(density) { rect.width.toDp() })
            .height(with(density) { rect.height.toDp() })
            .clipToBounds()
            .wrapContentHeight(Alignment.Top, unbounded = true),
        androidx.compose.ui.text.lerp(Type.body, Type.title, p),
    )
}

@Composable
fun Pages(
    route: Route,
    previous: Route?,
    back: () -> Unit,
    title: (String) -> String?,
    content: @Composable (Route, Boolean) -> Unit,
) {
    val slide = remember { Slide(route) }
    val scope = rememberCoroutineScope()
    val reduced = scope.coroutineContext[MotionDurationScale]?.scaleFactor == 0f
    fun prepare(target: Route, reverse: Boolean) {
        if (target == slide.left || target == slide.right) return
        slide.spring?.cancel()
        val from = if (slide.position.value > .5f) slide.right ?: slide.left else slide.left
        if (reverse) {
            slide.left = target
            slide.right = from
        } else {
            slide.left = from
            slide.right = target
        }
        slide.speed = 0f
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            slide.position.snapTo(if (reverse) 1f else 0f)
        }
    }
    SideEffect {
        if (!slide.dragging) {
            prepare(route, route.screen.ordinal < slide.left.screen.ordinal)
            val end = if (route == slide.right) 1f else 0f
            if (
                slide.target != end || slide.spring?.isActive != true && slide.position.value != end
            )
                slide.settle(scope, end)
        }
    }
    PredictiveBackHandler(enabled = previous != null) { events ->
        val tracker = VelocityTracker()
        var start = 0f
        var sign = 1f
        var time = 0L
        try {
            events.collect { event ->
                if (!reduced && previous != null) {
                    if (!slide.dragging) {
                        prepare(previous, true)
                        slide.spring?.cancel()
                        start = slide.position.value
                        sign = if (route == slide.right) -1f else 1f
                        slide.dragging = true
                    }
                    val distance =
                        if (event.swipeEdge == BackEventCompat.EDGE_RIGHT)
                            slide.width - event.touchX
                        else event.touchX
                    val value = (start + sign * distance / slide.width).coerceIn(0f, 1f)
                    slide.position.snapTo(value)
                    time = event.frameTimeMillis.takeIf { it > 0 } ?: (time + 16)
                    tracker.addPosition(time, Offset(value * slide.width, 0f))
                    slide.speed = tracker.calculateVelocity().x / slide.width
                }
            }
            if (slide.dragging) slide.settle(scope, if (route == slide.right) 0f else 1f)
            slide.dragging = false
            back()
        } catch (cancel: CancellationException) {
            slide.dragging = false
            slide.settle(scope, if (route == slide.right) 1f else 0f)
            throw cancel
        }
    }
    Box(Modifier.fillMaxSize().onSizeChanged { slide.width = it.width.coerceAtLeast(1) }) {
        CompositionLocalProvider(LocalSlide provides slide) {
            for (target in listOfNotNull(slide.left, slide.right)) key(target) {
                val right = target == slide.right
                val origin = remember { mutableStateOf<LayoutCoordinates?>(null) }
                val visible by
                    remember(right) {
                        derivedStateOf {
                            if (right) slide.position.value > 0f else slide.position.value < 1f
                        }
                    }
                val atStart by remember { derivedStateOf { slide.position.value == 0f } }
                val frozen =
                    !right &&
                        slide.right?.screen == Screen.Issue &&
                        (route != target || !atStart || slide.dragging)
                Box(
                    Modifier.fillMaxSize()
                        .then(if (!visible) Modifier.clearAndSetSemantics {} else Modifier)
                        .layout { measurable, constraints ->
                            val child = measurable.measure(constraints)
                            layout(child.width, child.height) {
                                // Place offscreen too so the first moving frame has both title
                                // bounds.
                                child.placeWithLayer(0, 0) {
                                    // The pair may switch after composition but before this draw.
                                    alpha =
                                        if (target == slide.left || target == slide.right) 1f
                                        else 0f
                                    translationX =
                                        ((if (target == slide.right) 1f else 0f) -
                                            slide.position.value) * size.width
                                }
                            }
                        }
                        .onGloballyPositioned { origin.value = it }
                ) {
                    CompositionLocalProvider(
                        LocalPage provides target,
                        LocalOrigin provides origin,
                    ) {
                        content(target, frozen)
                    }
                }
            }
            slide.right?.issue?.let(title)?.let { FlyingTitle(slide, it) }
        }
    }
}
