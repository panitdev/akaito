package dev.akaito

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import androidx.activity.ComponentActivity
import androidx.compose.runtime.*
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import kotlinx.coroutines.MainScope
import org.junit.*
import org.junit.Assert.*
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@GraphicsMode(GraphicsMode.Mode.NATIVE)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w360dp-h760dp-mdpi")
class RowMotionTest {
    @get:Rule val c = createAndroidComposeRule<ComponentActivity>()
    private val actor = Actor("a", "coordinator", "Lee", "d")
    private val dept =
        Department("d", "Backend", actor, Repository("api", "machine", "desktop"), "fake", 0)
    private val room =
        Room(Api("https://example.com"), Workspace("w", "Studio", "owner"), "Mina", MainScope()) {
            error("logout")
        }

    @After fun close() = room.close()

    private fun frame() {
        c.mainClock.advanceTimeByFrame()
        c.waitForIdle()
    }

    private fun node(text: String) =
        c.onNodeWithText(text, useUnmergedTree = true, substring = true).fetchSemanticsNode()

    @Test
    fun movingIssueOccludesOtherInkInBothDirections() {
        val moving =
            Issue("i", "d", "Backend", 1, "Fix", "in_review", actor, actor, null, null, null)
        val behind =
            moving.copy(
                id = "j",
                number = 2,
                title = "Working on another issue here",
                status = "open",
            )
        val index = Index(listOf(dept), listOf(moving, behind), emptyList(), emptyList())
        room.index = index
        room.route = Route(Screen.Board, "d")
        c.setContent { AkaitoTheme { Board(room, room.route, dept) } }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val bitmap = Bitmap.createBitmap(360, 760, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        for (status in listOf("done", "in_review")) {
            val start = node(moving.title).boundsInRoot.top
            room.index = index.copy(issues = listOf(moving.copy(status = status), behind))
            var crossed = false
            repeat(32) {
                frame()
                val title = node(moving.title).boundsInRoot
                val other = node(behind.title).boundsInRoot
                if (title.overlaps(other)) crossed = true
                // Nothing belongs in the empty part of this short title's line.
                val ink =
                    c.runOnUiThread {
                        bitmap.eraseColor(Color.WHITE)
                        c.activity
                            .findViewById<android.view.View>(android.R.id.content)
                            .draw(canvas)
                        (title.top.toInt() + 2 until title.bottom.toInt() - 2).sumOf { y ->
                            (140 until 300).count { x -> Color.red(bitmap.getPixel(x, y)) < 200 }
                        }
                    }
                assertEquals("$status frame $it: $title crossing $other", 0, ink)
            }
            assertTrue("$status never crossed", crossed)
            val end = node(moving.title).boundsInRoot.top
            assertTrue(if (status == "done") end > start else end < start)
        }
        bitmap.recycle()
    }

    @Test
    fun approvalGlyphsKeepTheirNaturalHeight() {
        val request =
            Approval(
                "p",
                "r",
                "i",
                "d",
                "a",
                "command",
                "Review",
                System.currentTimeMillis() + 60000,
                null,
                null,
                null,
                null,
            )
        var pending by mutableStateOf(true)
        c.setContent { AkaitoTheme { ApprovalCard(room, request, pending) } }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        fun height(text: String): Float {
            val coords = node(text).layoutInfo.coordinates
            return coords.localToRoot(Offset(0f, coords.size.height.toFloat())).y -
                coords.localToRoot(Offset.Zero).y
        }
        val button = height("Allow once")
        pending = false
        repeat(9) {
            frame()
            assertEquals("Button at frame $it", button, height("Allow once"), .5f)
        }
        val incoming = height("Checking decision")
        repeat(30) { frame() }
        assertEquals(height("Checking decision"), incoming, .5f)
    }
}
