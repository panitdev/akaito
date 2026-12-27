package dev.akaito

import android.view.WindowManager.LayoutParams.FLAG_DIM_BEHIND
import androidx.activity.ComponentActivity
import androidx.compose.animation.core.TargetBasedAnimation
import androidx.compose.animation.core.VectorConverter
import androidx.compose.runtime.*
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.window.DialogWindowProvider
import dev.akaito.ui.*
import kotlin.math.abs
import org.junit.*
import org.junit.Assert.*
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@GraphicsMode(GraphicsMode.Mode.NATIVE)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w360dp-h760dp-mdpi")
class SheetMotionTest {
    @get:Rule val c = createAndroidComposeRule<ComponentActivity>()
    private lateinit var window: android.view.Window
    private var open by mutableStateOf(true)
    private var slop = 0f
    private var margin = 0f
    private var origin = 0f
    private var travel = 0f
    private val handle
        get() = c.onNodeWithText("Sheet")

    @Before
    fun show() {
        c.setContent {
            AkaitoTheme {
                Sheet(open, "Sheet", { open = false }) {
                    window = (LocalView.current.parent as DialogWindowProvider).window
                    slop = LocalViewConfiguration.current.touchSlop
                    margin = with(LocalDensity.current) { Gap.xxl.toPx() }
                    repeat(4) { Choice("Item $it", false) {} }
                }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        origin = handle.fetchSemanticsNode().boundsInRoot.top
        val pane = c.onNode(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, "Sheet"))
        travel = pane.fetchSemanticsNode().size.height + margin
    }

    private fun offset() = handle.fetchSemanticsNode().boundsInRoot.top - origin

    private fun frame() {
        c.mainClock.advanceTimeByFrame()
        c.waitForIdle()
    }

    private fun drag(step: Float) {
        handle.performTouchInput { down(center) }
        // A fresh performTouchInput batch picks up the clock advanced by frame().
        // No extra event delay: every MOVE is exactly 16 ms after the last one.
        frame()
        repeat(6) { i ->
            handle.performTouchInput { moveBy(Offset(0f, step), delayMillis = 0) }
            frame()
            val sent = (i + 1) * step
            assertEquals(
                "drag $sent, touch slop $slop",
                (sent - slop).coerceAtLeast(0f),
                offset(),
                1f,
            )
        }
    }

    // At a fixed time the displacement of a spring is linear in starting velocity.
    // Recover that velocity from the *displayed* position, including the acceleration
    // toward the target, which makes a one-frame finite difference unsuitable here.
    private fun release(speed: Float, target: Float) {
        val start = offset()
        handle.performTouchInput { up() }
        repeat(2) { index ->
            frame()
            val time = (index + 1) * 16_000_000L
            fun at(velocity: Float) =
                TargetBasedAnimation(
                        Motion.travel(),
                        Float.VectorConverter,
                        start,
                        target,
                        velocity,
                    )
                    .getValueFromNanos(time)
            val next = offset()
            val measured = 1000f * (next - at(0f)) / (at(1000f) - at(0f))
            println("sheet $time: velocity=$measured, expected $speed")
            assertEquals(
                "at $time ns, from $start to $next, target $target",
                speed,
                measured,
                abs(speed) * .1f,
            )
        }
    }

    @Test
    fun onlyTheSheetSpringMovesTheWindowContents() {
        // An Android window animation still travels with animator scale zero.
        assertEquals(0, window.attributes.windowAnimations)
        // A platform dim layer animates independently after the sheet is gone.
        assertEquals(0, window.attributes.flags and FLAG_DIM_BEHIND)
    }

    @Test
    fun settleWithVelocity() {
        drag(8f)
        release(500f, 0f)
        repeat(20) {
            frame()
            assertTrue(offset() >= -.02f * travel)
        }
        assertEquals(0f, offset(), .05f * travel)
        assertTrue(open)
    }

    @Test
    fun dismissWithVelocity() {
        drag(16f)
        release(1000f, travel)
        repeat(19) { frame() }
        assertTrue(!open || offset() >= .95f * travel)
        repeat(20) { frame() }
        assertFalse(open)
    }

    @Test
    fun catchDismissalWithoutAnotherSlop() {
        drag(24f)
        release(1500f, travel)
        val caught = offset()
        handle.performTouchInput { down(center) }
        repeat(4) {
            frame()
            assertEquals(caught, offset(), 1f)
        }
        repeat(6) { i ->
            handle.performTouchInput { moveBy(Offset(0f, -16f), delayMillis = 0) }
            frame()
            assertEquals(caught - (i + 1) * 16f, offset(), 1f)
        }
        release(-1000f, 0f)
        repeat(36) { frame() }
        assertTrue(open)
        assertEquals(0f, offset(), 1f)
    }
}
