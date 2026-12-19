package com.marsmelo

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Small settings store. The API key is sealed with a key that never leaves the Android Keystore. */
class Secrets(ctx: Context) {
    private val prefs = ctx.getSharedPreferences("marsmelo", Context.MODE_PRIVATE)

    fun get(name: String, def: String = ""): String = prefs.getString(name, def) ?: def
    fun put(name: String, value: String) = prefs.edit().putString(name, value).apply()

    var apiKey: String
        get() = prefs.getString("api_key_sealed", null)?.let { open(it) } ?: ""
        set(v) { prefs.edit().putString("api_key_sealed", if (v.isEmpty()) null else seal(v)).apply() }

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val g = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        g.init(KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
        return g.generateKey()
    }

    private fun seal(v: String): String {
        val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, key()) }
        val out = c.iv + c.doFinal(v.toByteArray())
        return Base64.encodeToString(out, Base64.NO_WRAP)
    }

    private fun open(s: String): String? = try {
        val b = Base64.decode(s, Base64.NO_WRAP)
        val c = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, b, 0, 12)) }
        String(c.doFinal(b, 12, b.size - 12))
    } catch (e: Exception) { null }

    companion object { private const val ALIAS = "marsmelo-api-key" }
}
