package dev.akaito

import androidx.activity.BackEventCompat
import androidx.activity.ComponentActivity
import androidx.compose.animation.core.TargetBasedAnimation
import androidx.compose.animation.core.VectorConverter
import androidx.compose.foundation.layout.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.SemanticsProperties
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
        repeat(5) {
            step()
            title()
        }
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

    @Test
    fun sheetTracksAndCanBeCaught() {
        var open by mutableStateOf(true)
        c.setContent {
            AkaitoTheme {
                Sheet(open, "Sheet", { open = false }) {
                    repeat(4) { Choice("Item $it", false) {} }
                }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val handle = c.onNodeWithText("Sheet")
        handle.performTouchInput {
            down(center)
            moveBy(androidx.compose.ui.geometry.Offset(0f, 30f))
        }
        step()
        val start = bounds("Sheet").top
        handle.performTouchInput { moveBy(androidx.compose.ui.geometry.Offset(0f, 50f)) }
        step()
        assertEquals(50f, bounds("Sheet").top - start, 1f)
        handle.performTouchInput { up() }
        step(48)
        val released = bounds("Sheet").top
        assertTrue(released > start + 50)
        handle.performTouchInput { down(center) }
        step(48)
        assertEquals(released, bounds("Sheet").top, 1f)
        handle.performTouchInput {
            moveBy(androidx.compose.ui.geometry.Offset(0f, -40f))
            up()
        }
        step(600)
        assertTrue(open)
    }

    @Test
    fun selectionAndMenu() {
        var tab by mutableStateOf(Screen.Chat)
        var expanded by mutableStateOf(false)
        c.setContent {
            AkaitoTheme {
                Box(Modifier.fillMaxSize()) {
                    ExpandedMenu(expanded, {}) { Choice("Workspace", false) {} }
                    Box(Modifier.align(Alignment.BottomCenter)) {
                        BottomBar(tab, 2, expanded, { tab = it }) { expanded = !expanded }
                    }
                }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        fun selection() = c.onNodeWithTag("selection", true).fetchSemanticsNode().boundsInRoot.left
        val start = selection()
        tab = Screen.Inbox
        step(80)
        val mid = selection()
        step(500)
        assertTrue(mid > start && mid < selection())
        expanded = true
        step(80)
        val growing = bounds("Workspace").top
        step(500)
        assertTrue(growing > bounds("Workspace").top)
    }

    @Test
    fun digits() {
        var count by mutableIntStateOf(1)
        c.setContent { AkaitoTheme { BottomBar(Screen.Chat, count, false, {}, {}) } }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val y = c.onNodeWithText("1", useUnmergedTree = true).getUnclippedBoundsInRoot().top.value
        count = 2
        step(64)
        assertTrue(
            c.onNodeWithText("1", useUnmergedTree = true).getUnclippedBoundsInRoot().top.value <
                y &&
                c.onNodeWithText("2", useUnmergedTree = true).getUnclippedBoundsInRoot().top.value >
                    y
        )
        step(500)
        count = 1
        step(64)
        assertTrue(
            c.onNodeWithText("1", useUnmergedTree = true).getUnclippedBoundsInRoot().top.value <
                y &&
                c.onNodeWithText("2", useUnmergedTree = true).getUnclippedBoundsInRoot().top.value >
                    y
        )
    }

    @Test
    fun loading() {
        c.setContent { AkaitoTheme { Loading() } }
        c.mainClock.autoAdvance = false
        step(96)
        c.onNodeWithText("Loading…").assertDoesNotExist()
        step(128)
        c.onNodeWithText("Loading…").assertIsDisplayed()
    }

    @Test
    @Config(sdk = [30])
    fun rowRipple() {
        setup()
        val row = c.onNodeWithText(issue.title)
        val width = row.fetchSemanticsNode().boundsInRoot.width
        fun shade(): Int {
            val y = row.fetchSemanticsNode().boundsInRoot.center.y.toInt()
            return c.runOnUiThread {
                val view = c.activity.findViewById<android.view.View>(android.R.id.content)
                val bitmap =
                    android.graphics.Bitmap.createBitmap(
                        view.width,
                        view.height,
                        android.graphics.Bitmap.Config.ARGB_8888,
                    )
                bitmap.eraseColor(android.graphics.Color.WHITE)
                view.draw(android.graphics.Canvas(bitmap))
                android.graphics.Color.red(bitmap.getPixel(180, y))
            }
        }
        val base = shade()
        row.performTouchInput { down(center) }
        step(32)
        org.robolectric.shadows.ShadowLooper.idleMainLooper(
            32,
            java.util.concurrent.TimeUnit.MILLISECONDS,
        )
        val down = shade()
        assertTrue("down $base $down", down < base)
        step(80)
        assertEquals(width, row.fetchSemanticsNode().boundsInRoot.width, .01f)
        row.performTouchInput { cancel() }
        step(64)
        org.robolectric.shadows.ShadowLooper.idleMainLooper(
            200,
            java.util.concurrent.TimeUnit.MILLISECONDS,
        )
        val up = shade()
        assertEquals(base, up)
    }

    private fun home(n: Int) =
        Detail(
            Timeline(
                Page(
                    (1..n).map {
                        Message(
                            "m$it",
                            actor,
                            actor,
                            "Body $it",
                            null,
                            "none",
                            emptyList(),
                            it.toLong(),
                        )
                    }
                ),
                Page(),
                Page(),
            )
        )

    @Test
    fun arrival() {
        room.index = Index(listOf(dept), emptyList(), emptyList(), emptyList())
        val chat = Route(department = "d")
        room.route = chat
        room.detail = home(20)
        c.setContent { AkaitoTheme { ThreadScreen(room, chat, dept, room.detail) } }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val y = bounds("Body 20").top
        room.arrivals["m21"] = System.nanoTime()
        room.detail = home(21)
        step(64)
        val moving = bounds("Body 20").top
        step(600)
        val end = bounds("Body 20").top
        assertTrue("$y $moving $end", y > moving && moving > end)
        c.onNode(hasScrollToIndexAction()).performScrollToIndex(8)
        step(500)
        val anchor = bounds("Body 13").top
        room.detail = home(22)
        step(80)
        assertEquals(anchor, bounds("Body 13").top, 1f)
    }

    @Test
    fun stream() {
        val run = Run("r", actor, actor, "running", 1)
        fun update(text: String) {
            room.progress = mapOf("r" to Progress(events = listOf(Record(1, Event("text", text)))))
        }
        update("A")
        c.setContent { AkaitoTheme { RunCard(room, run, detail, null) } }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        fun opacity(text: String, i: Int): Float {
            val s =
                c.onNodeWithText(text, true, true, true)
                    .fetchSemanticsNode()
                    .config[SemanticsProperties.Text]
                    .first()
            return s.spanStyles.firstOrNull { it.start <= i && it.end > i }?.item?.color?.alpha
                ?: 1f
        }
        update("AB")
        step(64)
        val first = opacity("AB", 1)
        assertTrue("first $first", first > 0 && first < 1)
        update("ABC")
        step(32)
        assertEquals(1f, opacity("ABC", 0), 0f)
        assertTrue(opacity("ABC", 1) > first && opacity("ABC", 2) < first)
    }

    @Test
    fun approval() {
        var waiting by mutableStateOf(true)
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
        c.setContent {
            AkaitoTheme {
                Column {
                    ApprovalCard(room, request, waiting)
                    Ink("End")
                }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val before = bounds("End").top
        waiting = false
        step(96)
        val mid = bounds("End").top
        c.onNodeWithText("Allow once").assertExists()
        c.onNodeWithText("Allow once").assertIsDisplayed()
        repeat(4) {
            step()
            val controls = bounds("Allow once")
            val result =
                c.onNodeWithText("Checking decision", substring = true, useUnmergedTree = true)
                    .fetchSemanticsNode()
                    .boundsInRoot
            assertTrue(
                "controls $controls and result $result overlap",
                controls.bottom <= result.top + 1f,
            )
        }
        step(600)
        val end = bounds("End").top
        assertTrue("$before $mid $end", before > mid && mid > end)
        for (y in listOf(before, mid, end)) assertTrue(y > 0)
    }

    @Test
    fun keyboard() {
        room.index = Index(listOf(dept), emptyList(), emptyList(), emptyList())
        room.route = Route(department = "d")
        room.detail = home(4)
        c.setContent {
            AkaitoTheme { Box(Modifier.imePadding()) { WorkspaceScreen(room, {}, {}) } }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val initial = bounds("Body 4").bottom
        val field = c.onNodeWithContentDescription("Message Backend")
        val composer = field.fetchSemanticsNode().boundsInRoot.bottom
        for (h in listOf(24, 48, 72, 96, 180, 72, 48, 24, 0)) {
            c.runOnUiThread {
                val view = c.activity.findViewById<android.view.View>(android.R.id.content)
                val insets =
                    android.view.WindowInsets.Builder()
                        .setInsets(
                            android.view.WindowInsets.Type.ime(),
                            android.graphics.Insets.of(0, 0, 0, h),
                        )
                        .build()
                view.dispatchApplyWindowInsets(insets)
            }
            step()
            val delta = (h - 72).coerceAtLeast(0).toFloat()
            assertEquals(delta, initial - bounds("Body 4").bottom, 1f)
            assertEquals(delta, composer - field.fetchSemanticsNode().boundsInRoot.bottom, 1f)
        }
    }

    @Test
    fun approvalArrival() {
        val run = Run("r", actor, actor, "waiting_approval", 1)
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
        room.progress = mapOf("r" to Progress())
        c.setContent {
            AkaitoTheme {
                Column {
                    RunCard(room, run, detail, null)
                    Ink("Tail")
                }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val before = bounds("Tail").top
        room.arrivals["p"] = System.nanoTime()
        room.progress = mapOf("r" to Progress(approvals = listOf(request)))
        step(64)
        val middle = bounds("Tail").top
        step(500)
        val end = bounds("Tail").top
        assertTrue("$before $middle $end", before < middle && middle < end)
    }

    @Test
    fun coldOpenKeepsBoard() {
        setup()
        c.runOnUiThread { room.navigate(Route(department = "d")) }
        step(600)
        c.runOnUiThread { room.navigate(board) }
        step(600)
        val start = title()
        c.runOnUiThread { room.navigate(detail) }
        repeat(7) {
            step()
            val now = title()
            assertTrue("lost title $now", now.width > 0 && now.left <= start.left + 1)
        }
    }

    @Test
    fun linkedIssueIsMeasuredBeforeFirstTap() {
        val chat = Route(department = "d")
        var target by mutableStateOf(chat)
        var measured = 0
        c.setContent {
            AkaitoTheme {
                Pages(
                    target,
                    if (target == chat) null else chat,
                    { target = chat },
                    { issue.title },
                    { detail },
                ) { route, _ ->
                    if (route == chat) ChatIssue(issue) { target = detail }
                    else
                        Box(Modifier.fillMaxSize().onSizeChanged { measured = it.width }) {
                            IssueTitle(issue.id, issue.title, true)
                        }
                }
            }
        }
        c.waitForIdle()
        assertEquals(chat, target)
        assertEquals(360, measured)
        c.mainClock.autoAdvance = false
        val start = title().left
        c.onNodeWithText(issue.title).performClick()
        step(32)
        val distance = start - title().left
        assertTrue("first displacement $distance", distance in .5f..8f)
        step(400)
        assertTrue(title().left < start)
    }

    @Test
    fun firstOpeningHasAnEarlySmallStep() {
        setup()
        val start = title()
        c.runOnUiThread {
            room.navigate(detail)
            androidx.compose.runtime.snapshots.Snapshot.sendApplyNotifications()
        }
        step(32)
        val distance = start.left - title().left
        assertTrue("first displacement $distance", distance in .5f..8f)
        step(240)
        val end = title()
        assertTrue(end.left < start.left - 20)
    }

    @Test
    fun timestampedBackReleasesWithoutAStationaryFrame() {
        setup()
        c.runOnUiThread { room.navigate(detail) }
        step(700)
        val dispatcher = c.activity.onBackPressedDispatcher
        val start = bounds("#1 · Backend").left
        fun offset() = bounds("#1 · Backend").left - start
        fun event(i: Int) =
            BackEventCompat(16f * i, 300f, i / 20f, BackEventCompat.EDGE_LEFT, 1000L + 16L * i)
        for (commit in listOf(false, true)) {
            c.runOnUiThread { dispatcher.dispatchOnBackStarted(event(0)) }
            step()
            for (i in 1..7) {
                c.runOnUiThread { dispatcher.dispatchOnBackProgressed(event(i)) }
                step()
                assertEquals(i * 16f, offset(), 1f)
            }
            c.runOnUiThread {
                if (commit) dispatcher.onBackPressed() else dispatcher.dispatchOnBackCancelled()
            }
            repeat(2) { i ->
                step()
                fun at(v: Float) =
                    TargetBasedAnimation(
                            Motion.travel(),
                            Float.VectorConverter,
                            112f,
                            if (commit) 360f else 0f,
                            v,
                        )
                        .getValueFromNanos((i + 1) * 16_000_000L)
                val x = offset()
                val v = 1000f * (x - at(0f)) / (at(1000f) - at(0f))
                println("commit $commit, frame $i: x=$x, velocity=$v")
                assertEquals("commit $commit frame $i x=$x", 1000f, v, 100f)
            }
            step(600)
        }
    }

    @Test
    fun delayedIssueKeepsItsHeaderAndReceivesBodyInPlace() {
        setup()
        c.runOnUiThread { room.navigate(detail) }
        step(112)
        c.onNodeWithText("Loading…").assertDoesNotExist()
        step(480)
        c.onNodeWithText("Loading…").assertIsDisplayed()
        val top = title()
        val field = c.onNodeWithContentDescription("Comment, or @ someone")
        val bottom = field.fetchSemanticsNode().boundsInRoot
        room.detail = home(10).copy(issue = issue, body = "Late body")
        repeat(12) {
            step()
            assertEquals(top, title())
            assertEquals(bottom, field.fetchSemanticsNode().boundsInRoot)
        }
        c.onNodeWithText("Late body").assertIsDisplayed()
    }

    @Test
    fun shortTitleKeepsBothWords() {
        setup()
        room.index = room.index!!.copy(issues = listOf(issue.copy(title = "Fast response")))
        step(96)
        c.runOnUiThread { room.navigate(detail) }
        repeat(24) {
            step()
            val layouts = mutableListOf<androidx.compose.ui.text.TextLayoutResult>()
            c.onNodeWithText("Fast response", useUnmergedTree = true).performSemanticsAction(
                androidx.compose.ui.semantics.SemanticsActions.GetTextLayoutResult
            ) {
                it(layouts)
            }
            assertEquals("frame $it", 1, layouts.single().lineCount)
        }
    }

    @Test
    fun openingAnotherRowKeepsOneTitle() {
        setup()
        val before = bounds("Other")
        c.runOnUiThread { room.navigate(detail.copy(issue = "j")) }
        repeat(9) {
            step()
            val title = bounds("Other")
            assertTrue("frame $it: $title", title.width > 0f && title.left <= before.left + 1)
        }
        assertTrue(bounds("Other").top < before.top)
    }

    @Test
    fun interruptedControls() {
        var expanded by mutableStateOf(false)
        c.setContent {
            AkaitoTheme {
                Box(Modifier.fillMaxSize()) {
                    ExpandedMenu(expanded, {}) { repeat(5) { Choice("Room $it", false) {} } }
                    Box(Modifier.align(Alignment.BottomCenter)) {
                        BottomBar(Screen.Chat, 2, expanded, {}, {})
                    }
                }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        fun tab() = c.onNodeWithTag("selection", true).fetchSemanticsNode().boundsInRoot.left
        val start = tab()
        expanded = true
        step(48)
        val top = bounds("Room 0").top
        // Reverse after two moving frames. The frame that consumes the
        // new target still shows the last sample of the outbound spring.
        step(32)
        expanded = false
        step()
        fun trajectory(x: Float, end: Float, v: Float) =
            TargetBasedAnimation(Motion.travel(), Float.VectorConverter, x, end, v)
        val tabDistance = 3 * 64f
        val menuDistance = 5 * 48f + 2 * 16f + 72f - 56f
        val controls =
            listOf(tabDistance to { tab() - start }, menuDistance to { top - bounds("Room 0").top })
        for ((d, shown) in controls) assertEquals(
            trajectory(0f, d, 0f).getValueFromNanos(48_000_000),
            shown(),
            1f,
        )
        repeat(2) { i ->
            step()
            for ((d, shown) in controls) {
                val outward = trajectory(0f, d, 0f)
                val x = outward.getValueFromNanos(48_000_000)
                val v = outward.getVelocityVectorFromNanos(48_000_000).value
                fun at(speed: Float) =
                    trajectory(x, 0f, speed).getValueFromNanos((i + 1) * 16_000_000L)
                val actual = v * (shown() - at(0f)) / (at(v) - at(0f))
                println("control $d at $i: speed $actual, expected $v")
                assertEquals(v, actual, v * .1f)
            }
        }
        step(512)
        assertEquals(start, tab(), 1f)
        c.onNodeWithText("Room 0").assertDoesNotExist()
    }

    @Test
    fun buttonPressHasNoUnanimatedScaleStep() {
        c.setContent {
            AkaitoTheme {
                Box(Modifier.fillMaxWidth().press {}) { Ink("Wide", Modifier.fillMaxWidth()) }
            }
        }
        c.waitForIdle()
        c.mainClock.autoAdvance = false
        val before = bounds("Wide").left
        c.onNodeWithText("Wide").performTouchInput { down(center) }
        step()
        val start = bounds("Wide").left
        step(96)
        val mid = bounds("Wide").left
        c.onNodeWithText("Wide").performTouchInput { cancel() }
        step(320)
        assertEquals("unanimated initial step", before, start, 1f)
        assertTrue(mid > start)
        assertEquals(before, bounds("Wide").left, 1f)
    }
}
