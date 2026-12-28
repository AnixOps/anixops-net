package io.anixops.net.platform

import java.io.File
import java.util.Base64
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** The sync data keys at rest, with a plain AES key in place of the Keystore's. */
class SyncKeyStoreTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val wrapping: SecretKey = KeyGenerator.getInstance("AES").apply { init(256) }.generateKey()
    private val key = Base64.getEncoder().encodeToString(ByteArray(32) { 7 })

    @Test
    fun aKeyIsWrappedReadBackAndRemoved() {
        val store = SyncKeyStore(folder.root) { wrapping }
        assertNull(store.load("ab12"))
        store.store("ab12", key)
        val sealed = File(folder.root, "sync-key-ab12.sealed").readBytes()
        assertFalse(String(sealed, Charsets.ISO_8859_1).contains("\u0007".repeat(32)))
        assertEquals(key, store.load("ab12"))
        assertNull(store.load("cd34"))
        store.delete("ab12")
        store.delete("ab12")
        assertNull(store.load("ab12"))
    }

    @Test
    fun aKeptKeyThatCannotBeUnwrappedIsAnError() {
        SyncKeyStore(folder.root) { wrapping }.store("ab12", key)
        val gone = SyncKeyStore(folder.root) { null }
        assertThrows(IllegalStateException::class.java) { gone.load("ab12") }
        assertThrows(IllegalStateException::class.java) { gone.store("cd34", key) }
        File(folder.root, "sync-key-ab12.sealed").writeBytes(byteArrayOf(1, 2, 3))
        assertThrows(IllegalStateException::class.java) { SyncKeyStore(folder.root) { wrapping }.load("ab12") }
    }

    @Test
    fun anIdentifierThatNamesAPathIsRefused() {
        val store = SyncKeyStore(folder.root) { wrapping }
        assertThrows(IllegalArgumentException::class.java) { store.store("../ab12", key) }
        assertThrows(IllegalArgumentException::class.java) { store.load("") }
    }
}
