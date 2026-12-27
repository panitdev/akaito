package dev.akaito

import android.graphics.Bitmap
import android.graphics.Canvas
import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import java.io.File
import kotlinx.coroutines.MainScope
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w390dp-h844dp-mdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ScreenTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()
    private val owner = Actor("human", "human", "Mina")
    private val lead = Actor("lead", "coordinator", "Backend", "orders")
    private val worker = Actor("worker", "worker", "Juniper", "orders")
    private val repo = Repository("orders-api", "machine", "desktop")
    private val department = Department("orders", "Backend", lead, repo, "fake", 1)
    private val wait = Run("run", worker, owner, "waiting_approval", 1)
    private val issue =
        Issue(
            "reconnect",
            department.id,
            department.name,
            14,
            "Resume runs after the daemon reconnects",
            "in_progress",
            lead,
            owner,
            "reply",
            worker,
            wait,
        )
    private val approval =
        Approval(
            "pending",
            "run",
            issue.id,
            department.id,
            worker.id,
            "command",
            "Continue with the replay test?",
            System.currentTimeMillis() + 120000,
            null,
            null,
            null,
            null,
        )
    private val room =
        Room(
            Api("https://example.com"),
            Workspace("studio", "Studio", owner.id),
            owner.name,
            MainScope(),
        ) {
            error("Unexpected sign out")
        }

    private fun shot(name: String) {
        compose.waitForIdle()
        val image =
            compose.runOnIdle {
                val view = compose.activity.findViewById<android.view.View>(android.R.id.content)
                Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888).also {
                    view.draw(Canvas(it))
                }
            }
        assertTrue(image.width > 0 && image.height > 0)
        val blank = image.getPixel(0, 0)
        assertTrue(
            (0 until image.height step 4).any { y ->
                (0 until image.width step 4).any { x -> image.getPixel(x, y) != blank }
            }
        )
        File("build/screens/$name.png")
            .apply { parentFile?.mkdirs() }
            .outputStream()
            .use { assertTrue(image.compress(Bitmap.CompressFormat.PNG, 100, it)) }
    }

    @Test
    @Config(qualifiers = "ko")
    fun expiredRequestCannotBeDecided() {
        val expired = approval.copy(expires_at = 1)
        compose.setContent { AkaitoTheme { Surface { ApprovalCard(room, expired, true) } } }
        compose.onNodeWithText("만료되어 자동 거부됨", substring = true).assertIsDisplayed()
        compose.onNodeWithText("한 번 허용").assertDoesNotExist()
        compose.onNodeWithText("거부").assertDoesNotExist()
        room.close()
    }

    @Test
    fun navigationAndDecisions() {
        var night by mutableStateOf(false)
        var login by mutableStateOf(true)
        val session = Session()
        val home =
            Detail(
                Timeline(
                    Page(
                        listOf(
                            Message(
                                "request",
                                owner,
                                owner,
                                "Runs get lost when my laptop sleeps. Can you check?",
                                null,
                                "delivered",
                                emptyList(),
                                1,
                            ),
                            Message(
                                "reply",
                                lead,
                                owner,
                                "I opened an issue to check the reconnect.",
                                null,
                                "none",
                                emptyList(),
                                2,
                            ),
                        )
                    ),
                    Page(),
                    Page(),
                ),
                department = department,
            )
        val detail =
            Detail(
                Timeline(Page(), Page(listOf(wait)), Page()),
                issue = issue,
                body = "Replay unacknowledged events.",
                repository = repo,
                branch = "akaito/be-14",
            )
        val running =
            issue.copy(
                id = "retry",
                number = 12,
                title = "Index run events by issue",
                origin_message_id = null,
                latest_run = wait.copy(status = "running"),
            )
        val done =
            issue.copy(
                id = "closed",
                number = 8,
                title = "Store daemon credentials as hashes",
                origin_message_id = null,
                status = "done",
                latest_run = null,
            )
        room.route = Route(department = department.id)
        room.detail = home
        room.index =
            Index(
                listOf(department),
                listOf(issue, running, done),
                listOf(approval),
                listOf(Machine("machine", "desktop", "online")),
            )
        room.progress =
            mapOf(
                wait.id to
                    Progress(
                        listOf(
                            Record(1, Event("tool_updated", summary = "Read the event journal"))
                        ),
                        listOf(approval),
                    )
            )
        compose.setContent {
            AkaitoTheme(night) {
                Surface(Modifier.fillMaxSize()) {
                    if (login) SignIn(session) else WorkspaceScreen(room, {}, {})
                }
            }
        }
        fun render(screen: String) {
            shot("$screen-light")
            compose.runOnIdle { night = true }
            shot("$screen-dark")
            compose.runOnIdle { night = false }
        }
        compose.onNodeWithText("Sign in").assertIsNotEnabled()
        render("login")
        compose.runOnIdle { login = false }
        compose.onNodeWithContentDescription("Issues").assertIsDisplayed()
        render("chat")
        compose
            .onNodeWithContentDescription("Message Backend")
            .performTextInput("Retain this draft")
        compose.onNodeWithContentDescription("Issues").performClick()
        compose.onNodeWithContentDescription("New issue").assertIsDisplayed()
        render("board")
        compose.onNodeWithText(issue.title).performClick()
        compose.runOnIdle { room.detail = detail }
        compose.onNodeWithText("Allow once").assertIsDisplayed()
        render("issue")
        compose.onNodeWithText("In progress").performClick()
        compose.onNodeWithText("Status").assertIsDisplayed()
        compose.onNode(hasText("In progress") and isSelected()).assertIsDisplayed()
        compose.onNodeWithContentDescription("Close").performClick()
        compose.onNodeWithText("Status").assertDoesNotExist()
        compose.runOnIdle {
            val decided = approval.copy(decision = "deny", decided_by = owner.id)
            room.progress = mapOf(wait.id to Progress(approvals = listOf(decided)))
        }
        compose.onNodeWithText("Denied", substring = true).assertIsDisplayed()
        compose.onNodeWithText("Allow once").assertDoesNotExist()
        compose.runOnIdle { compose.activity.onBackPressedDispatcher.onBackPressed() }
        compose.onNodeWithContentDescription("Back").performClick()
        compose.runOnIdle { room.detail = home }
        compose.onNodeWithText("Retain this draft").assertExists()
        compose.onNodeWithContentDescription("Open navigation").performClick()
        compose.onNodeWithText("Switch workspace").assertIsDisplayed()
        compose.onNodeWithText("Sign out").assertIsDisplayed()
        compose.onNodeWithText("All issues").assertIsDisplayed()
        compose.onNodeWithContentDescription("Close").performClick()
        compose.onNodeWithContentDescription("Needs you").performClick()
        compose.onNodeWithText("Allow once").assertIsDisplayed()
        render("inbox")
        room.close()
    }
}
