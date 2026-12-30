package com.loomis.mobile.ui.parts

import android.view.WindowManager.LayoutParams.FLAG_SECURE
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.window.DialogWindowProvider

@Composable
internal actual fun KeepOffPictures() {
    val view = LocalView.current
    DisposableEffect(view) {
        val sheet = generateSequence(view.parent) { it.parent }.filterIsInstance<DialogWindowProvider>().firstOrNull()?.window
        sheet?.addFlags(FLAG_SECURE)
        onDispose { sheet?.clearFlags(FLAG_SECURE) }
    }
}
