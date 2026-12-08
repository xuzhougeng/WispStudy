package com.wisp.study.android

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import com.wisp.study.remote.Pairing
import com.wisp.study.remote.encoded
import com.wisp.study.remote.parseJson
import com.wisp.study.remote.randomHex
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The pairing as the phone keeps it: sealed with an AES key of the Android Keystore that never leaves it (in the
 * phone's secure hardware where it has some), in the app's own preferences, which are kept out of every backup. On
 * another phone, or after the app's data is cleared, the pairing is gone and the computer pairs again.
 */
class PairingStore(context: Context) {
    private val prefs = context.getSharedPreferences("pairing", Context.MODE_PRIVATE)

    companion object {
        private const val KEY_ALIAS = "wisp-study-pairing"
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
    }

    private fun key(): SecretKey {
        val store = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        (store.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(KEY_ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build()
        )
        return generator.generateKey()
    }

    var pairing: Pairing?
        get() {
            val sealed = prefs.getString("sealed", null) ?: return null
            return try {
                val bytes = Base64.decode(sealed, Base64.NO_WRAP)
                val cipher = Cipher.getInstance("AES/GCM/NoPadding")
                cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes, 0, 12))
                Pairing.read(parseJson(cipher.doFinal(bytes, 12, bytes.size - 12)))
            } catch (_: Exception) {
                null
            }
        }
        set(value) {
            if (value == null) {
                prefs.edit().remove("sealed").apply()
                return
            }
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, key())
            val sealed = cipher.iv + cipher.doFinal(value.json().encoded().toByteArray(Charsets.UTF_8))
            prefs.edit().putString("sealed", Base64.encodeToString(sealed, Base64.NO_WRAP)).apply()
        }

    /** This phone's id, made once: the computer answers only the device that said `hello` first. */
    val deviceId: String
        get() = prefs.getString("device", null)?.takeIf { it.length == 32 } ?: randomHex().also { prefs.edit().putString("device", it).apply() }
}
