package dev.akaito

import java.io.File
import java.io.IOException
import javax.crypto.KeyGenerator
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class SessionFileTest {
    @get:Rule val temp = TemporaryFolder()
    private val file
        get() = File(temp.root, "session")

    private val generator = KeyGenerator.getInstance("AES")
    private var key = generator.generateKey()

    private fun store() = SessionFile(file) { key }

    private val ticket =
        Ticket("https://example.com", "private-cookie-marker", System.currentTimeMillis() + 60000)

    @Test
    fun encryptedRestartAndRemoval() {
        store().save(ticket)
        val first = file.readBytes()
        assertFalse(first.decodeToString().contains(ticket.value))
        assertFalse(first.decodeToString().contains(ticket.server))
        val loaded = checkNotNull(store().read())
        assertFalse(loaded.toString().contains(ticket.value))
        assertTrue(ticket.value == loaded.value)
        assertEquals(ticket.server, loaded.server)
        assertEquals(ticket.expires, loaded.expires)
        store().save(ticket)
        assertFalse(file.readBytes().contentEquals(first))
        store().clear()
        assertNull(store().read())
    }

    @Test
    fun corruptMissingAndInvalidKeysDiscardCiphertext() {
        store().save(ticket)
        key = generator.generateKey()
        assertThrows(IOException::class.java) { store().read() }
        assertFalse(file.exists())
        store().save(ticket)
        file.appendBytes(byteArrayOf(0))
        assertThrows(IOException::class.java) { store().read() }
        assertFalse(file.exists())
        store().save(ticket)
        val failure =
            assertThrows(IOException::class.java) {
                SessionFile(file) { error(ticket.value) }.read()
            }
        assertFalse(failure.stackTraceToString().contains(ticket.value))
        assertFalse(file.exists())
    }
}
