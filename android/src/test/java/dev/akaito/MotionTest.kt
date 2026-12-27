package dev.akaito

import androidx.activity.BackEventCompat
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.unit.*
import dev.akaito.ui.*
import kotlinx.coroutines.MainScope
import org.junit.*
import org.junit.Assert.*
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@org.robolectric.annotation.GraphicsMode(org.robolectric.annotation.GraphicsMode.Mode.NATIVE)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w360dp-h760dp-mdpi")
class MotionTest {
    @get:Rule val c = createAndroidComposeRule<ComponentActivity>()
    val actor = Actor("a", "coordinator", "Lee", "d")
    val dept = Department("d", "Backend", actor, Repository("api", "machine", "desktop"), "fake", 0)
    val room =
        Room(
            Api("https://example.com"),
            Workspace("studio", "Studio", "owner"),
            "Owner",
            MainScope(),
        ) {
            error("logout")
        }
    val issue =
        Issue("i", "d", "Backend", 1, "Test title", "in_review", actor, actor, null, null, null)
    val board = Route(Screen.Board, "d")
    val detail = Route(Screen.Issue, "d", "i")

    @After fun close() = room.close()

    private fun setup() {
        room.route = board
        room.index =
            Index(
                listOf(dept),
                listOf(issue, issue.copy(id = "j", title = "Other", status = "open")),
                emptyList(),
                emptyList(),
            )
        c.setContent { AkaitoTheme { WorkspaceScreen(room, {}, {}) } }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
    }

    private fun step(ms: Long = 16) {
        repeat(((ms + 15) / 16).toInt()) {
            c.mainClock.advanceTimeByFrame()
            c.waitForIdle()
        }
    }

    private fun bounds(s: String) =
        c.onNodeWithText(s, useUnmergedTree = true).fetchSemanticsNode().boundsInRoot

    private fun title() = bounds(issue.title)

    @Test
    fun sharedTitle() {
        setup()
        val start = title()
        c.runOnUiThread { room.navigate(detail) }
        step(80)
        val mid = title()
        step(224)
        val end = title()
        assertTrue(
            "title $start $mid $end",
            mid.left > end.left && mid.left < start.left && mid.top < start.top && mid.top > end.top,
        )
        step(500)
        c.runOnUiThread { room.back() }
        step(80)
        val returning = title()
        assertTrue(returning.left > end.left && returning.left < start.left)
        step(600)
        assertEquals(start, title())
    }

    @Test
    fun regroup() {
        setup()
        val before = title().top
        c.runOnUiThread { room.navigate(detail) }
        step(700)
        c.runOnUiThread {
            room.index =
                room.index!!.copy(
                    issues =
                        room.index!!.issues.map {
                            if (it.id == "i") it.copy(status = "done") else it
                        }
                )
        }
        step(700)
        c.runOnUiThread { room.back() }
        step(320)
        val first = title().top
        step(64)
        val second = title().top
        step(600)
        val end = title().top
        assertTrue(
            "$before $first $second $end",
            first >= before - 1 && second > first && second < end,
        )
        c.runOnUiThread {
            room.index = room.index!!.copy(issues = room.index!!.issues.map { it.copy() })
        }
        step(80)
        assertEquals(end, title().top, 1f)
    }

    @Test
    fun backTracksDistance() {
        setup()
        c.runOnUiThread { room.navigate(detail) }
        step(700)
        val dispatcher = c.activity.onBackPressedDispatcher
        fun event(x: Float) = BackEventCompat(x, 300f, x / 720, BackEventCompat.EDGE_LEFT)
        val header = "#1 · Backend"
        val start = bounds(header).left
        c.runOnUiThread { dispatcher.dispatchOnBackStarted(event(0f)) }
        step()
        for (x in listOf(36f, 72f, 108f)) {
            c.runOnUiThread { dispatcher.dispatchOnBackProgressed(event(x)) }
            step()
            assertEquals(x, bounds(header).left - start, 1f)
        }
        c.runOnUiThread { dispatcher.dispatchOnBackCancelled() }
        step(80)
        assertTrue(bounds(header).left - start in 1f..107f)
        step(600)
        assertEquals(start, bounds(header).left, 1f)
    }
}
