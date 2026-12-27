package com.loomis.mobile.app

import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import com.loomis.mobile.core.news

/** Android starts it when something arrives, also while the app is closed. */
class PushService : FirebaseMessagingService() {
    private val alerts get() = (application as LoomisApplication).alerts

    override fun onMessageReceived(message: RemoteMessage) {
        news(message.data)?.let(alerts::show)
    }

    @Suppress("OVERRIDE_DEPRECATION")
    override fun onNewToken(token: String) = alerts.moved(token)
}
