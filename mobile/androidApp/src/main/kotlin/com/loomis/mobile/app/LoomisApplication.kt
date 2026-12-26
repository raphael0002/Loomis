package com.loomis.mobile.app

import android.app.Activity
import android.app.Application
import android.content.Intent
import com.loomis.mobile.core.Loomis
import com.loomis.mobile.core.RustLoomis

/** Holds the one connection to the core, which opens once per process and outlives the screens. */
class LoomisApplication : Application() {
    /** The window in use. The browser opens on top of it, which is what lets [comeBack] close it again. */
    @Volatile
    var window: Activity? = null

    /** This process has shown a window before. */
    var opened = false

    val loomis: Loomis by lazy { RustLoomis(this, ::browse, signedIn = ::comeBack) }

    private fun browse(tab: Intent) = window?.startActivity(tab) ?: startActivity(tab.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))

    /** Closes the browser tab after signing in. Where Android forbids this, its page says to go back. */
    private fun comeBack() = startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
}
