package dev.akaito.ui

import android.content.res.AssetManager
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.*
import androidx.compose.ui.unit.dp
import dev.akaito.colors
import kotlin.math.hypot
import kotlin.math.min
import kotlin.math.sin
import kotlin.math.sqrt
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

// The logo, written once by a pen when the sign-in screen opens. For every
// stroke, wordmark.json holds the line the pen follows and how far the ink has
// come on each frame. The web and desktop apps paint the same file.

@Serializable
internal class LogoData(
    /** How long the whole takes. */
    val seconds: Float,
    val fps: Int,
    val frames: Int,
    val box: List<Float>,
    val strokes: List<StrokeData>,
    val thread: StrokeData,
    val dot: DotData,
    val finish: FinishData,
    val art: ArtData,
)

@Serializable
internal class StrokeData(
    val start: Int,
    val path: List<List<Int>>,
    val ends: List<List<Int>>,
    val fills: List<FillData> = emptyList(),
    val wave: List<Float> = emptyList(),
)

@Serializable internal class FillData(val start: Int, val points: List<List<Float>>)

@Serializable
internal class DotData(
    val start: Int,
    val center: List<Float>,
    val scale: List<Float>,
    val path: String,
)

@Serializable internal class FinishData(val start: Int, val mix: List<Float>)

@Serializable internal class ArtData(val ink: String, val thread: String)

private class Line(
    val x: FloatArray,
    val y: FloatArray,
    /** How far the ink reaches to either side of the line. */
    val right: FloatArray,
    val left: FloatArray,
) {
    /** Distance from the start of the line. */
    val at = FloatArray(x.size)

    /** Unit vector to the right of the line. */
    val nx = FloatArray(x.size)
    val ny = FloatArray(x.size)

    val length
        get() = at.last()

    init {
        for (i in x.indices) {
            if (i > 0) at[i] = at[i - 1] + hypot(x[i] - x[i - 1], y[i] - y[i - 1])
            val a = maxOf(0, i - 2)
            val b = minOf(x.lastIndex, i + 2)
            val length = hypot(x[b] - x[a], y[b] - y[a]).coerceAtLeast(1e-6f)
            nx[i] = (y[a] - y[b]) / length
            ny[i] = (x[b] - x[a]) / length
        }
    }
}

/** Lengths are stored as differences, in twentieths. */
private fun lengths(steps: List<Int>): FloatArray {
    var value = 0
    return FloatArray(steps.size) {
        value += steps[it]
        value / 20f
    }
}

private fun mix(a: Float, b: Float, u: Float) = a + (b - a) * u

/** A table's value at a frame that may lie between two entries. */
private fun FloatArray.sample(frame: Float): Float {
    val i = frame.toInt().coerceIn(0, lastIndex)
    return mix(this[i], this[min(i + 1, lastIndex)], (frame - i).coerceIn(0f, 1f))
}

/** Half the width of a round nib, at a distance from its end. */
private fun nib(distance: Float, length: Float): Float {
    if (distance >= length) return 1f
    if (distance <= 0f) return 0f
    val u = distance / length
    return sqrt(u * (2 - u))
}

private class Stroke(source: StrokeData) {
    val start = source.start
    val line = source.path.map(::lengths).let { (x, y, right, left) -> Line(x, y, right, left) }
    val ends = source.ends.map(::lengths)
    val fills = source.fills.map { it.start to polygon(it.points.map { (x, y) -> Offset(x, y) }) }
    val wave = source.wave.toFloatArray()
    private var written: Path? = null

    /** The outline of the ink, kept once the pen has moved on. */
    fun ink(since: Float): Path =
        written ?: outline(line, since).also { if (since >= ends[0].lastIndex) written = it }

    fun outline(line: Line, since: Float): Path {
        val (tail, tip, tailNib, tipNib) = ends.map { it.sample(since) }
        val from = tail.coerceAtLeast(0f)
        val to = min(tip, line.length)
        if (to - from < .05f) return Path()

        // The nibs curve faster than the line's own points can follow.
        val end = min(4f, (to - from) / 2)
        val near = List(9) { end * (it / 8f) * (it / 8f) }
        val inner = if (tail > 0) from + end else from
        val stops =
            (if (tail > 0) near.map { from + it } else listOf(from)) +
                line.at.filter { it > inner && it < to - end } +
                near.map { to - it }.asReversed()

        var i = 0
        val right = ArrayList<Offset>(stops.size)
        val left = ArrayList<Offset>(stops.size)
        for (stop in stops) {
            while (i < line.at.size - 2 && line.at[i + 1] < stop) i++
            val u = ((stop - line.at[i]) / (line.at[i + 1] - line.at[i])).coerceIn(0f, 1f)
            fun between(table: FloatArray) = mix(table[i], table[i + 1], u)
            val width = nib(tip - stop, tipNib) * nib(stop - tail, tailNib)
            val pen = Offset(between(line.x), between(line.y))
            val across = Offset(between(line.nx), between(line.ny))
            fun edge(points: MutableList<Offset>, reach: Float) {
                val point = pen + across * reach
                val last = points.lastOrNull()
                // Inside a tight bend the edge would fold back. Hold it there
                // until the pen has moved past.
                val folds =
                    last != null && (point.x - last.x) * across.y < (point.y - last.y) * across.x
                points += if (folds) last else point
            }
            edge(right, between(line.right) * width)
            edge(left, -between(line.left) * width)
        }
        return polygon(right + left.asReversed())
    }
}

private fun polygon(points: List<Offset>) =
    Path().apply {
        points.forEachIndexed { i, (x, y) -> if (i == 0) moveTo(x, y) else lineTo(x, y) }
        close()
    }

private fun drawn(path: String) =
    PathParser().parsePathString(path).toPath().apply { fillType = PathFillType.EvenOdd }

internal class Logo(data: LogoData) {
    private val fps = data.fps
    private val strokes = data.strokes.map(::Stroke)
    private val thread = Stroke(data.thread)
    private val dotStart = data.dot.start
    private val dotCenter = data.dot.center.let { (x, y) -> Offset(x, y) }
    private val dotScale = data.dot.scale.toFloatArray()
    private val dot = drawn(data.dot.path)
    private val finishStart = data.finish.start
    private val finish = data.finish.mix.toFloatArray()
    private val ink = drawn(data.art.ink)
    private val bar = drawn(data.art.thread)
    val frames = data.frames.toFloat()
    val seconds = data.seconds
    val perNano = frames / seconds / 1e9f
    val box = data.box.let { (x, y, width, height) -> Rect(Offset(x, y), Size(width, height)) }

    /** The red crossbar is pulled across like a thread and comes to rest late. */
    private fun pulled(since: Float): Path {
        val line = thread.line
        val wave = thread.wave.sample(since)
        val offset =
            FloatArray(line.at.size) {
                val u = line.at[it] / line.length
                wave * u * sin(5.2f * u - 3.4f * (since + 1) / fps)
            }
        val moved =
            Line(
                FloatArray(offset.size) { line.x[it] + line.nx[it] * offset[it] },
                FloatArray(offset.size) { line.y[it] + line.ny[it] * offset[it] },
                line.right,
                line.left,
            )
        return thread.outline(moved, since)
    }

    private fun DrawScope.written(frame: Float, color: Color, red: Color) {
        for (stroke in strokes) {
            if (frame < stroke.start) continue
            drawPath(stroke.ink(frame - stroke.start), color)
            // Corners of the drawn logo that no nib can reach.
            for ((start, fill) in stroke.fills) if (frame >= start) drawPath(fill, color)
        }
        if (frame >= dotStart)
            scale(dotScale.sample(frame - dotStart), dotCenter) { drawPath(dot, color) }
        if (frame >= thread.start) drawPath(pulled(frame - thread.start), red)
    }

    private fun DrawScope.finished(color: Color, red: Color) {
        drawPath(ink, color)
        drawPath(bar, red)
    }

    private fun DrawScope.layer(alpha: Float, mode: BlendMode, draw: DrawScope.() -> Unit) {
        val paint = Paint()
        paint.alpha = alpha
        paint.blendMode = mode
        drawContext.canvas.saveLayer(box, paint)
        draw()
        drawContext.canvas.restore()
    }

    fun DrawScope.draw(frame: Float, color: Color, red: Color) {
        val fit = size.width / box.width
        withTransform({
            scale(fit, fit, Offset.Zero)
            translate(-box.left, -box.top)
        }) {
            when {
                frame >= frames -> finished(color, red)
                frame < finishStart -> written(frame, color, red)
                // End on the drawn logo itself. The two add up, so that the ink
                // doesn't get lighter or heavier in between.
                else ->
                    layer(1f, BlendMode.SrcOver) {
                        val settled = finish.sample(frame - finishStart)
                        layer(1 - settled, BlendMode.SrcOver) { written(frame, color, red) }
                        layer(settled, BlendMode.Plus) { finished(color, red) }
                    }
            }
        }
    }

    companion object {
        private val json = Json { ignoreUnknownKeys = true }

        fun load(assets: AssetManager) =
            Logo(
                json.decodeFromString(
                    assets.open("wordmark.json").bufferedReader().use { it.readText() }
                )
            )
    }
}

@Composable
fun Wordmark(modifier: Modifier = Modifier) {
    val assets = LocalContext.current.assets
    val logo = remember { Logo.load(assets) }
    val scope = rememberCoroutineScope()
    val reduced = scope.coroutineContext[MotionDurationScale]?.scaleFactor == 0f
    // Saved, so that turning the phone doesn't start the logo over.
    var frame by rememberSaveable { mutableFloatStateOf(0f) }
    LaunchedEffect(reduced) {
        if (reduced) frame = logo.frames
        val speed = coroutineContext[MotionDurationScale]
        var last = 0L
        while (frame < logo.frames) withFrameNanos { now ->
            // After a pause the pen goes on from where it was.
            if (last > 0)
                frame += min(now - last, 100_000_000L) * logo.perNano / (speed?.scaleFactor ?: 1f)
            last = now
        }
    }
    val ink = colors.onSurface
    val thread = logoThread(dark = colors.surface.luminance() < .5f)
    Canvas(
        modifier.width(240.dp).aspectRatio(logo.box.width / logo.box.height).semantics {
            contentDescription = "Akaito"
            role = Role.Image
        }
    ) {
        with(logo) { draw(if (reduced) frames else frame, ink, thread) }
    }
}
