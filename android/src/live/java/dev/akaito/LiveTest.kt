package dev.akaito

import java.io.File
import javax.crypto.KeyGenerator
import kotlinx.coroutines.*
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class LiveTest {
    @get:Rule val temp = TemporaryFolder()

    @Test
    fun ownerAndFakeDaemon() = runBlocking {
        val first = Api(requireNotNull(System.getenv("AKAITO_NATIVE_URL")))
        val account =
            first.login(
                requireNotNull(System.getenv("AKAITO_NATIVE_USER")),
                requireNotNull(System.getenv("AKAITO_NATIVE_PASSWORD")),
            )
        val workspace = account.workspaces.single()
        val key = KeyGenerator.getInstance("AES").generateKey()
        val file = File(temp.root, "session")
        val ticket = checkNotNull(first.ticket)
        assertTrue(ticket.expires < Long.MAX_VALUE)
        SessionFile(file) { key }.save(ticket)
        assertFalse(file.readText().contains(ticket.value))
        val saved = checkNotNull(SessionFile(file) { key }.read())
        val api = Api(saved.server)
        assertEquals(account, api.restore(saved))
        api.select(workspace)
        try {
            withTimeout(90_000) {
                val dept = api.index().departments.single()
                val sent =
                    api.act(
                        payload(
                            "action" to "chat",
                            "department_id" to dept.id,
                            "body" to "Please check reconnects.",
                        )
                    )
                val home = api.detail(dept.id)
                assertEquals(
                    workspace.actor_id,
                    home.thread.messages.items.single { it.id == sent.message_id }.actor.id,
                )
                val issue = until {
                    api.index().issues.singleOrNull()?.takeIf { it.latest_run != null }
                }
                assertEquals(dept.coordinator.id, issue.opened_by.id)
                assertEquals(workspace.actor_id, issue.initiated_by.id)
                suspend fun latest() = api.detail(dept.id, issue.id).thread.attempts.items.last()
                val worker = latest()
                assertEquals("worker", worker.actor.kind)
                assertEquals(workspace.actor_id, worker.initiated_by.id)
                var log = Progress()
                val approval = until {
                    log = api.progress(worker.id, log)
                    log.approvals.singleOrNull()
                }
                assertTrue(approval.matches(worker, dept.id, issue.id))
                assertTrue(log.events.any { it.event.type == "request_pending" })
                assertEquals(workspace.actor_id, api.decide(approval, "allow_once").decided_by)
                until {
                    log = api.progress(worker.id, log)
                    latest().takeIf {
                        it.status == "running" &&
                            log.events.any { r -> r.event.type == "text_delta" }
                    }
                }
                api.act(payload("action" to "stop_run", "target_run_id" to worker.id))
                until { latest().takeIf { it.status == "canceled" } }
                val next = api.act(payload("action" to "start_issue", "issue_id" to issue.id))
                assertNotEquals(worker.id, next.run_id)
                val finished = until {
                    latest().takeIf { it.id == next.run_id && it.status == "succeeded" }
                }
                assertEquals(worker.actor.id, finished.actor.id)
                assertTrue(
                    api.detail(dept.id, issue.id).thread.messages.items.any {
                        it.actor.id == worker.actor.id
                    }
                )
            }
        } finally {
            api.logout()
        }
    }

    private suspend fun <T : Any> until(read: suspend () -> T?): T {
        while (true) {
            read()?.let {
                return it
            }
            delay(200)
        }
    }
}
