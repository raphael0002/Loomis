package com.loomis.mobile.app

import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import com.loomis.mobile.core.news
import com.loomis.mobile.core.ringPush
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking

/** Android starts it when something arrives, also while the app is closed. */
class PushService : FirebaseMessagingService() {
    private val app get() = application as LoomisApplication
    private val alerts get() = app.alerts

    override fun onMessageReceived(message: RemoteMessage) {
        news(message.data, ::subscription)?.let(alerts::show)
        val ring = ringPush(message.data) ?: return
        // Here until it rings: Android may stop the app once this returns.
        if (alerts.reached) runBlocking(Dispatchers.Main) { app.ringer.heard(ring) }
    }

    /** What the Inbox of the open app calls it. */
    private fun subscription(id: String) = app.loomis.inbox.value?.items?.firstNotNullOfOrNull { item -> item.renewal?.takeIf { it.subscription == id }?.name }

    @Suppress("OVERRIDE_DEPRECATION")
    override fun onNewToken(token: String) = alerts.moved(token)
}
