package com.loomis.mobile.app

import android.annotation.SuppressLint
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.loomis.mobile.core.OwnCall
import com.loomis.mobile.core.Session
import com.loomis.mobile.core.Spot
import com.loomis.mobile.core.Stage
import com.loomis.mobile.core.Target
import com.loomis.mobile.ui.model.Show
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/** Keeps a call going with the screen off or another app in front, and shows it with Mute and Leave. */
class CallService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val app get() = application as LoomisApplication

    /** What Android was told this is for. It takes the microphone only while the app is in front. */
    private var kind = 0

    override fun onBind(intent: Intent?) = null

    override fun onCreate() {
        super.onCreate()
        NotificationManagerCompat.from(this).createNotificationChannel(
            NotificationChannel(CHANNEL, "Call in progress", NotificationManager.IMPORTANCE_LOW).apply { description = "While you are in a call" },
        )
        scope.launch {
            // Only what the notification shows.
            app.calling.own.map { it?.copy(alone = false, soundOff = false, watches = emptySet()) }.distinctUntilChanged().combine(app.screen.wanted, ::Pair).collect { (call, shares) ->
                if (call != null && call.runs) show(call, shares) else stop()
            }
        }
        ContextCompat.registerReceiver(this, locked, IntentFilter(Intent.ACTION_SCREEN_OFF), ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    private val locked = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = app.calling.locked()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            MUTE -> app.calling.own.value?.let { app.calling.mute(!it.muted)?.let(app.calling::say) }
            UNSHARE -> app.calling.hide(Show.Screen)
            LEAVE -> app.calling.leave()
        }
        return START_NOT_STICKY
    }

    /** Whoever closes the app wants its call, microphone and camera closed too. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        if (rootIntent?.component?.className == MainActivity::class.java.name) app.calling.leave()
    }

    private fun stop() {
        app.screen.end()
        app.screen.runs.value = false
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    @SuppressLint("MissingPermission")
    private fun show(call: OwnCall, shares: Boolean) {
        val notice = notice(call)
        val microphone = if (app.calling.sound.allowed) ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0
        val always = ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL or microphone
        val wanted = if (shares) always or ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION else always
        if (kind == wanted) {
            val shade = NotificationManagerCompat.from(this)
            if (shade.areNotificationsEnabled()) shade.notify(ID, notice)
            return
        }
        for (each in setOf(wanted, always, ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL)) {
            try {
                ServiceCompat.startForeground(this, ID, notice, each)
                kind = each
                app.screen.runs.value = each and ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION != 0
                return
            } catch (error: SecurityException) {
                Log.w("Loomis", "a call without the microphone or the screen in the background: ${error::class.simpleName}")
            } catch (error: IllegalStateException) {
                Log.w("Loomis", "a call is not kept going in the background: ${error::class.simpleName}")
            }
        }
    }

    private fun act(name: String) = PendingIntent.getService(this, 0, Intent(this, CallService::class.java).setAction(name), PendingIntent.FLAG_IMMUTABLE)

    private fun notice(call: OwnCall) = NotificationCompat.Builder(this, CHANNEL)
        .setSmallIcon(R.drawable.ic_call)
        .setColor(getColor(R.color.brand))
        .setContentTitle(call.name)
        .setContentText(
            when {
                call.held -> "Paused by a phone call"
                call.stage == Stage.Joining -> "Joining"
                call.stage == Stage.Reconnecting -> "Reconnecting"
                Show.Screen in call.shows -> "Everybody in the call sees your screen"
                call.muted -> "In the call, muted"
                else -> "In the call"
            },
        )
        .setContentIntent(open(call))
        .setOngoing(true)
        .setCategory(NotificationCompat.CATEGORY_CALL)
        .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
        .setStyle(NotificationCompat.CallStyle.forOngoingCall(Person.Builder().setName(call.name).build(), act(LEAVE)))
        .addAction(if (call.muted) R.drawable.ic_mic else R.drawable.ic_mic_off, if (call.muted) "Unmute" else "Mute", act(MUTE))
        .apply { if (Show.Screen in call.shows) addAction(R.drawable.ic_screen, "Unshare", act(UNSHARE)) }
        .apply { call.sinceMs?.let { setWhen(it).setShowWhen(true).setUsesChronometer(true) } }
        .build()

    private fun open(call: OwnCall): PendingIntent {
        val intent = Intent(this, MainActivity::class.java).setAction(call.channel)
        (app.loomis.session.value as? Session.SignedIn)?.let { intent.put(Target(it.workspace, spot = Spot.Call)) }
        return PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }

    override fun onDestroy() {
        unregisterReceiver(locked)
        scope.cancel()
        super.onDestroy()
    }

    private companion object {
        const val CHANNEL = "call"
        const val ID = 2
        const val MUTE = "mute"
        const val UNSHARE = "unshare"
        const val LEAVE = "leave"
    }
}
