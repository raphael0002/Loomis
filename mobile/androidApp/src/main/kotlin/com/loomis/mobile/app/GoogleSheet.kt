package com.loomis.mobile.app

import android.app.Activity
import android.util.Log
import androidx.credentials.CredentialManager
import androidx.credentials.GetCredentialRequest
import androidx.credentials.exceptions.GetCredentialCancellationException
import androidx.credentials.exceptions.GetCredentialException
import com.google.android.libraries.identity.googleid.GetSignInWithGoogleOption
import com.google.android.libraries.identity.googleid.GoogleIdTokenCredential
import com.google.android.libraries.identity.googleid.GoogleIdTokenParsingException
import kotlin.time.Duration.Companion.minutes
import kotlinx.coroutines.withTimeoutOrNull

/** The server's one-time number is good for as long. */
private val PATIENCE = 5.minutes

/**
 * Google's account sheet over [window], and what Google signs about the account picked there.
 *
 * Empty when the person closed it. Null where it cannot be shown: no Google services, no account, or
 * a build of the app that Google does not know.
 */
internal suspend fun askGoogle(window: Activity, clientId: String, nonce: String): String? {
    val option = GetSignInWithGoogleOption.Builder(clientId).setNonce(nonce).build()
    val request = GetCredentialRequest.Builder().addCredentialOption(option).build()
    return try {
        withTimeoutOrNull(PATIENCE) {
            val picked = CredentialManager.create(window).getCredential(window, request).credential
            GoogleIdTokenCredential.createFrom(picked.data).idToken
        } ?: ""
    } catch (error: GetCredentialException) {
        // Google also says "canceled" for an app whose signing key it does not know, once an account was picked.
        val closed = error is GetCredentialCancellationException && error.message?.contains("reauth failed") != true
        if (closed) "" else unavailable(error)
    } catch (error: GoogleIdTokenParsingException) {
        unavailable(error)
    }
}

private fun unavailable(error: Exception): String? {
    Log.w("Loomis", "no account sheet from Google: ${error::class.simpleName}")
    return null
}
