package com.loomis.mobile.ui.screens

import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.setValue
import androidx.compose.ui.text.input.KeyboardCapitalization
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Group
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Named
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.type
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.serializer

/** A new project as far as it is written. */
@Serializable
data class ProjectDraft(val name: String = "", val key: String = "", val color: String = projectColors.first().first)

/** The desktop's project colours, in its order. */
internal val projectColors = listOf(
    "#6366F1" to "Indigo",
    "#0D9488" to "Teal",
    "#EA580C" to "Orange",
    "#DB2777" to "Pink",
    "#52525B" to "Grey",
    "#16A34A" to "Green",
)

/** What a key may hold: ten capital letters and digits. The core says the rest. */
internal fun keyText(typed: String): String = typed.uppercase().filter { it in 'A'..'Z' || it in '0'..'9' }.take(10)

/** A name is enough; the key comes from it unless one is given. */
@Composable
internal fun ProjectSheet(kept: MutableState<ProjectDraft>, onClosed: () -> Unit) {
    var draft by kept
    val go = LocalGo.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    Sheet("New project", onClosed) { close ->
        fun create() {
            val name = draft.name.trim()
            if (name.isEmpty()) return actions.refuse("Give the project a name first")
            sending.send(Call.CreateProject(name, draft.key.ifEmpty { null }, draft.color), "$name is ready") { reply ->
                haptics.confirm()
                draft = ProjectDraft()
                close()
                reply.read(String.serializer())?.let { go.project(it, TaskView.Board) }
            }
        }
        Form({ MainButton("Create project", ::create, enabled = !sending.busy) }) {
            Named("Name", draft.name, { draft = draft.copy(name = it) }, "Website relaunch", onDone = ::create)
            Group("Colour") {
                projectColors.forEach { (hex, name) -> ChipButton(name, hex == draft.color, { draft = draft.copy(color = hex) }, color = LoomisTheme.colors.chosen(hex)) }
            }
            val key = draft.key.ifEmpty { "WEB" }
            Named(
                "Short key",
                draft.key,
                { draft = draft.copy(key = keyText(it)) },
                "WEB",
                about = "Tasks will be called $key-1, $key-2. Made from the name when left empty.",
                keyboard = KeyboardOptions(KeyboardCapitalization.Characters, autoCorrectEnabled = false),
                style = type(16f).copy(fontFamily = mono),
                onDone = ::create,
            )
        }
    }
}
