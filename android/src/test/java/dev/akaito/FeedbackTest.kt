package dev.akaito

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Rect
import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import dev.akaito.ui.*
import java.io.File
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

// Android 12+ skips patterned ripples on a software Bitmap canvas.
// API 30 draws the same Compose indication with a native solid ripple.
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [30], qualifiers = "en-w320dp-h800dp-mdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class FeedbackTest {
    @get:Rule val c = createAndroidComposeRule<ComponentActivity>()

    private fun shot() =
        c.runOnUiThread {
            val view = c.activity.findViewById<android.view.View>(android.R.id.content)
            Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888).also {
                view.draw(Canvas(it))
            }
        }

    private fun advance(ms: Long) {
        c.mainClock.advanceTimeBy(ms)
        org.robolectric.shadows.ShadowLooper.idleMainLooper(
            ms,
            java.util.concurrent.TimeUnit.MILLISECONDS,
        )
        c.waitForIdle()
    }

    @Test
    fun shortTapClearsHoverAndStillRipples() {
        c.setContent {
            AkaitoTheme {
                Column(Modifier.fillMaxSize().background(colors.surface)) {
                    Choice("Workspace", false) {}
                }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val row = c.onNodeWithText("Workspace")
        fun sample() = shot().getPixel(180, 24)
        val rest = sample()
        row.performMouseInput { enter(center) }
        advance(32)
        val hover = sample()
        assertNotEquals(rest, hover)
        row.performTouchInput {
            down(center)
            advanceEventTime(1)
            up()
        }
        advance(16)
        val wave = sample()
        assertNotEquals(rest, wave)
        assertNotEquals(hover, wave)
        advance(640)
        assertEquals(rest, sample())
    }

    @Test fun light() = specimen(false)

    @Test fun dark() = specimen(true)

    private fun specimen(dark: Boolean) {
        lateinit var mode: InputModeManager
        val actor = Actor("me", "human", "Sam")
        c.setContent {
            AkaitoTheme(dark) {
                mode = LocalInputModeManager.current
                Column(Modifier.fillMaxSize().background(colors.surface).padding(Gap.s)) {
                    Row {
                        Action("Allow once", solid = true) {}
                        Action("Deny") {}
                        Tool(Glyph.Send, "Send", solid = true) {}
                        Tool(Glyph.Add, "Add") {}
                    }
                    Chip("In progress", status = "in_progress") {}
                    Choice("Workspace", false, icon = Glyph.Workspace) {}
                    Choice("Selected", true) {}
                    Row(Modifier.fillMaxWidth().press(fullRow = true) {}.padding(Gap.m)) {
                        Ink("Department")
                    }
                    IssueRow("Issue row", "open", "Sam", "#1") {}
                    ChatIssue(
                        Issue(
                            "i",
                            "d",
                            "Team",
                            2,
                            "Issue card",
                            "open",
                            actor,
                            actor,
                            null,
                            null,
                            null,
                        )
                    ) {}
                    RunSteps("open", false, {}, {}, {})
                    BottomBar(Screen.Chat, 2, false, {}, {})
                    FormInput("Text", "Name") {}
                    Field("Draft", "Message", Modifier.fillMaxWidth()) {}
                }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val idle = shot()
        val sheet = Bitmap.createBitmap(idle.width * 4, idle.height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(sheet)
        repeat(4) { canvas.drawBitmap(idle, idle.width * it.toFloat(), 0f, null) }
        val nodes = c.onAllNodes(hasClickAction() or hasSetTextAction())
        assertEquals(17, nodes.fetchSemanticsNodes().size)
        val errors = mutableListOf<String>()
        repeat(nodes.fetchSemanticsNodes().size) { i ->
            val node = nodes[i]
            val b = node.fetchSemanticsNode().boundsInRoot
            val box = Rect(b.left.toInt(), b.top.toInt(), b.right.toInt(), b.bottom.toInt())
            assertTrue("target $i $box", box.width() >= 48 && box.height() >= 48)
            fun record(column: Int): Rect {
                val image = shot()
                val dst = Rect(box).apply { offset(column * idle.width, 0) }
                canvas.drawBitmap(image, box, dst, null)
                val diff = Rect()
                for (y in box.top until box.bottom) for (x in box.left until box.right) if (
                    image.getPixel(x, y) != idle.getPixel(x, y)
                )
                    diff.union(x, y, x + 1, y + 1)
                image.recycle()
                return diff
            }
            node.performMouseInput { enter(center) }
            advance(48)
            val hover = record(1)
            node.performMouseInput { exit() }
            c.runOnUiThread { mode.requestInputMode(InputMode.Keyboard) }
            node.requestFocus()
            advance(64)
            val focus = record(2)
            node.performTouchInput { down(center) }
            advance(160)
            assertNotEquals(
                "ripple $i",
                idle.getPixel(box.centerX(), box.top + 10),
                shot().getPixel(box.centerX(), box.top + 10),
            )
            val press = record(3)
            node.performTouchInput { cancel() }
            advance(640)
            val expected = Rect(box)
            if (i in 0..4) {
                val fill = Rect()
                for (y in box.top until box.bottom) for (x in box.left until box.right) if (
                    idle.getPixel(x, y) != idle.getPixel(0, 0)
                )
                    fill.union(x, y, x + 1, y + 1)
                expected.set(fill)
            }
            if (
                hover != expected || focus != expected || press.isEmpty || !expected.contains(press)
            )
                errors += "$i target $box surface $expected hover $hover focus $focus press $press"
        }
        File("build/screens/controls-${if(dark) "dark" else "light"}.png")
            .apply { parentFile?.mkdirs() }
            .outputStream()
            .use { sheet.compress(Bitmap.CompressFormat.PNG, 100, it) }
        assertTrue(errors.joinToString("\n"), errors.isEmpty())
    }
}
