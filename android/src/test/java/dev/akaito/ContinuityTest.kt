package dev.akaito

import androidx.activity.ComponentActivity
import androidx.compose.animation.core.*
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import dev.akaito.ui.*
import kotlin.math.abs
import kotlin.math.roundToInt
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@GraphicsMode(GraphicsMode.Mode.NATIVE)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w360dp-h760dp-mdpi")
class ContinuityTest {
    @get:Rule val c = createAndroidComposeRule<ComponentActivity>()

    private fun frame() {
        c.mainClock.advanceTimeByFrame()
        c.waitForIdle()
    }

    // A fixed-time sample is affine in the initial velocity. Invert it using
    // the first two rendered frames after reversal, as for a gesture release.
    private fun reversal(
        spec: SpringSpec<Float>,
        from: Float,
        to: Float,
        turnMs: Long,
        positions: List<Float>,
        layout: (Float) -> Float = { it },
    ) {
        // Model in px at subpixel precision. The default threshold for a
        // Float spring is in the animated value's original units.
        val reference = SpringSpec<Float>(spec.dampingRatio, spec.stiffness, .0001f)
        fun trajectory(x: Float, target: Float, speed: Float) =
            TargetBasedAnimation(reference, Float.VectorConverter, x, target, speed)
        val outward = trajectory(from, to, 0f)
        val x = outward.getValueFromNanos(turnMs * 1_000_000)
        val speed = outward.getVelocityVectorFromNanos(turnMs * 1_000_000).value
        val back = trajectory(x, from, speed)
        val reset = trajectory(x, from, 0f)
        val tolerance = if (abs(to - from) > 100f) 1f else .01f
        positions.forEachIndexed { i, shown ->
            val t = i * 16_000_000L
            val continuous = back.getValueFromNanos(t)
            if (i == 1 || i == 2) {
                val rest = reset.getValueFromNanos(t)
                val measured = speed * (shown - rest) / (continuous - rest)
                println("reversal $from to $to at $t: speed $measured of $speed")
                assertEquals(speed, measured, abs(speed) * .10f)
            }
            assertEquals("reversal frame $i", layout(continuous), shown, tolerance)
            assertTrue((shown - from) / (to - from) in -.02f..1.02f)
        }
    }

    // mdpi makes 1 physical pixel = 1 dp. Observe the actual layout, using
    // a large travel distance so a 1 px rounding error cannot mimic a reset.
    private fun heightChange(receiptHeight: Int = 0, content: @Composable (Boolean) -> Unit) {
        var changed by mutableStateOf(false)
        c.setContent {
            AkaitoTheme {
                Column {
                    content(changed)
                    Spacer(Modifier.size(2.dp).testTag("edge"))
                }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        fun y() = c.onNodeWithTag("edge").fetchSemanticsNode().boundsInRoot.top
        val start = y()
        changed = true
        val outward =
            List(32) {
                frame()
                y()
            }
        val end = y()
        // Approval allocates three separate layout slots. Each rounds
        // its own height, so rounding their sum would be the wrong model.
        val countdown =
            if (receiptHeight > 0)
                c.onNodeWithText("Automatically denied in").fetchSemanticsNode().size.height
            else 0
        fun layout(y: Float): Float {
            if (receiptHeight == 0) return y
            val base = start - receiptHeight
            val controls = end - base - countdown
            val fraction = (y - start) / (end - start)
            return base +
                (countdown * fraction).roundToInt() +
                (controls * fraction).roundToInt() +
                (receiptHeight * (1 - fraction)).roundToInt()
        }
        val spring = TargetBasedAnimation(Motion.settle(), Float.VectorConverter, start, end)
        outward.forEachIndexed { i, shown ->
            val t = (i - 2).coerceAtLeast(0) * 16_000_000L
            assertEquals("outward frame $i", layout(spring.getValueFromNanos(t)), shown, 1f)
            assertTrue((shown - start) / (end - start) in -.02f..1.02f)
        }
        assertTrue(abs(end - start) > 100)
        changed = false
        repeat(32) { frame() }
        assertEquals(start, y(), 1f)
        changed = true
        val samples =
            List(36) { i ->
                if (i == 5) changed = false
                frame()
                y()
            }
        reversal(Motion.settle(), start, end, 48L, samples.drop(5), ::layout)
        assertEquals(start, y(), 1f)
    }

    @Test
    fun steps() = heightChange { open ->
        RunSteps("running", open, {}, {}) { Spacer(Modifier.height(288.dp)) }
    }

    @Test
    fun approval() =
        heightChange(receiptHeight = 344) { pending ->
            ApprovalPanel("Request", "hello", pending, 12, true, true, {}) {
                Spacer(Modifier.height(344.dp))
            }
        }

    @Test
    fun fieldError() = heightChange { problem ->
        FormError(if (problem) "Address\n".repeat(12) else null)
    }

    @Test
    fun pressed() {
        c.setContent {
            AkaitoTheme {
                Box(Modifier.fillMaxWidth().press {}) { Ink("Large", Modifier.fillMaxWidth()) }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val target = c.onNodeWithText("Large", useUnmergedTree = true)
        fun shift() = target.fetchSemanticsNode().boundsInRoot.left
        target.performTouchInput { down(center) }
        val samples =
            List(30) { i ->
                if (i == 4) target.performTouchInput { cancel(delayMillis = 0) }
                frame()
                shift()
            }
        val fullPress = 360f * .025f / 2
        reversal(Motion.press(), 0f, fullPress, 48L, samples.drop(4))
        assertEquals(0f, shift(), .01f)
    }
}
