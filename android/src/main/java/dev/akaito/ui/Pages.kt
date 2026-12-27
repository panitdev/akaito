package dev.akaito.ui

import android.os.SystemClock
import androidx.activity.BackEventCompat
import androidx.activity.compose.PredictiveBackHandler
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.layout.*
import androidx.compose.ui.platform.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.*
import dev.akaito.*
import kotlin.math.roundToInt
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first

private class Slide(route: Route) {
    var left by mutableStateOf(route)
    var right by mutableStateOf<Route?>(null)
    val position = Kinetic(0f)
    var spring: Job? = null
    var dragging by mutableStateOf(false)
    var width = 1
    val anchors = mutableStateMapOf<Pair<Route, String>, Rect>()
    val moving by derivedStateOf { dragging || position.value != 0f && position.value != 1f }

    var target = 0f

    fun settle(scope: CoroutineScope, to: Float) {
        if (target == to && spring?.isActive == true) return
        target = to
        spring?.cancel()
        spring = scope.launch(start = CoroutineStart.UNDISPATCHED) { position.animateTo(to) }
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
    var modifier: Modifier = Modifier.fillMaxWidth()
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
    val style = androidx.compose.ui.text.lerp(Type.body, Type.title, p)
    val paper = colors.surface
    Ink(
        title,
        Modifier.offset { IntOffset(rect.left.roundToInt(), rect.top.roundToInt()) }
            .width(with(density) { rect.width.toDp() })
            .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
            .drawWithContent {
                drawRect(paper)
                drawContent()
                // A row has at most two lines. Reveal the rest as whole lines
                // once the metadata underneath has moved out of the way.
                val bound = 2 * style.lineHeight.toPx()
                if (size.height > bound) {
                    drawRect(
                        Color.Black,
                        Offset(0f, bound),
                        Size(size.width, size.height - bound),
                        alpha = ((p - .45f) / .55f).coerceIn(0f, 1f),
                        blendMode = BlendMode.DstIn,
                    )
                }
            },
        style,
    )
}

@Composable
fun Pages(
    route: Route,
    previous: Route?,
    back: () -> Unit,
    title: (String) -> String?,
    preview: (String) -> Route? = { null },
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
        slide.position.hold(if (reverse) 1f else 0f)
    }
    val needsLayout = route.screen == Screen.Issue && route != slide.right && route != slide.left
    SideEffect {
        if (!slide.dragging) {
            prepare(route, route.screen.ordinal < slide.left.screen.ordinal)
            // For an unmeasured issue the new page pair must first supply the
            // destination bounds. Its own composition starts the spring.
            if (needsLayout && !reduced) return@SideEffect
            val end = if (route == slide.right) 1f else 0f
            if (
                slide.target != end || slide.spring?.isActive != true && slide.position.value != end
            )
                slide.settle(scope, end)
        }
    }
    // Measure one visible row's issue shell at rest. This never requests detail
    // or changes navigation history. Any other row can still open immediately.
    LaunchedEffect(route) {
        if (route.screen == Screen.Chat || route.screen == Screen.Issue) return@LaunchedEffect
        val id =
            snapshotFlow {
                    if (slide.moving || slide.position.running) null
                    else
                        slide.anchors
                            .filterKeys { it.first == route }
                            .minByOrNull { it.value.top }
                            ?.key
                            ?.second
                }
                .first { it != null } ?: return@LaunchedEffect
        val next = preview(id) ?: return@LaunchedEffect
        if (!slide.moving && slide.right?.issue == null) {
            prepare(next, false)
            slide.target = 0f
        }
    }
    PredictiveBackHandler(enabled = previous != null) { events ->
        val samples = ArrayDeque<Pair<Long, Float>>()
        var start = 0f
        var sign = 1f
        var lastMove = 0L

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
                    val time = event.frameTimeMillis.takeIf { it > 0 } ?: SystemClock.uptimeMillis()
                    // Android may repeat the final position before commit. Do not
                    // add a fictitious braking sample to a moving finger.
                    if (lastMove == 0L || value != slide.position.value) {
                        // The platform can coalesce progress callbacks more than
                        // 40 ms apart. Fit the last few distinct samples in event time.
                        while (samples.isNotEmpty() && time - samples.first().first > 100L) samples
                            .removeFirst()
                        val (then, from) = samples.firstOrNull() ?: (time to value)
                        val speed =
                            if (time > then) (value - from) * 1000f / (time - then)
                            else slide.position.velocity
                        if (time > lastMove) samples.addLast(time to value)
                        slide.position.hold(value, speed)
                        lastMove = time
                    } else if (time - lastMove > 100L) {
                        slide.position.hold(value)
                    }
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
