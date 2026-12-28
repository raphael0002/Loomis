package com.loomis.mobile.app

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.MediaPlayer
import android.media.VolumeShaper
import android.os.VibrationEffect
import android.os.Vibrator
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.Person
import androidx.core.net.toUri
import com.loomis.mobile.app.Bell.Companion.ring
import com.loomis.mobile.core.RingPush
import com.loomis.mobile.core.Ringer
import com.loomis.mobile.core.Ringing
import com.loomis.mobile.core.ringPush
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** Lets the phone ring: by itself while the app shows who calls, and by Android's call notification otherwise. */
internal class Bell(private val app: LoomisApplication, private val ringer: Ringer, private val scope: CoroutineScope) {
    private val shade = NotificationManagerCompat.from(app)
    private var shown = emptySet<String>()
    private var tone: MediaPlayer? = null

    fun follow() {
        // What a process that was closed meanwhile left there.
        shade.activeNotifications.filter { it.id == ID }.forEach { shade.cancel(it.tag, ID) }
        scope.launch {
            combine(ringer.rings, ringer.inApp) { rings, inApp -> rings to inApp }.distinctUntilChanged().collect { (rings, inApp) ->
                show(if (inApp) emptyList() else rings)
                if (inApp && rings.any { !it.soft }) start() else stop()
            }
        }
    }

    @SuppressLint("MissingPermission")
    private fun show(rings: List<Ringing>) {
        val now = rings.associateBy { "${it.workspace} ${it.channel}" }
        (shown - now.keys).forEach { shade.cancel(it, ID) }
        if (shade.areNotificationsEnabled()) {
            channels()
            now.filterKeys { it !in shown }.forEach { (tag, ring) -> shade.notify(tag, ID, notice(ring)) }
        }
        shown = now.keys
    }

    private fun notice(ring: Ringing): Notification {
        val into = ring.into
        val open = PendingIntent.getActivity(app, 1, Intent(app, RingActivity::class.java).put(ring), FLAGS)
        val decline = PendingIntent.getBroadcast(app, 0, Intent(app, DeclineReceiver::class.java).put(ring), FLAGS)
        val builder = NotificationCompat.Builder(app, if (ring.soft) SOFT else LOUD)
            .setSmallIcon(R.drawable.ic_call)
            .setColor(app.getColor(R.color.brand))
            .setContentTitle(ring.by)
            .setContentText(if (into == null) "is calling you" else "invites you to $into")
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setOngoing(true)
            .setContentIntent(open)
            .setFullScreenIntent(open, true)
            // Also when this process is gone by then.
            .setTimeoutAfter((ring.until - System.currentTimeMillis()).coerceAtLeast(1))
            .setStyle(
                NotificationCompat.CallStyle.forIncomingCall(
                    Person.Builder().setName(ring.by).build(),
                    decline,
                    PendingIntent.getActivity(app, 2, Intent(app, RingActivity::class.java).put(ring).putExtra(ANSWER, true), FLAGS),
                ),
            )
        return builder.build().apply { if (!ring.soft) flags = flags or Notification.FLAG_INSISTENT }
    }

    private fun channels() {
        val calls = NotificationChannel(LOUD, "Calls", NotificationManager.IMPORTANCE_HIGH).apply {
            description = "When someone calls you"
            setSound(sound(R.raw.ringtone), RINGS)
            vibrationPattern = RHYTHM
            enableVibration(true)
        }
        val soft = NotificationChannel(SOFT, "Calls during a call", NotificationManager.IMPORTANCE_HIGH).apply {
            description = "When someone calls you while you are in another call"
            setSound(sound(R.raw.message), RINGS)
            enableVibration(false)
        }
        shade.createNotificationChannels(listOf(calls, soft))
    }

    /** By its name: Android keeps this for good, and the numbers change from version to version. */
    private fun sound(id: Int) = "android.resource://${app.packageName}/raw/${app.resources.getResourceEntryName(id)}".toUri()

    /** Softly at first. Android keeps it silent where the phone is. */
    @Suppress("DEPRECATION")
    private fun start() {
        if (tone != null) return
        tone = MediaPlayer.create(app, R.raw.ringtone, RINGS, 0)?.apply {
            isLooping = true
            createVolumeShaper(VolumeShaper.Configuration.Builder().setCurve(floatArrayOf(0f, 1f), floatArrayOf(0.25f, 1f)).setDuration(RISE_MS).build()).apply(VolumeShaper.Operation.PLAY)
            start()
        }
        app.getSystemService(Vibrator::class.java)?.vibrate(VibrationEffect.createWaveform(RHYTHM, 0), RINGS)
    }

    private fun stop() {
        tone?.release() ?: return
        tone = null
        app.getSystemService(Vibrator::class.java)?.cancel()
    }

    internal companion object {
        private const val ID = 3
        private const val LOUD = "calls"
        private const val SOFT = "calls-soft"
        private const val RISE_MS = 6_000L
        private const val FLAGS = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        const val ANSWER = "answer"

        /** The two phrases of the ringtone and its silence, as long together as the file. */
        private val RHYTHM = longArrayOf(0, 250, 150, 400, 600, 250, 150, 400, 1_800)
        private val RINGS = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build()
        private val NAMES = listOf("workspace", "channel", "user", "until", "by")

        /** The same words that push uses, so they are checked in one place. */
        private fun Intent.put(ring: Ringing) = setAction("${ring.workspace} ${ring.channel}").putExtra("workspace", ring.workspace).putExtra("channel", ring.channel)
            .putExtra("user", ring.user).putExtra("until", "${ring.until}").putExtra("by", ring.by)

        val Intent.ring: Ringing?
            get() = (ringPush(NAMES.mapNotNull { name -> getStringExtra(name)?.let { name to it } }.toMap() + ("kind" to "ring")) as? RingPush.Rings)?.ring
    }
}

/** Declines from the notification, also while the app is closed otherwise. */
class DeclineReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val ring = intent.ring ?: return
        val app = context.applicationContext as LoomisApplication
        val done = goAsync()
        app.scope.launch {
            withTimeoutOrNull(LIMIT_MS) { app.ringer.decline(ring) }
            done.finish()
        }
    }

    private companion object {
        /** Android gives ten seconds. */
        const val LIMIT_MS = 9_000L
    }
}
