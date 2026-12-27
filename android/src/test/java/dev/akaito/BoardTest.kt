package dev.akaito

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.unit.Density
import kotlinx.coroutines.MainScope
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "ko-w360dp-h760dp-mdpi")
class BoardTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val lead = Actor("lead", "coordinator", "민아", "team")
    private val team =
        Department("team", "개발", lead, Repository("api", "machine", "desktop"), "fake", 0)
    private val room =
        Room(
            Api("https://example.com"),
            Workspace("studio", "Studio", "owner"),
            "Owner",
            MainScope(),
        ) {
            error("Unexpected sign out")
        }
    private val empty = Index(listOf(team), emptyList(), emptyList(), emptyList())

    @After fun close() = room.close()

    @Test
    fun finishingAReviewNamesTheRunOnScreen() {
        val run = Run("run", lead, lead, "succeeded", 0)
        val review =
            Issue("issue", team.id, team.name, 1, "제목", "in_review", lead, lead, null, lead, run)
        assertEquals(
            """{"action":"mark_done","issue_id":"issue","reviewed_run_id":"run"}""",
            statusAction(review, "done").toString(),
        )
        assertEquals(
            """{"action":"mark_done","issue_id":"issue","reviewed_run_id":null}""",
            statusAction(review.copy(latest_run = null), "done").toString(),
        )
        assertEquals(
            """{"action":"set_status","issue_id":"issue","status":"open"}""",
            statusAction(review, "open").toString(),
        )
        assertEquals(
            """{"action":"set_status","issue_id":"issue","status":"done"}""",
            statusAction(review.copy(status = "open"), "done").toString(),
        )
    }

    @Test
    fun largeKoreanBoardShowsLongTitlesAndNavigatesAfterScrolling() {
        val route = Route(Screen.All)
        room.route = route
        room.index = empty
        compose.setContent {
            CompositionLocalProvider(
                LocalDensity provides Density(LocalDensity.current.density, 1.8f)
            ) {
                AkaitoTheme(night = true) { Board(room, route, null) }
            }
        }
        compose.onNodeWithText("아직 이슈가 없습니다.").assertIsDisplayed()
        val issues =
            List(500) { number ->
                Issue(
                    "issue-$number",
                    team.id,
                    team.name,
                    number,
                    if (number == 0) "연결이 끊겼다가 복구되었을 때 실행 중인 모든 작업을 다시 확인합니다".repeat(5)
                    else "작업 $number",
                    if (number == 499) "done" else "open",
                    lead,
                    lead,
                    null,
                    null,
                    null,
                )
            }
        compose.runOnIdle { room.index = empty.copy(issues = issues) }
        compose.onNodeWithText("아직 이슈가 없습니다.").assertDoesNotExist()
        compose.onNodeWithText(issues.first().title).assertIsDisplayed()
        compose.onNodeWithText("작업 499").assertDoesNotExist()
        compose.onNode(hasScrollToIndexAction()).performScrollToKey(issues.last().id)
        compose.onNodeWithText("작업 499").assertIsDisplayed().performClick()
        compose.runOnIdle {
            assertEquals(Route(Screen.Issue, team.id, issues.last().id), room.route)
        }
    }

    @Test
    fun reviewMovesOutOfInboxWhenDone() {
        val route = Route(Screen.Inbox)
        val review =
            Issue(
                "review",
                team.id,
                team.name,
                1,
                "검토할 변경 사항",
                "in_review",
                lead,
                lead,
                null,
                null,
                null,
            )
        room.index = empty.copy(issues = listOf(review))
        compose.setContent { AkaitoTheme { Board(room, route, null) } }
        compose.onNodeWithText(review.title).assertIsDisplayed()
        compose.onNodeWithText("완료로 표시").assertIsDisplayed()
        compose.runOnIdle { room.index = empty.copy(issues = listOf(review.copy(status = "done"))) }
        compose.onNodeWithText("완료로 표시").assertDoesNotExist()
        compose.onNodeWithText("확인할 항목이 없습니다.").assertIsDisplayed()
    }

    @Test
    fun backClosesTheMenuBeforeLeavingTheScreen() {
        val chat = Route(department = team.id)
        val board = Route(Screen.Board, team.id)
        room.route = chat
        compose.setContent { AkaitoTheme { WorkspaceScreen(room, {}, {}) } }
        // The workspace loads after the screen first appears.
        compose.runOnIdle { room.index = empty }
        compose.onNodeWithContentDescription("이슈").performClick()
        compose.onNodeWithContentDescription("탐색 열기").performClick()
        compose.onNodeWithText("모든 이슈").assertIsDisplayed()
        compose.runOnIdle { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.onNodeWithText("모든 이슈").assertDoesNotExist()
        compose.runOnIdle { assertEquals(board, room.route) }
        compose.runOnIdle { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.runOnIdle { assertEquals(chat, room.route) }
    }
}
