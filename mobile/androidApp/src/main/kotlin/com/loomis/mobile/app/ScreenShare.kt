package com.loomis.mobile.app

import android.content.Intent
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/** Sharing the phone's screen. Android wants the person's yes each time, and then a service that says what it does, see [CallService]. */
internal class ScreenShare {
    private var yes: Intent? = null

    /** The service is to say that the screen is shared. */
    val wanted = MutableStateFlow(false)

    /** It has said so. */
    val runs = MutableStateFlow(false)

    fun allow(yes: Intent) {
        this.yes = yes
    }

    /** The person's yes, once Android lets it be used; null without one. */
    suspend fun begin(): Intent? {
        val given = yes ?: return null
        yes = null
        wanted.value = true
        if (withTimeoutOrNull(START_MS) { runs.first { it } } != null) return given
        end()
        return null
    }

    fun end() {
        wanted.value = false
    }

    private companion object {
        const val START_MS = 5_000L
    }
}
