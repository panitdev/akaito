package dev.akaito

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import androidx.activity.ComponentActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.StateRestorationTester
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import dev.akaito.ui.Logo
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w360dp-h760dp-mdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class WordmarkTest {
    private class Speed : MotionDurationScale {
        override var scaleFactor by mutableFloatStateOf(1f)
    }

    private val speed = Speed()

    @get:Rule val c = createAndroidComposeRule<ComponentActivity>(effectContext = speed)
    private val logo
        get() = c.onNodeWithContentDescription("Akaito")

    @Composable
    private fun Screen(dark: Boolean = false) {
        AkaitoTheme(dark) {
            Box(Modifier.fillMaxSize().background(colors.surface)) {
                SignIn(remember { Session() })
            }
        }
    }

    private fun shot(): Bitmap {
        val bounds = logo.fetchSemanticsNode().boundsInRoot
        val screen =
            c.runOnUiThread {
                val view = c.activity.findViewById<android.view.View>(android.R.id.content)
                Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888).also {
                    view.draw(Canvas(it))
                }
            }
        return Bitmap.createBitmap(
            screen,
            bounds.left.toInt(),
            bounds.top.toInt(),
            bounds.width.toInt(),
            bounds.height.toInt(),
        )
    }

    /** Pixels of ink and, among them, of the red thread. */
    private fun ink(bitmap: Bitmap = shot()): Pair<Int, Int> {
        val pixels = IntArray(bitmap.width * bitmap.height)
        bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
        return pixels.count { Color.green(it) < 128 } to
            pixels.count { Color.red(it) > 180 && Color.green(it) < 100 }
    }

    private fun top(field: String) =
        c.onNodeWithContentDescription(field).fetchSemanticsNode().boundsInRoot.top

    private fun advance(ms: Long) {
        c.mainClock.advanceTimeBy(ms)
        c.waitForIdle()
    }

    /** Moves on by a share of the whole animation. */
    private fun advance(share: Float) =
        advance((share * Logo.load(c.activity.assets).seconds * 1000).toLong())

    @Test
    fun theLogoIsWrittenOnceWhileTheFormWorks() {
        c.mainClock.autoAdvance = false
        c.setContent { Screen() }
        val place = top("Server")
        val seen = mutableListOf(ink())
        assertEquals(0, seen[0].first)
        fun write(share: Float) {
            advance(share)
            seen += ink()
        }
        write(.145f)
        c.onNodeWithContentDescription("Username").performTextInput("Mina")
        write(.145f)
        c.onNodeWithContentDescription("Password").performTextInput("temporary")
        write(.145f)
        write(.145f)
        assertEquals(0, seen.last().second)
        write(.215f)
        assertTrue("thread ${seen.last()}", seen.last().second > 50)
        seen.zipWithNext { before, after -> assertTrue("ink $seen", after.first > before.first) }
        c.onNodeWithContentDescription("Username").assertTextContains("Mina")
        advance(.25f)
        val finished = shot()
        advance(1000)
        assertTrue(finished.sameAs(shot()))
        assertEquals(place, top("Server"))
    }

    @Test
    fun turningThePhoneDoesNotStartOver() {
        val restoration = StateRestorationTester(c)
        c.mainClock.autoAdvance = false
        restoration.setContent { Screen() }
        advance(.43f)
        val before = ink().first
        restoration.emulateSavedInstanceStateRestore()
        advance(32)
        assertTrue(ink().first >= before)
    }

    @Test fun reducedMotionShowsTheFinishedLogo() = reduced(dark = false)

    @Test fun reducedMotionShowsTheFinishedLogoInTheDark() = reduced(dark = true)

    private fun reduced(dark: Boolean) {
        speed.scaleFactor = 0f
        c.mainClock.autoAdvance = false
        c.setContent { Screen(dark) }
        val first = shot()
        assertTrue(ink(first).second > 50)
        advance(1000)
        assertTrue(first.sameAs(shot()))
    }
}
