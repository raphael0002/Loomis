package com.loomis.mobile.core

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import java.security.KeyStore
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** What Rust needs from the phone: a browser, and a place for secrets. */
internal class AndroidHost(
    context: Context,
    private val open: (Intent) -> Unit,
    private val sheet: (clientId: String, nonce: String) -> String?,
    private val onReply: (Long, String) -> Unit,
    private val onEvent: (String) -> Unit,
) : Host {
    private val screen = context.resources.displayMetrics
    private val store = context.getSharedPreferences("secrets", Context.MODE_PRIVATE)

    override fun reply(id: Long, reply: ByteArray) = onReply(id, reply.decodeToString())

    override fun event(event: ByteArray) = onEvent(event.decodeToString())

    /**
     * Opens the page as a sheet over the app, or as a whole page in a browser that has no sheets.
     * Throws when the phone has no browser, so Rust can say so at once.
     */
    override fun browse(url: String) {
        val uri = Uri.parse(url)
        if (uri.scheme != "https" && uri.scheme != "http") return
        val tab = Intent(Intent.ACTION_VIEW, uri)
            .putExtras(Bundle().apply { putBinder("android.support.customtabs.extra.SESSION", null) })
            .putExtra("androidx.browser.customtabs.extra.INITIAL_ACTIVITY_HEIGHT_PX", screen.heightPixels * SHEET_PERCENT / 100)
            .putExtra("androidx.browser.customtabs.extra.TOOLBAR_CORNER_RADIUS_DP", SHEET_CORNERS_DP)
        open(tab)
    }

    override fun googleSheet(clientId: String, nonce: String): String? = sheet(clientId, nonce)

    /** Throws when the phone's safe does not answer: what it holds may well be readable the next time. */
    @Synchronized
    override fun secret(key: String): String? {
        val kept = store.getString(key, null) ?: return null
        return try {
            val bytes = Base64.decode(kept, Base64.NO_WRAP)
            val cipher = Cipher.getInstance(CIPHER)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(TAG_BITS, bytes, 0, IV_BYTES))
            cipher.updateAAD(key.encodeToByteArray())
            cipher.doFinal(bytes, IV_BYTES, bytes.size - IV_BYTES).decodeToString()
        } catch (error: AEADBadTagException) {
            unreadable(key, error)
        } catch (error: KeyPermanentlyInvalidatedException) {
            unreadable(key, error)
        } catch (error: IllegalArgumentException) {
            unreadable(key, error)
        }
    }

    /** Throws when the phone will not keep it, so Rust learns the secret is not stored. */
    @Synchronized
    override fun keep(key: String, value: String?) {
        val edit = store.edit()
        if (value == null) {
            edit.remove(key)
        } else {
            val cipher = Cipher.getInstance(CIPHER)
            cipher.init(Cipher.ENCRYPT_MODE, key())
            cipher.updateAAD(key.encodeToByteArray())
            val sealed = cipher.iv + cipher.doFinal(value.encodeToByteArray())
            edit.putString(key, Base64.encodeToString(sealed, Base64.NO_WRAP))
        }
        check(edit.commit()) { "the phone did not save the change" }
    }

    /** The key was lost (a restored phone, say): the person signs in again. */
    private fun unreadable(key: String, error: Exception): String? {
        Log.w(TAG, "a kept secret could not be read: ${error::class.simpleName}")
        store.edit().remove(key).commit()
        return null
    }

    private fun key(): SecretKey {
        val keys = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (keys.getKey(ALIAS, null) as? SecretKey)?.let { return it }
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
        const val TAG = "Loomis"
        const val KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "loomis"
        const val CIPHER = "AES/GCM/NoPadding"
        const val IV_BYTES = 12
        const val TAG_BITS = 128

        /** Google and GitHub need the room above a keyboard. */
        const val SHEET_PERCENT = 85
        const val SHEET_CORNERS_DP = 16
    }
}
