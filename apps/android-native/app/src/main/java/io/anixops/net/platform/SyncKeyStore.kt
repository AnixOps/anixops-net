package io.anixops.net.platform

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.io.FileOutputStream
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The sync data keys, one per vault (`docs/architecture/cloud-sync.md`). The Rust client makes them; each is wrapped
 * with an AES-GCM key that never leaves the Android Keystore and kept in [dir], the app's no-backup folder. A kept
 * key that cannot be unwrapped is an error, not a missing one.
 */
class SyncKeyStore(
    private val dir: File,
    /** The wrapping key; made when [create] and there is none, else null. Tests pass their own. */
    private val wrappingKey: (create: Boolean) -> SecretKey? = ::keystoreKey,
) {
    /** The key as base64, or null when none is kept for the vault. */
    fun load(vaultId: String): String? {
        val file = file(vaultId)
        if (!file.exists()) return null
        val sealed = file.readBytes()
        check(sealed.size > GCM_IV_LENGTH) { "the saved sync key is damaged" }
        val wrapping = checkNotNull(wrappingKey(false)) { "the Keystore key is gone" }
        val cipher = Cipher.getInstance(WRAP_TRANSFORMATION)
        cipher.init(Cipher.DECRYPT_MODE, wrapping, GCMParameterSpec(GCM_TAG_BITS, sealed, 0, GCM_IV_LENGTH))
        val key = cipher.doFinal(sealed, GCM_IV_LENGTH, sealed.size - GCM_IV_LENGTH)
        return Base64.getEncoder().encodeToString(key).also { key.fill(0) }
    }

    fun store(vaultId: String, keyBase64: String) {
        val file = file(vaultId)
        val cipher = Cipher.getInstance(WRAP_TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, checkNotNull(wrappingKey(true)) { "the Keystore key could not be made" })
        val key = Base64.getDecoder().decode(keyBase64)
        val sealed = cipher.iv + cipher.doFinal(key).also { key.fill(0) }
        val partial = File(dir, "${file.name}.tmp")
        FileOutputStream(partial).use { out ->
            out.write(sealed)
            out.fd.sync()
        }
        if (!partial.renameTo(file)) {
            partial.delete()
            throw IllegalStateException("the sync key could not be saved")
        }
    }

    /** Removing what is not there succeeds. */
    fun delete(vaultId: String) {
        val file = file(vaultId)
        check(file.delete() || !file.exists()) { "the sync key could not be removed" }
    }

    /** The identifier comes from the server, so it must not name a path. */
    private fun file(vaultId: String): File {
        require(VAULT_ID.matches(vaultId)) { "the sync vault identifier is not valid" }
        return File(dir, "sync-key-$vaultId.sealed")
    }

    private companion object {
        const val WRAP_TRANSFORMATION = "AES/GCM/NoPadding"
        const val GCM_IV_LENGTH = 12
        const val GCM_TAG_BITS = 128
        val VAULT_ID = Regex("[A-Za-z0-9-]{1,64}")
    }
}

private const val ANDROID_KEYSTORE = "AndroidKeyStore"
private const val SYNC_KEY_ALIAS = "anixops-net-sync-data-keys"
private const val WRAPPING_KEY_BITS = 256

private fun keystoreKey(create: Boolean): SecretKey? {
    val store = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
    (store.getKey(SYNC_KEY_ALIAS, null) as? SecretKey)?.let { return it }
    if (!create) return null
    val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
    generator.init(
        KeyGenParameterSpec.Builder(SYNC_KEY_ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(WRAPPING_KEY_BITS)
            .build(),
    )
    return generator.generateKey()
}
