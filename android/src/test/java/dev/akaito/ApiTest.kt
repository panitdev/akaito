package dev.akaito

import com.sun.net.httpserver.HttpServer
import java.net.InetSocketAddress
import java.util.UUID
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class ApiTest {
    @Test
    fun validateOrigins() {
        assertEquals("https://example.com", origin("https://example.com/"))
        assertEquals("http://127.0.0.1:1234", origin("http://127.0.0.1:1234"))
        listOf(
                "http://example.org",
                "https://x@y.test",
                "https://x.test/../",
                "https://x/?",
                "https://x/#",
                "http://localhost.example.com",
            )
            .forEach { assertThrows(IllegalArgumentException::class.java) { origin(it) } }
    }

    @Test
    fun unicodeMentionsAndEventCursors() {
        val owner = Actor("person", "human", "Mina")
        val m =
            Message("id", owner, owner, "🦉 @old hi", null, "none", listOf(Mention(2, 6, "한별")), 0)
        assertEquals("🦉 @한별 hi", m.text())
        val page = Events((1L..300L).map { Record(it, Event("usage")) }, 300)
        val state =
            Progress(lost = true)
                .append(page, emptyList())
                .append(
                    Events(
                        listOf(
                            page.items.last(),
                            Record(301, Event("turn_started", can_steer = true)),
                        ),
                        301,
                    ),
                    emptyList(),
                )
        assertEquals(300, state.events.size)
        assertEquals(2L, state.events.first().seq)
        assertTrue(state.lost && state.canSteer == true)
    }

    @Test
    fun sessionBoundariesAndRetry() = runBlocking {
        val server = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0)
        val base = "http://127.0.0.1:" + server.address.port
        val workspace = UUID.randomUUID().toString()
        val who = UUID.randomUUID().toString()
        val keys = mutableListOf<String>()
        val paths = mutableListOf<String>()
        server.createContext("/") { exchange ->
            val path = exchange.requestURI.path
            paths.add(path)
            val headers = exchange.requestHeaders
            val body = exchange.requestBody.bufferedReader().readText()
            val valid =
                if (exchange.requestMethod == "POST")
                    headers.getFirst("X-Pyratite-CSRF") == "1" && headers.getFirst("Origin") == base
                else true
            val (code, text) =
                when {
                    !valid -> 403 to ""
                    path.endsWith("/login") -> 200 to """{"flow_id":"flow","csrf_token":"token"}"""
                    path.endsWith("/identify") -> 200 to "{}"
                    path.endsWith("/password") && body.contains("redirect") -> {
                        exchange.responseHeaders.add("Location", "$base/stolen")
                        307 to ""
                    }
                    path.endsWith("/password") && body.contains("correct") -> {
                        exchange.responseHeaders.add(
                            "Set-Cookie",
                            "pyratite_session=secret; Path=/; Secure; HttpOnly",
                        )
                        200 to "{}"
                    }
                    headers.getFirst("Cookie") != "pyratite_session=secret" -> 401 to ""
                    path == "/api/session" ->
                        200 to
                            """{"identity_id":"$who","name":"Mina","workspaces":[{"name":"Studio","id":"$workspace","actor_id":"$who"}]}"""
                    path == "/api/workspaces/$workspace/actions" &&
                        headers.getFirst("X-Akaito-Expected-Identity") == who -> {
                        keys.add(headers.getFirst("Idempotency-Key"))
                        if (keys.size == 1) 500 to "" else 412 to ""
                    }
                    path.endsWith("/departments") -> 404 to ""
                    else -> 401 to ""
                }
            exchange.sendResponseHeaders(code, text.length.toLong())
            exchange.responseBody.use { it.write(text.toByteArray()) }
        }
        server.start()
        try {
            for ((password, status) in listOf("wrong" to 401, "redirect" to 307)) {
                val error = runCatching { Api(base).login("mina", password) }.exceptionOrNull()
                assertEquals(status, (error as Rejected).status)
            }
            assertFalse(paths.contains("/stolen"))
            val api = Api(base)
            val owned = api.login("mina", "correct").workspaces.single()
            assertThrows(IllegalArgumentException::class.java) {
                api.select(owned.copy(id = UUID.randomUUID().toString()))
            }
            api.select(owned)
            val action = payload("action" to "chat")
            assertTrue(runCatching { api.act(action) }.exceptionOrNull() is Rejected)
            assertTrue(runCatching { api.act(action) }.exceptionOrNull() is SessionEnded)
            assertEquals(2, keys.size)
            assertEquals(keys.first(), keys.last())
            assertTrue(runCatching { api.index() }.exceptionOrNull() is SessionEnded)
        } finally {
            server.stop(0)
        }
    }
}
