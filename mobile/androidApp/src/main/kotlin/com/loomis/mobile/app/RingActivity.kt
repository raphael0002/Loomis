package com.loomis.mobile.app

import android.app.KeyguardManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.key
import com.loomis.mobile.app.Bell.Companion.ring
import com.loomis.mobile.ui.parts.Prefs
import com.loomis.mobile.ui.screens.RingScreen

/** A call over the lock screen, which shows who calls and nothing else of Loomis. */
class RingActivity : ComponentActivity() {
    private val app get() = application as LoomisApplication
    private val guard get() = getSystemService(KeyguardManager::class.java)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setShowWhenLocked(true)
            setTurnScreenOn(true)
        } else {
            @Suppress("DEPRECATION")
            window.addFlags(WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON)
        }
        enableEdgeToEdge()
        show(intent, savedInstanceState == null)
    }

    /** Another call while this one is still here. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        show(intent, true)
    }

    private fun show(intent: Intent, fresh: Boolean) {
        val ring = intent.ring ?: return finish()
        val answers = fresh && intent.getBooleanExtra(Bell.ANSWER, false)
        app.ringer.again(ring)
        if (answers && !guard.isKeyguardLocked) {
            app.ringer.answer(ring)
            return open()
        }
        val store = getSharedPreferences("prefs", Context.MODE_PRIVATE)
        val prefs = Prefs({ store.getString(it, null) }, { key, value -> store.edit().putString(key, value).apply() })
        val still = Settings.Global.getFloat(contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
        setContent {
            key(ring, answers) { RingScreen(ring, app.calling, app.ringer, answers, prefs, still, ::unlock, ::finish) }
        }
    }

    private fun open() {
        startActivity(Intent(this, MainActivity::class.java))
        finish()
    }

    private fun unlock() {
        if (!guard.isKeyguardLocked) return open()
        guard.requestDismissKeyguard(this, object : KeyguardManager.KeyguardDismissCallback() {
            override fun onDismissSucceeded() = open()
        })
    }
}
