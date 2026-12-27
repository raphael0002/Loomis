package com.loomis.mobile.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat

/**
 * Keeps the app awake while the browser is in front of it for signing in.
 *
 * The browser ends at an address the core answers on this phone. Android freezes an app that is not
 * in front, and that last page would then load until the person comes back by themselves.
 */
class SignInService : Service() {
    override fun onBind(intent: Intent?) = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        NotificationManagerCompat.from(this).createNotificationChannel(
            NotificationChannel(CHANNEL, "Signing in", NotificationManager.IMPORTANCE_LOW).apply { description = "While your browser is open to sign in" },
        )
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        val notice = NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_notice)
            .setColor(getColor(R.color.brand))
            .setContentTitle("Finish signing in in your browser")
            .setContentIntent(open)
            .build()
        val kind = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE else 0
        try {
            ServiceCompat.startForeground(this, 1, notice, kind)
        } catch (error: IllegalStateException) {
            // The app left the front already. Signing in still ends once the person comes back.
            Log.w("Loomis", "not kept awake for signing in: ${error::class.simpleName}")
            stopSelf()
        }
        return START_NOT_STICKY
    }

    /** Android allows about three minutes. */
    override fun onTimeout(startId: Int) = stopSelf()

    private companion object {
        const val CHANNEL = "sign-in"
    }
}
