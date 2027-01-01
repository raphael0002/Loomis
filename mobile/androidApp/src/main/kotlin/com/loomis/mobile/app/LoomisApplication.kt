package com.loomis.mobile.app

import android.app.Activity
import android.app.Application
import android.content.Intent
import android.util.Log
import androidx.core.content.edit
import com.loomis.mobile.core.CallChoices
import com.loomis.mobile.core.Calling
import com.loomis.mobile.core.Loomis
import com.loomis.mobile.core.RingBook
import com.loomis.mobile.core.Ringer
import com.loomis.mobile.core.RustLoomis
import com.loomis.mobile.core.Target
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking

/** Holds the one connection to the core, which opens once per process and outlives the screens. */
class LoomisApplication : Application() {
    /** The window in use. The browser opens on top of it, which is what lets [comeBack] close it again. */
    @Volatile
    var window: Activity? = null

    /** This process has shown a window before. */
    var opened = false

    /** A window is in front, and shows what is new itself. */
    @Volatile
    var inFront = false

    internal val screen = ScreenShare()

    /** The page a notification was tapped for, until it is open. */
    val tapped = MutableStateFlow<Target?>(null)

    internal val alerts by lazy { AppAlerts(this) }
    val loomis: Loomis by lazy { RustLoomis(this, ::browse, ::googleSheet, ::signInEnded).also(alerts::follow) }

    internal val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    internal val updates by lazy { AppUpdates(this, scope) }

    /** Also while no window is there: a call goes on, and one can ring. Made on the main thread. */
    val calling: Calling by lazy {
        val store = getSharedPreferences("calls", MODE_PRIVATE)
        val sound = CallSound(this, scope)
        val choices = CallChoices({ store.getString(it, null) }, { key, value -> store.edit { putString(key, value) } })
        Calling(loomis, scope, choices, sound, line = { LiveLine(this, screen) }).also {
            sound.follow(it)
            keep(it)
        }
    }
    val ringer: Ringer by lazy {
        val store = getSharedPreferences("rings", MODE_PRIVATE)
        val book = RingBook(store.getStringSet(STOPPED, null).orEmpty()) { stopped -> store.edit { putStringSet(STOPPED, stopped) } }
        Ringer(loomis, calling, scope, book).also { scope.launch { Bell(this@LoomisApplication, it, scope).follow() } }
    }

    /** Android stops an app without a window soon, unless it says that a call goes on. */
    private fun keep(calling: Calling) = scope.launch {
        calling.own.map { it.runs }.distinctUntilChanged().filter { it }.collect {
            try {
                startService(Intent(this@LoomisApplication, CallService::class.java))
            } catch (error: IllegalStateException) {
                Log.w("Loomis", "a call is not kept going in the background: ${error::class.simpleName}")
            }
        }
    }

    /** Only signing in opens the browser from the core. */
    private fun browse(tab: Intent) {
        try {
            startService(Intent(this, SignInService::class.java))
        } catch (error: IllegalStateException) {
            // The app is not in front any more. Signing in still ends once the person comes back.
            Log.w("Loomis", "not kept awake for signing in: ${error::class.simpleName}")
        }
        // Browsers show a sheet only to a window that waits for a result. What it says is not used:
        // some answer at once, and signing in ends when the core says so.
        window?.startActivityForResult(tab, 0) ?: startActivity(tab.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    /** Called on a thread of the core's that may wait for the person. */
    private fun googleSheet(clientId: String, nonce: String): String? {
        val over = window ?: return null
        return runBlocking(Dispatchers.Main) { askGoogle(over, clientId, nonce) }
    }

    /** Closes the browser tab after signing in. Where Android forbids this, its page says to go back. */
    private fun signInEnded(signedIn: Boolean) {
        if (signedIn) startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        stopService(Intent(this, SignInService::class.java))
    }

    private companion object {
        const val STOPPED = "stopped"
    }
}
