package com.loomis.mobile.ui.parts

import android.content.ClipData
import android.os.PersistableBundle
import androidx.compose.ui.platform.ClipEntry

/** `ClipDescription.EXTRA_IS_SENSITIVE`, which only Android 13 and later name; older ones ignore it. */
private const val SENSITIVE = "android.content.extra.IS_SENSITIVE"

internal actual fun secretClip(text: String): ClipEntry {
    val clip = ClipData.newPlainText("Loomis", text)
    clip.description.extras = PersistableBundle().apply { putBoolean(SENSITIVE, true) }
    return ClipEntry(clip)
}
