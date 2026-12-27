package dev.akaito

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextDecoration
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
class ChatTest {
    @get:Rule val c = createAndroidComposeRule<ComponentActivity>()
    private val lead = Actor("lead", "coordinator", "Lee", "d")
    private val user = Actor("me", "human", "Mina")
    private val dept = Department("d", "Orders", lead, Repository("api", "m", "desktop"), "fake", 0)
    private val home = Route(department = dept.id)
    private val room =
        Room(
            Api("https://example.com"),
            Workspace("studio", "Studio", user.id),
            user.name,
            MainScope(),
        ) {
            error("logout")
        }

    @After fun close() = room.close()

    private fun message(id: Int, actor: Actor = user, body: String = "Message $id") =
        Message("m$id", actor, actor, body, null, "none", emptyList(), id * 1000L)

    private fun show(entries: List<Message>, issues: List<Issue> = emptyList()) {
        room.route = home
        room.index = Index(listOf(dept), issues, emptyList(), emptyList())
        room.detail = Detail(Timeline(Page(entries), Page(), Page()))
        c.setContent { AkaitoTheme { ThreadScreen(room, home, dept, room.detail) } }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
    }

    private fun step(count: Int) {
        repeat(count) {
            c.mainClock.advanceTimeByFrame()
            c.waitForIdle()
        }
    }

    @Test
    fun groupAuthorsAndWrapCodeAndLinks() {
        val body = "Use `check" + "Code".repeat(12) + "`\nhttps://example.com/" + "path/".repeat(9)
        show(listOf(message(1), message(2), message(3, lead, body)))
        c.onAllNodesWithText("Mina", substring = true, useUnmergedTree = true).assertCountEquals(1)
        val node = c.onNodeWithText(body, useUnmergedTree = true)
        val spans = node.fetchSemanticsNode().config[SemanticsProperties.Text].single().spanStyles
        assertTrue(spans.any { it.item.fontFamily == FontFamily.Monospace })
        assertTrue(spans.any { it.item.textDecoration == TextDecoration.Underline })
        val layouts = mutableListOf<TextLayoutResult>()
        node.performSemanticsAction(SemanticsActions.GetTextLayoutResult) { it(layouts) }
        val layout = layouts.single()
        assertFalse(layout.hasVisualOverflow)
        assertTrue(layout.lineCount >= 4)
    }

    @Test
    fun noticeLinksToTheActualIssueAndShowsItsStatus() {
        val issue =
            Issue(
                "i",
                "d",
                "Orders",
                7,
                "Make retries safe",
                "in_review",
                lead,
                user,
                null,
                null,
                null,
            )
        val notice =
            message(1, Actor("s", "system", "Akaito"), "Ready for review")
                .copy(linked_issue_id = issue.id)
        val update =
            notice.copy(
                id = "m2",
                created_at = 2000,
                source_worker_name = "Juniper",
                source_status = "canceled",
            )
        show(listOf(notice, update), listOf(issue))
        c.onNodeWithText("Simulation · desktop", substring = true).assertIsDisplayed()
        c.onAllNodesWithText(issue.title).assertCountEquals(1)
        c.onNodeWithText("#7 · Juniper · Stopped").assertIsDisplayed()
        c.onNodeWithText("In review", useUnmergedTree = true).assertIsDisplayed()
        c.onNodeWithText("#7 · Juniper · Stopped").performClick()
        assertEquals(Route(Screen.Issue, "d", "i"), room.route)
    }

    @Test
    fun revokedMachineGivesOneNextStep() {
        show(emptyList())
        c.onNodeWithText("Send a message", substring = true).assertIsDisplayed()
        room.index = room.index!!.copy(machines = listOf(Machine("m", "desktop", "revoked")))
        step(2)
        c.onNodeWithText("Machine revoked", substring = true).assertIsDisplayed()
        c.onNodeWithText("Send a message", substring = true).assertDoesNotExist()
    }

    @Test
    fun latestMovesFromHistoryAndDoesNotMoveTheComposer() {
        show((1..70).map { message(it) })
        val position = room.positions.getValue(home)
        val field = c.onNodeWithContentDescription("Message Orders")
        val composer = field.fetchSemanticsNode().boundsInRoot
        val latest = c.onNodeWithText("Latest message")
        latest.assertDoesNotExist()
        c.onNode(hasScrollToIndexAction()).performScrollToIndex(16)
        val list = c.onNode(hasScrollToIndexAction())
        val start = list.fetchSemanticsNode().boundsInRoot.top
        step(4)
        val entering = latest.fetchSemanticsNode().boundsInRoot.top
        val growing = list.fetchSemanticsNode().boundsInRoot.top
        repeat(12) {
            val bounds = latest.fetchSemanticsNode().boundsInRoot
            val top = list.fetchSemanticsNode().boundsInRoot.top
            assertTrue("covered while moving: $bounds, list at $top", bounds.bottom <= top + 1f)
            step(1)
        }
        step(20)
        val before = position.firstVisibleItemIndex
        val resting = latest.fetchSemanticsNode().boundsInRoot.top
        assertTrue("Latest motion $entering to $resting", entering > resting)
        assertTrue(growing > start && growing < list.fetchSemanticsNode().boundsInRoot.top)
        val messages = c.onNode(hasScrollToIndexAction()).fetchSemanticsNode().boundsInRoot
        assertTrue(
            "Latest covers chat",
            latest.fetchSemanticsNode().boundsInRoot.bottom <= messages.top + 1f,
        )
        latest.performClick()
        step(5)
        val moving = position.firstVisibleItemIndex
        assertTrue("index from $before to $moving", moving in 1 until before)
        assertEquals(composer, field.fetchSemanticsNode().boundsInRoot)
        step(90)
        latest.assertDoesNotExist()
        assertFalse(position.canScrollBackward)
        c.onNodeWithText("Message 70").assertIsDisplayed()
    }
}
