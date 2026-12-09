package dev.farloop.android

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.util.Log
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Where the engine's state is kept between launches. It holds this phone's private key and
 * its pairings, so the file is sealed with AES-GCM under a key that lives in the Android
 * Keystore and cannot be read out of it. The file sits in the directory that is never
 * backed up or copied to another device.
 */
internal class Vault(context: Context) {
    private val file = AtomicFile(File(context.noBackupFilesDir, "phone.sealed"))

    /** The stored state, or null when there is none or it can no longer be opened. */
    fun load(): String? {
        if (!file.baseFile.exists()) return null
        return try {
            val sealed = file.readFully()
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, sealed, 0, NONCE_BYTES))
            cipher.updateAAD(LABEL)
            String(cipher.doFinal(sealed, NONCE_BYTES, sealed.size - NONCE_BYTES), Charsets.UTF_8)
        } catch (error: Exception) {
            // A lost key (some devices drop keys when the lock screen changes) or a damaged
            // file. The phone starts over and pairs again.
            Log.w(TAG, "the stored state could not be opened: ${error.javaClass.simpleName}")
            null
        }
    }

    fun store(state: String): Boolean {
        return try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            // The Keystore picks a fresh random nonce for every encryption.
            cipher.init(Cipher.ENCRYPT_MODE, key())
            cipher.updateAAD(LABEL)
            val sealed = cipher.iv + cipher.doFinal(state.toByteArray(Charsets.UTF_8))
            val stream = file.startWrite()
            try {
                stream.write(sealed)
                file.finishWrite(stream)
            } catch (error: Exception) {
                file.failWrite(stream)
                throw error
            }
            true
        } catch (error: Exception) {
            Log.w(TAG, "the state could not be stored: ${error.javaClass.simpleName}")
            false
        }
    }

    private fun key(): SecretKey {
        val keystore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (keystore.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE).run {
            init(spec)
            generateKey()
        }
    }

    private companion object {
        const val TAG = "Farloop"
        const val KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "farloop.phone-state"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val NONCE_BYTES = 12
        const val TAG_BITS = 128
        // Bound into the seal, so the file opens only as what it is.
        val LABEL = "farloop phone state v1".toByteArray(Charsets.UTF_8)
    }
}
