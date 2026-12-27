package dev.akaito

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.*
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.text.TextLayoutResult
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
class RunTest {
    @get:Rule val c = createAndroidComposeRule<ComponentActivity>()
    private val actor = Actor("worker", "worker", "Juniper", "d")
    private val owner = Actor("owner", "human", "Mina")
    private val run = Run("r", actor, owner, "waiting_approval", 1)
    private val route = Route(Screen.Issue, "d", "i")
    private val command = "run --test " + "long-option-".repeat(7) + "끝\nsecond line"
    private val request =
        Approval(
            "p",
            "r",
            "i",
            "d",
            actor.id,
            "command",
            command,
            System.currentTimeMillis() + 120000,
            null,
            null,
            null,
            null,
        )
    private val room =
        Room(Api("http://127.0.0.1"), Workspace("w", "Studio", owner.id), owner.name, MainScope()) {
            error("Unexpected sign out")
        }

    @After fun close() = room.close()

    private fun step(frames: Int) {
        repeat(frames) {
            c.mainClock.advanceTimeByFrame()
            c.waitForIdle()
        }
    }

    private fun bounds(text: String) =
        c.onNodeWithText(text, useUnmergedTree = true).fetchSemanticsNode().boundsInRoot

    @Test
    fun confirmationMovesWithCommandAndWithdrawsOnDecision() {
        room.progress = mapOf(run.id to Progress(approvals = listOf(request)))
        c.setContent { AkaitoTheme { RunCard(room, run, route, "Backend") } }
        c.onNodeWithText("Juniper requests permission", substring = true).assertIsDisplayed()
        c.mainClock.autoAdvance = false
        for ((choice, confirm) in
            listOf("Allow once" to "Confirm allow", "Deny" to "Confirm denial")) {
            c.onNodeWithText(choice).performClick()
            step(6)
            val midway = bounds(confirm).top
            step(30)
            assertTrue(midway > bounds(confirm).top)
            val copies = c.onAllNodesWithText(command, useUnmergedTree = true)
            copies.assertCountEquals(2)
            for (i in 0..1) {
                val text = mutableListOf<TextLayoutResult>()
                copies[i].performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(text) }
                val layout = text.single()
                assertTrue(layout.lineCount >= 3)
                assertFalse(layout.hasVisualOverflow)
                assertEquals(command.length, layout.getLineEnd(layout.lineCount - 1))
            }
            assertFalse(room.busy)
            assertNull(room.writeError)
            if (choice == "Allow once") {
                c.onNodeWithText("Cancel").performClick()
                step(35)
                c.onNodeWithText(confirm).assertDoesNotExist()
            }
        }
        val decision = request.copy(decided_by = owner.id, decision = "deny")
        room.progress = mapOf(run.id to Progress(approvals = listOf(decision)))
        step(4)
        c.onNodeWithText("Confirm denial").assertIsNotEnabled()
        step(36)
        c.onNodeWithText("Confirm denial").assertDoesNotExist()
        c.onNodeWithText("Mina · Person · Denied", substring = true).assertExists()
        c.onNodeWithText(command).assertIsDisplayed()
        assertNull(room.writeError)
    }

    @Test
    fun stepsExpandFromTheirHeadingAndCollapseBack() {
        val steps = List(4) { Record(it.toLong() + 1, Event("tool_started", summary = "Step $it")) }
        room.progress = mapOf(run.id to Progress(events = steps))
        c.setContent {
            AkaitoTheme {
                Column {
                    RunCard(room, run.copy(status = "failed"), route, "Backend")
                    Ink("After")
                }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val start = bounds("After").top
        c.onNodeWithContentDescription("Show steps").performClick()
        step(6)
        val middle = bounds("After").top
        step(36)
        val end = bounds("After").top
        assertTrue("$start $middle $end", start < middle && middle < end)
        c.onNodeWithText("Step 3").assertIsDisplayed()
        c.onNodeWithContentDescription("Hide steps").performClick()
        step(6)
        val reverse = bounds("After").top
        assertTrue(reverse > start && reverse < end)
        step(36)
        assertEquals(start, bounds("After").top, 1f)
    }
}
