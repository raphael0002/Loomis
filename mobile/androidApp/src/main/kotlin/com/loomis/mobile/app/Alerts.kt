package com.loomis.mobile.app

import android.Manifest.permission.POST_NOTIFICATIONS
import android.annotation.SuppressLint
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.BadParcelableException
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.edit
import com.google.android.gms.tasks.Task
import com.google.android.gms.tasks.Tasks
import com.google.firebase.FirebaseApp
import com.google.firebase.messaging.FirebaseMessaging
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Loomis
import com.loomis.mobile.core.News
import com.loomis.mobile.core.Session
import com.loomis.mobile.core.Target
import com.loomis.mobile.core.link
import com.loomis.mobile.core.target
import com.loomis.mobile.ui.parts.Alerts
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch

/**
 * Notifications for the whole app: one can come while no window is there.
 *
 * Google knows this phone only while someone is signed in and wants them. The address it gives goes to
 * the person's Loomis server, and is given up again with either.
 */
internal class AppAlerts(private val app: LoomisApplication) {
    private val store = app.getSharedPreferences("alerts", Context.MODE_PRIVATE)
    private val shade = NotificationManagerCompat.from(app)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var google: Task<*> = Tasks.forResult(null)

    /** This build names a Firebase project. */
    val possible = FirebaseApp.getApps(app).isNotEmpty()

    /** Null until the person was asked. */
    var wanted by mutableStateOf(if (store.contains(WANTED)) store.getBoolean(WANTED, false) else null)
        private set
    var allowed by mutableStateOf(shade.areNotificationsEnabled())
        private set

    /** Someone is signed in who wants them. Kept, so what still comes after signing out without a network is not shown. */
    var reached: Boolean
        get() = store.getBoolean(REACHED, false)
        private set(value) = store.edit { putBoolean(REACHED, value) }

    /** The permission was asked for once; Android may show its question no more. */
    var asked: Boolean
        get() = store.getBoolean(ASKED, false)
        set(value) = store.edit { putBoolean(ASKED, value) }

    fun follow(loomis: Loomis) {
        scope.launch {
            loomis.session.filterNotNull().map { (it as? Session.SignedIn)?.workspace }.distinctUntilChanged().collect {
                settle()
                if (app.inFront) clear()
            }
        }
    }

    fun want(on: Boolean) {
        wanted = on
        store.edit { putBoolean(WANTED, on) }
        settle()
    }

    /** The app came to the front, maybe from the phone's settings. What failed before is tried again. */
    fun look() {
        allowed = shade.areNotificationsEnabled()
        settle()
    }

    /** Makes it so, whatever was before: the core and the library skip what is done already. */
    // The server sends to this kind of address. Google keeps it working beside its newer kind.
    @Suppress("DEPRECATION")
    private fun settle() {
        val session = app.loomis.session.value ?: return
        if (!possible || (session is Session.SignedIn && wanted == null)) return
        if (session is Session.SignedIn && wanted == true && allowed) {
            reached = true
            channels()
            ask { it.token }.addOnSuccessListener(::moved)
        } else {
            reached = false
            shade.cancelAll()
            tell(null)
            ask { it.deleteToken() }
        }
    }

    /** One at a time: asked for while the old address is being given up, Google would hand out that one. */
    private fun <T> ask(step: (FirebaseMessaging) -> Task<T>): Task<T> =
        google.continueWithTask { step(FirebaseMessaging.getInstance()) }.also { google = it }

    private fun tell(token: String?) {
        scope.launch { app.loomis.call(Call.Push(token)) }
    }

    /** Google gave this phone an address, or another one. */
    fun moved(token: String) {
        if (reached) tell(token)
    }

    @SuppressLint("MissingPermission")
    fun show(news: News) {
        if (!reached || news.about.workspace == shown || !shade.areNotificationsEnabled()) return
        channels()
        val open = Intent(app, MainActivity::class.java).setAction(news.id).put(news.about)
        val tap = PendingIntent.getActivity(app, 0, open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val notice = NotificationCompat.Builder(app, if (news.chat) MESSAGES else INBOX)
            .setSmallIcon(R.drawable.ic_notice)
            .setColor(app.getColor(R.color.brand))
            .setContentTitle(news.text)
            .setCategory(if (news.chat) NotificationCompat.CATEGORY_MESSAGE else NotificationCompat.CATEGORY_SOCIAL)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setContentIntent(tap)
            .setAutoCancel(true)
            .addExtras(Bundle().apply { putString(WORKSPACE, news.about.workspace) })
            .build()
        // Sent twice, it stays one.
        shade.notify(news.id, 0, notice)
    }

    /** The workspace in front, which shows what is new itself. Others do not. */
    private val shown get() = if (app.inFront) (app.loomis.session.value as? Session.SignedIn)?.workspace else null

    fun clear() {
        val here = shown ?: return
        shade.activeNotifications.filter { it.notification.extras.getString(WORKSPACE) == here }.forEach { shade.cancel(it.tag, it.id) }
    }

    private fun channels() = shade.createNotificationChannels(
        listOf(
            NotificationChannel(INBOX, "Inbox", NotificationManager.IMPORTANCE_HIGH).apply { description = "What happens on your tasks and timesheets" },
            NotificationChannel(MESSAGES, "Messages", NotificationManager.IMPORTANCE_HIGH).apply { description = "Direct messages and channels you follow" },
        ),
    )

    private companion object {
        const val WANTED = "wanted"
        const val REACHED = "reached"
        const val ASKED = "asked"
        const val INBOX = "inbox"
        const val MESSAGES = "messages"
    }
}

/** Asks for the permission, which only a window can. Made with the activity, as [AndroidPhone] is. */
internal class AndroidAlerts(private val activity: ComponentActivity, private val alerts: () -> AppAlerts) : Alerts {
    private val refusedOnce get() = activity.shouldShowRequestPermissionRationale(POST_NOTIFICATIONS)
    private var before = false
    private val question = activity.registerForActivityResult(RequestPermission()) { yes ->
        // Refused twice, Android shows its question no more, and only its settings can say yes.
        val unseen = !yes && alerts().asked && !before && !refusedOnce
        alerts().asked = true
        alerts().look()
        alerts().want(yes || unseen)
        if (unseen) settings()
    }

    override val on get() = alerts().wanted == true && alerts().allowed
    override val unasked get() = alerts().wanted == null

    override fun turn(on: Boolean) = when {
        !on || alerts().allowed -> alerts().want(on)
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU -> {
            before = refusedOnce
            question.launch(POST_NOTIFICATIONS)
        }
        else -> {
            alerts().want(true)
            settings()
        }
    }

    private fun settings() =
        activity.startActivity(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName))
}

private const val WORKSPACE = "workspace"
private const val TASK = "task"
private const val CHANNEL = "channel"
private const val THREAD = "thread"
private const val SPOT = "spot"
private const val DAY = "day"
private const val SUBSCRIPTIONS = "subscriptions"

internal fun Intent.put(about: Target) =
    putExtra(WORKSPACE, about.workspace).putExtra(TASK, about.task).putExtra(CHANNEL, about.channel).putExtra(THREAD, about.thread)
        .putExtra(SPOT, about.spot?.word).putExtra(DAY, about.day).putExtra(SUBSCRIPTIONS, about.subscriptions)

/** The page a tapped notification or link leads to. Opened again from the list of recent apps, it is an old one. */
internal val Intent.target: Target?
    get() = if (flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) null
    else if (action == Intent.ACTION_VIEW) dataString?.let(::link)
    else try {
        target(getStringExtra(WORKSPACE), getStringExtra(TASK), getStringExtra(CHANNEL), getStringExtra(THREAD), getStringExtra(SPOT), getIntExtra(DAY, -1).takeIf { it >= 0 }, getStringExtra(SUBSCRIPTIONS))
    } catch (_: BadParcelableException) {
        // Any app can open this one, with extras only it knows.
        null
    }
