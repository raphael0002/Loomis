package com.loomis.mobile.ui.parts

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.Reply
import kotlinx.serialization.KSerializer


/** Keeps what a form holds when Android ends the app in the back. */
fun <T> jsonSaver(shape: KSerializer<T>): Saver<T, String> =
    Saver({ LoomisJson.encodeToString(shape, it) }, { LoomisJson.decodeFromString(shape, it) })

/** Sends one thing at a time: a second tap does nothing until the first has its answer. */
@Stable
class Once(private val actions: Actions) {
    var busy by mutableStateOf(false)
        private set

    fun send(call: Call, done: String? = null, failed: () -> Unit = {}, then: (Reply) -> Unit) {
        if (busy) return
        busy = true
        actions.send(
            call,
            done,
            failed = {
                busy = false
                failed()
            },
        ) {
            busy = false
            then(it)
        }
    }
}

@Composable
fun rememberOnce(): Once {
    val actions = LocalActions.current
    return remember(actions) { Once(actions) }
}

/**
 * Text edited where it stands. Only the person's own change against [base] is saved, so a field
 * that was only touched never undoes what someone else wrote meanwhile.
 */
@Stable
internal class Edit(typed: String, private var base: String, refused: Boolean = false) {
    val words = TextFieldState(typed)

    /** The app said no: the words stay here and are not saved. */
    var refused by mutableStateOf(refused)
        private set

    val typed: String get() = words.text.toString()
    private val changed: Boolean get() = typed.trim() != base.trim()

    /** The app has [value] now. Words being typed or not saved yet stay. */
    fun arrived(value: String) {
        if (typed.trim() == value.trim()) refused = false else if (changed) return else words.setTextAndPlaceCursorAtEnd(value)
        base = value
    }

    /** What to save as the person leaves. A field that [needs] words shows its old ones when left empty. */
    fun left(value: String, needs: Boolean): String? {
        if (changed && !(needs && typed.isBlank())) return typed.trim()
        discard(value)
        return null
    }

    fun saved(text: String) {
        base = text
        refused = false
    }

    fun refuse() {
        refused = true
    }

    fun discard(value: String) {
        if (typed != value) words.setTextAndPlaceCursorAtEnd(value)
        saved(value)
    }

    companion object {
        // Words that were not saved before the app ended are shown as such, not as if they were.
        val Saver = listSaver<Edit, String>({ listOf(it.typed, it.base) }, { (typed, base) -> Edit(typed, base, typed.trim() != base.trim()) })
    }
}

@Composable
internal fun rememberEdit(value: String): Edit {
    val edit = rememberSaveable(saver = Edit.Saver) { Edit(value, value) }
    LaunchedEffect(value) { edit.arrived(value) }
    return edit
}
