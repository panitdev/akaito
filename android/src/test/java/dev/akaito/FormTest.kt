package dev.akaito

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import androidx.activity.ComponentActivity
import androidx.compose.runtime.*
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import kotlinx.coroutines.MainScope
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w360dp-h760dp-mdpi")
class FormTest {
    @get:Rule val c = createAndroidComposeRule<ComponentActivity>()

    private fun step(frames: Int) {
        repeat(frames) {
            c.mainClock.advanceTimeByFrame()
            c.waitForIdle()
        }
    }

    @Test
    fun createMovesFocusesAndKeepsTheDraft() {
        val actor = Actor("a", "coordinator", "Lee", "d")
        val dept =
            Department("d", "Backend", actor, Repository("api", "machine", "desktop"), "fake", 0)
        val other = dept.copy(id = "e", name = "Mobile")
        val room =
            Room(
                Api("https://example.com"),
                Workspace("w", "Studio", "owner"),
                "Mina",
                MainScope(),
            ) {
                error("logout")
            }
        room.route = Route(Screen.Board, dept.id)
        room.index = Index(listOf(dept, other), emptyList(), emptyList(), emptyList())
        c.setContent { AkaitoTheme { Board(room, room.route, dept) } }
        val add = c.onNodeWithContentDescription("New issue")
        val title = c.onNodeWithContentDescription("Title")
        val body = c.onNodeWithContentDescription("Description")
        val create = c.onNodeWithText("Create")
        fun top() = create.fetchSemanticsNode().boundsInRoot.top
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        add.performClick()
        step(6)
        val opening = top()
        step(24)
        val rest = top()
        assertTrue("sheet opening $opening to $rest", opening > rest)
        title.assertIsFocused()
        create.assertIsNotEnabled()
        assertTrue(create.fetchSemanticsNode().boundsInRoot.center.x > 250)
        assertTrue(
            title.fetchSemanticsNode().boundsInRoot.top < body.fetchSemanticsNode().boundsInRoot.top
        )
        title.performTextInput("Keep draft")
        body.performTextInput("First line")
        step(8)
        create.assertIsEnabled()
        c.onNode(hasText("Backend") and hasClickAction()).performClick()
        step(24)
        c.onNodeWithText("Mobile").performClick()
        step(24)
        title.assertTextContains("Keep draft")
        c.onNodeWithContentDescription("Close").performClick()
        step(5)
        assertTrue("closing", top() > rest)
        step(24)
        title.assertDoesNotExist()
        add.performClick()
        step(24)
        title.assertTextContains("Keep draft")
        body.assertTextContains("First line")
        c.onNodeWithText("Mobile").assertIsDisplayed()
        room.close()
    }

    @Test
    fun autofillAndInvalidServerError() {
        val session = Session()
        val prefs = c.activity.getSharedPreferences("connection", Context.MODE_PRIVATE)
        prefs.edit().clear().apply()
        c.setContent { AkaitoTheme { SignIn(session) } }
        val url = c.onNodeWithContentDescription("Server")
        val name = c.onNodeWithContentDescription("Username")
        val password = c.onNodeWithContentDescription("Password")
        name.assert(
            SemanticsMatcher.expectValue(SemanticsProperties.ContentType, ContentType.Username)
        )
        password.assert(
            SemanticsMatcher.expectValue(SemanticsProperties.ContentType, ContentType.Password)
        )
        url.performTextInput("https://name:secret@example.org")
        name.performTextInput("Mina")
        password.performTextInput("temporary")
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val start = name.fetchSemanticsNode().boundsInRoot.top
        c.onNodeWithText("Sign in").performClick()
        step(5)
        val moving = name.fetchSemanticsNode().boundsInRoot.top
        step(28)
        val end = name.fetchSemanticsNode().boundsInRoot.top
        assertTrue("error reveal $start to $moving to $end", start < moving && moving < end)
        val error =
            c.onNodeWithText("Enter the HTTPS", substring = true).fetchSemanticsNode().boundsInRoot
        assertTrue(error.top >= url.fetchSemanticsNode().boundsInRoot.bottom && error.bottom < end)
        assertTrue(prefs.all.isEmpty())
    }

    @Test
    fun rememberedServerNeverRestoresLoginFields() {
        c.activity
            .getSharedPreferences("connection", Context.MODE_PRIVATE)
            .edit()
            .putString("server", "https://studio.example")
            .apply()
        c.setContent { AkaitoTheme { SignIn(remember { Session() }) } }
        c.onNodeWithContentDescription("Server").assertTextContains("https://studio.example")
        c.onNodeWithText("Sign in").assertIsNotEnabled()
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    @Config(sdk = [30])
    fun pickerShowsAFullRowPressBeforeRelease() {
        val account = Account("me", "Mina", listOf(Workspace("w", "Studio", "me")))
        c.setContent { AkaitoTheme { Picker(remember { Session() }, account) } }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val row = c.onNodeWithText("Studio")
        val bounds = row.fetchSemanticsNode().boundsInRoot
        val bitmap = Bitmap.createBitmap(360, 760, Bitmap.Config.ARGB_8888)
        fun red(): Int =
            c.runOnUiThread {
                bitmap.eraseColor(Color.WHITE)
                c.activity
                    .findViewById<android.view.View>(android.R.id.content)
                    .draw(Canvas(bitmap))
                Color.red(bitmap.getPixel(bounds.center.x.toInt() + 10, bounds.center.y.toInt()))
            }
        val rest = red()
        row.performTouchInput { down(center) }
        org.robolectric.shadows.ShadowLooper.idleMainLooper(
            32,
            java.util.concurrent.TimeUnit.MILLISECONDS,
        )
        step(2)
        val first = red()
        step(6)
        val pressed = red()
        assertEquals(bounds, row.fetchSemanticsNode().boundsInRoot)
        row.performTouchInput { cancel() }
        org.robolectric.shadows.ShadowLooper.idleMainLooper(
            180,
            java.util.concurrent.TimeUnit.MILLISECONDS,
        )
        step(4)
        assertEquals(rest, red())
        assertTrue("row $rest → $first → $pressed", first < rest && pressed <= first)
        bitmap.recycle()
    }
}
