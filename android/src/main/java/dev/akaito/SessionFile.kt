package dev.akaito

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.*
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec as GcmParameters

// Deliberately no generated toString, JSON decoder diagnostics or reflection.
class Ticket(val server: String, val value: String, val expires: Long) {
    init {
        require(server == origin(server))
        require(value.isNotEmpty() && value.all { it in '!'..'~' && it != ';' })
    }

    val expired
        get() = expires <= System.currentTimeMillis()
}

private const val alias = "akaito.session"
private const val provider = "AndroidKeyStore"

private fun sessionKey(create: Boolean): SecretKey {
    val keys = KeyStore.getInstance(provider).apply { load(null) }
    if (!create) return checkNotNull(keys.getKey(alias, null) as? SecretKey)
    // Each new login replaces the old key, including any invalidated key.
    keys.deleteEntry(alias)
    val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, provider)
    generator.init(
        KeyGenParameterSpec.Builder(
                alias,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setUserAuthenticationRequired(false)
            .setKeySize(256)
            .build()
    )
    return generator.generateKey()
}

class SessionFile(private val file: File, private val key: (Boolean) -> SecretKey = ::sessionKey) {
    fun clear() {
        if (!file.delete() && file.exists()) {
            file.outputStream().close()
        }
    }

    fun save(ticket: Ticket) {
        clear()
        check(!ticket.expired && ticket.expires != Long.MAX_VALUE)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key(true))
        val plain = ByteArrayOutputStream()
        DataOutputStream(plain).use {
            it.writeUTF(ticket.server)
            it.writeUTF(ticket.value)
            it.writeLong(ticket.expires)
        }
        val encrypted = cipher.doFinal(plain.toByteArray())
        check(cipher.iv.size == 12)
        file.outputStream().use {
            it.write(cipher.iv)
            it.write(encrypted)
        }
    }

    fun read(): Ticket? {
        if (!file.exists()) return null
        try {
            check(file.length() in 29L..140000L)
            val bytes = file.readBytes()
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, key(false), GcmParameters(128, bytes, 0, 12))
            val input = DataInputStream(cipher.doFinal(bytes, 12, bytes.size - 12).inputStream())
            val ticket = Ticket(input.readUTF(), input.readUTF(), input.readLong())
            check(input.available() == 0)
            if (!ticket.expired) return ticket
            clear()
            return null
        } catch (e: Exception) {
            clear()
            throw IOException()
        }
    }
}
