package dev.akaito

import android.content.Context
import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import javax.crypto.KeyGenerator
import okhttp3.*
import okhttp3.ResponseBody.Companion.toResponseBody
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLog

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], qualifiers = "en-w360dp-h760dp-mdpi")
class SessionTest {
    @get:Rule val c = createAndroidComposeRule<ComponentActivity>()
    private val prefs
        get() = c.activity.getSharedPreferences("connection", Context.MODE_PRIVATE)

    private val file
        get() = File(c.activity.noBackupFilesDir, "session")

    private val key = KeyGenerator.getInstance("AES").generateKey()
    private val store
        get() = SessionFile(file) { key }

    private val server = "https://one.example"
    private val secret = UUID.randomUUID().toString()
    private val first = UUID.randomUUID().toString()
    private val last = UUID.randomUUID().toString()
    @Volatile private var status = 200
    @Volatile private var expiry = "Max-Age=3600"
    @Volatile private var gate: CountDownLatch? = null
    @Volatile private var confirmations = 0
    @Volatile private var leaked = false
    @Volatile private var logout = false

    // Answer in process. No DNS, sockets or credentials.
    private val http =
        OkHttpClient.Builder()
            .addInterceptor { chain ->
                val request = chain.request()
                val path = request.url.encodedPath
                val cookie = request.header("Cookie")
                if (cookie != null && (request.url.host != "one.example" || path.contains("flows")))
                    leaked = true
                val response =
                    Response.Builder().request(request).protocol(Protocol.HTTP_1_1).message("test")
                var code = 200
                val body =
                    when {
                        path.endsWith("/login") -> """{"flow_id":"flow","csrf_token":"csrf"}"""
                        path.endsWith("/identify") -> "{}"
                        path.endsWith("/password") -> {
                            if (request.url.host != "one.example") throw IOException()
                            response.header(
                                "Set-Cookie",
                                "pyratite_session=$secret; Path=/; Secure; $expiry",
                            )
                            "{}"
                        }
                        path.endsWith("/logout") -> {
                            logout = true
                            throw IOException()
                        }
                        else -> {
                            if (cookie != "pyratite_session=$secret") throw IOException()
                            confirmations++
                            gate?.await(10, TimeUnit.SECONDS)
                            if (status == 0) throw IOException()
                            code = status
                            """{"identity_id":"$first","name":"Mina","workspaces":[{"name":"A","id":"$first","actor_id":"$first"},{"name":"B","id":"$last","actor_id":"$last"}]}"""
                        }
                    }
                response.code(code).body(body.toResponseBody()).build()
            }
            .build()

    private fun start(storage: SessionFile = store) =
        c.runOnIdle { Session(storage, prefs) { Api(it, http) } }

    private fun await(done: () -> Boolean) =
        c.waitUntil(5000) {
            shadowOf(Looper.getMainLooper()).idle()
            done()
        }

    private fun seed() = store.save(Ticket(server, secret, System.currentTimeMillis() + 60000))

    private fun login(session: Session) {
        await { !session.restoring }
        c.runOnIdle { session.login(server, "user", "password-marker") }
        await { !session.busy }
        assertNotNull(session.account)
    }

    @Test
    fun restartWaitsForConfirmationAndUsesLastWorkspace() {
        val session = start()
        login(session)
        val ticket = checkNotNull(store.read())
        assertTrue(ticket.expires - System.currentTimeMillis() in 3500000..3600000)
        c.runOnIdle { session.open(session.account!!.workspaces.last()) }
        val latch = CountDownLatch(1)
        gate = latch
        val restarted = start()
        c.setContent {
            AkaitoTheme {
                if (restarted.restoring) Restoring(restarted)
                else if (restarted.account == null) SignIn(restarted)
                else Picker(restarted, checkNotNull(restarted.account))
            }
        }
        await { confirmations == 2 }
        c.onNodeWithText("Sign in").assertDoesNotExist()
        assertNull(restarted.account)
        latch.countDown()
        await { restarted.room != null }
        assertEquals(last, restarted.room!!.workspace.id)
        assertFalse(prefs.all.toString().contains(secret))
        assertFalse(prefs.all.toString().contains("password-marker"))
        assertFalse(c.onRoot(useUnmergedTree = true).printToString().contains(secret))
        assertFalse(file.readText().contains(secret))
        assertFalse(
            ShadowLog.getLogs().any {
                it.msg.contains(secret) ||
                    it.throwable?.stackTraceToString()?.contains(secret) == true
            }
        )
        c.runOnIdle { restarted.logout() }
        await { logout && !file.exists() }
        assertNull(restarted.account)
    }

    @Test
    fun offlineAndServerErrorCanRetryOrSignOut() {
        seed()
        status = 0
        val session = start()
        c.setContent { AkaitoTheme { if (session.restoring) Restoring(session) } }
        await { session.unavailable }
        c.onNodeWithText("Can’t reach the server.").assertExists()
        status = 503
        c.onNodeWithText("Try again").performClick()
        await { confirmations == 2 && session.unavailable }
        assertTrue(store.read() != null)
        status = 200
        c.onNodeWithText("Try again").performClick()
        await { session.account != null }
        status = 0
        val again = start()
        await { again.unavailable }
        c.runOnIdle { again.logout() }
        await { logout && !file.exists() }
    }

    @Test
    fun rejectedSessionsAreDeleted() {
        for (code in listOf(401, 412)) {
            seed()
            status = code
            val session = start()
            await { session.error == Problem.Expired && !file.exists() }
            assertNull(session.account)
        }
    }

    @Test
    fun lateConfirmationCannotRestoreAfterLogout() {
        seed()
        val latch = CountDownLatch(1)
        gate = latch
        val session = start()
        await { confirmations == 1 }
        c.runOnIdle { session.logout() }
        latch.countDown()
        await { logout && http.dispatcher.runningCallsCount() == 0 }
        c.waitForIdle()
        assertFalse(session.restoring || file.exists())
        assertNull(session.account)
    }

    @Test
    fun failedStorageStillSignsIn() {
        seed()
        val session = start(SessionFile(file) { throw IOException() })
        login(session)
        assertTrue(session.takeWarning())
        assertFalse(session.takeWarning())
        assertFalse(file.exists())
    }

    @Test
    fun expiresDateAndAccountAndOriginChanges() {
        expiry = "Expires=Wed, 09 Jun 2038 10:18:14 GMT"
        val session = start()
        login(session)
        assertEquals(
            java.time.Instant.parse("2038-06-09T10:18:14Z").toEpochMilli(),
            store.read()!!.expires,
        )
        status = 401
        c.runOnIdle { session.login(server, "other", "password") }
        await { !session.busy }
        assertFalse(file.exists())
        seed()
        c.runOnIdle { session.login("https://two.example", "user", "password") }
        await { !session.busy }
        assertFalse(file.exists() || leaked)
    }

    @Test
    fun exactOriginIncludesSchemeAndPort() {
        val ticket = Ticket("http://localhost:8080", secret, System.currentTimeMillis() + 60000)
        for (other in
            listOf("https://localhost:8080", "http://localhost:8081", "http://127.0.0.1:8080")) {
            assertThrows(IllegalArgumentException::class.java) {
                kotlinx.coroutines.runBlocking { Api(other, http).restore(ticket) }
            }
        }
        assertEquals(0, confirmations)
    }

    @Test
    fun expiredAtStartupIsRemovedBeforeAnyRequest() {
        store.save(Ticket(server, secret, System.currentTimeMillis() + 500))
        Thread.sleep(550)
        val session = start()
        await { !session.restoring }
        assertFalse(file.exists())
        assertEquals(0, confirmations)
        assertNull(session.account)
    }

    @Test
    fun latePasswordLoginCannotSaveAfterLogout() {
        val latch = CountDownLatch(1)
        gate = latch
        val session = start()
        await { !session.restoring }
        c.runOnIdle { session.login(server, "user", "password") }
        await { confirmations == 1 }
        c.runOnIdle { session.logout() }
        latch.countDown()
        await { http.dispatcher.runningCallsCount() == 0 }
        c.waitForIdle()
        assertNull(session.account)
        assertFalse(session.busy || file.exists())
    }

    @Test
    fun activeSessionExpiresWithoutAnotherRequest() {
        expiry = "Max-Age=60; Expires=Wed, 09 Jun 2038 10:18:14 GMT"
        val session = start()
        login(session)
        shadowOf(Looper.getMainLooper()).idleFor(61, TimeUnit.SECONDS)
        await { session.error == Problem.Expired && !file.exists() }
        assertNull(session.account)
    }

    @Test
    fun noExpiryCannotBeSaved() {
        expiry = "HttpOnly"
        val session = start()
        login(session)
        assertTrue(session.takeWarning())
        assertFalse(file.exists())
    }

    @Test
    fun lostWorkspaceClearsStorage() {
        seed()
        val session = start()
        await { session.account != null }
        status = 404
        c.runOnIdle {
            session.open(session.account!!.workspaces.first())
            session.room!!.resume(true)
        }
        await { session.error == Problem.Expired && !file.exists() }
        assertNull(session.room)
    }
}
