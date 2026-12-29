package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.unit.dp

/** What a slash in an empty message opens: the sheets that the buttons of the chat open too. */
internal enum class Slash(val word: String, val says: String) {
    Task("/task", "Make a new task"),
    Remind("/remind", "Be reminded of the last message"),
    Call("/call", "Start a call here"),
    Poll("/poll", "Ask everyone to choose"),
}

private val Command = Regex("/[A-Za-z]*")

/** Those that [text] begins, when it is all there is: a path or a date is none. */
internal fun slashes(text: CharSequence): List<Slash> =
    if (Command.matches(text)) Slash.entries.filter { it.word.startsWith(text.toString(), ignoreCase = true) } else emptyList()

/** The commands that mean something [here], while one is typed. */
@Composable
internal fun Slashes(words: TextFieldState, here: (Slash) -> Boolean, onPick: (Slash) -> Unit) {
    val typed by remember { derivedStateOf { slashes(words.text) } }
    val offered = typed.filter(here)
    if (offered.isEmpty()) return
    LazyRow(contentPadding = PaddingValues(horizontal = 14.dp, vertical = 6.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        items(offered, key = { it.word }) { slash -> Pill("${slash.word} · ${slash.says}") { onPick(slash) } }
    }
}
