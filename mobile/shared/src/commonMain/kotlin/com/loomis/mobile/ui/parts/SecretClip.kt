package com.loomis.mobile.ui.parts

import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import kotlinx.coroutines.launch

/** [text] for the clipboard, marked so that the phone does not show it. */
internal expect fun secretClip(text: String): ClipEntry

/** Copies a secret, and says that it did. */
@Composable
internal fun secretCopy(): (text: String, said: String) -> Unit {
    val actions = LocalActions.current
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    return { text, said ->
        scope.launch {
            clipboard.setClipEntry(secretClip(text))
            actions.say(said)
        }
    }
}
