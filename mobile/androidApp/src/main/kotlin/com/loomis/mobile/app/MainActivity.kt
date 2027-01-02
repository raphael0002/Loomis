package com.loomis.mobile.app

import android.app.UiModeManager
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.text.format.DateFormat
import android.view.View
import android.view.ViewGroup
import android.window.SplashScreenView
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.InternalComposeUiApi
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.compositionContext
import androidx.compose.ui.platform.createLifecycleAwareWindowRecomposer
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.Prefs
import com.loomis.mobile.ui.screens.LoomisApp
import com.loomis.mobile.ui.screens.Opening
import com.loomis.mobile.ui.theme.Look
import java.time.LocalDateTime
import java.util.TimeZone

class MainActivity : ComponentActivity() {
    private val app get() = application as LoomisApplication
    private val phone = AndroidPhone(this)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val store = getSharedPreferences("prefs", Context.MODE_PRIVATE)
        val prefs = Prefs({ store.getString(it, null) }, { key, value -> store.edit().putString(key, value).apply() })
        val still = Settings.Global.getFloat(contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f
        if (still) keepFades()
        // Only a new process opens with the mark; coming back to a running one goes straight in.
        val opening = if (app.opened) null else Opening()
        follow(opening)
        if (!app.opened) {
            val waits = prefs.voices.voices.map { it.made.path }
            AndroidPhone.folder(cacheDir).listFiles()?.filter { it.path !in waits }?.forEach { it.deleteRecursively() }
        }
        app.opened = true
        app.window = this
        // Made again after the phone was turned or the app was put away, it has been there already.
        if (savedInstanceState == null) intent.target?.let { app.tapped.value = it }
        setContent {
            val dark = when (prefs.look) {
                Look.System -> isSystemInDarkTheme()
                Look.Light -> false
                Look.Dark -> true
            }
            // Android puts its own bar icons back when the text size or theme of the phone changes.
            LaunchedEffect(dark, phone.light, LocalConfiguration.current) {
                val clear = Color.TRANSPARENT
                val bars = if (dark || phone.light) SystemBarStyle.dark(clear) else SystemBarStyle.light(clear, clear)
                enableEdgeToEdge(bars, bars)
            }
            LaunchedEffect(prefs.look) { tellPhone(prefs.look) }
            LoomisApp(app.loomis, app.calling, app.ringer, prefs, phone, app.tapped, reducedMotion = still, here = ::here, opening = opening, onShown = ::reportFullyDrawn)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.target?.let { app.tapped.value = it }
    }

    override fun onStart() {
        super.onStart()
        app.inFront = true
        app.calling.away(false)
        app.alerts.look()
        app.alerts.clear()
        app.updates.back()
    }

    override fun onStop() {
        app.inFront = false
        app.calling.away(true)
        super.onStop()
    }

    /**
     * Takes the phone's splash away as soon as the app has drawn.
     *
     * The phone first lays a copy of its splash over the app, and that copy loses the mark for some
     * frames. The app has drawn the same picture by then, so the copy is hidden the moment it comes.
     */
    private fun follow(opening: Opening?) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            opening?.uncovered = true
            return
        }
        (window.decorView as ViewGroup).setOnHierarchyChangeListener(object : ViewGroup.OnHierarchyChangeListener {
            override fun onChildViewAdded(parent: View, child: View) {
                if (child is SplashScreenView) child.visibility = View.INVISIBLE
            }

            override fun onChildViewRemoved(parent: View, child: View) = Unit
        })
        splashScreen.setOnExitAnimationListener {
            it.remove()
            opening?.uncovered = true
        }
    }

    /** The phone draws its splash before the app runs, so it has to know a look chosen here. */
    private fun tellPhone(look: Look) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
        getSystemService(UiModeManager::class.java).setApplicationNightMode(
            when (look) {
                Look.System -> UiModeManager.MODE_NIGHT_AUTO
                Look.Light -> UiModeManager.MODE_NIGHT_NO
                Look.Dark -> UiModeManager.MODE_NIGHT_YES
            },
        )
    }

    override fun onDestroy() {
        if (app.window === this) app.window = null
        super.onDestroy()
    }

    /**
     * With animations removed, Compose would skip fades too. The theme already lands every movement
     * at once then, so time runs normally here and only the fades are left.
     */
    @OptIn(InternalComposeUiApi::class)
    private fun keepFades() {
        val usual = object : MotionDurationScale {
            override val scaleFactor = 1f
        }
        val content = findViewById<ViewGroup>(android.R.id.content)
        content.compositionContext = content.createLifecycleAwareWindowRecomposer(usual, lifecycle)
    }

    private fun here(): Here {
        val now = LocalDateTime.now()
        return Here(now.toLocalDate().toEpochDay().toInt(), now.hour, DateFormat.is24HourFormat(this)) { it + TimeZone.getDefault().getOffset(it) }
    }
}
