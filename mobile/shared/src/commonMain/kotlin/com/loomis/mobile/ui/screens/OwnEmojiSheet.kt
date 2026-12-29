package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.Image
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Extra
import com.loomis.mobile.ui.model.OwnEmoji
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.OwnPicture
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type

/** The workspace's own emoji, for whoever may add and remove them. */
@Composable
internal fun OwnEmojiSheet(onClosed: () -> Unit) {
    val session = LocalSession.current
    val phone = LocalPhone.current
    var picture by remember { mutableStateOf<ImageBitmap?>(null) }
    var cut by remember { mutableStateOf<String?>(null) }
    var leaves by remember { mutableStateOf<OwnEmoji?>(null) }
    val open = opener { picture = it }
    leaves?.let { return RemoveEmoji(it, onClosed) }
    cut?.let { return NameSheet(it, onClosed) }
    picture?.let { return CropSheet(it, "Next", corner = 0f, onClosed) { path, _, _ -> cut = path } }
    Sheet("Emoji", onClosed) { _ ->
        if (session.emoji.isEmpty()) {
            return@Sheet Message(Icons.Smile, "No emoji of your own yet", "Add a small picture, such as your logo, and everyone can use it in the chat.", action = "Add emoji") { phone.picture(open) }
        }
        SheetRows {
            Quiet("Your workspace’s own emoji, for messages and reactions.", Modifier.padding(start = 12.dp, end = 12.dp, bottom = 8.dp), 14.5f)
            session.emoji.forEach { emoji -> EmojiRow(emoji) { leaves = emoji } }
            MainButton("Add emoji", { phone.picture(open) }, Modifier.padding(start = 10.dp, end = 10.dp, top = 14.dp))
        }
    }
}

@Composable
private fun EmojiRow(emoji: OwnEmoji, onRemove: () -> Unit) =
    Row(Modifier.fillMaxWidth().heightIn(min = 58.dp).padding(start = 12.dp), Arrangement.spacedBy(13.dp), Alignment.CenterVertically) {
        Box(Modifier.size(34.dp)) { OwnPicture(emoji.picture) }
        Column(Modifier.weight(1f).semantics(mergeDescendants = true) { }) {
            Text(":${emoji.name}:", style = type(16f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Quiet("Added by ${emoji.by ?: "someone who left"}", size = 13f)
        }
        IconAction(Icons.Bin, "Remove :${emoji.name}:", onRemove, size = 20.dp, tint = LoomisTheme.colors.text2)
    }

@Composable
private fun RemoveEmoji(emoji: OwnEmoji, onClosed: () -> Unit) {
    val actions = LocalActions.current
    Confirm("Remove :${emoji.name}:?", "Messages that use it show its name instead.", "Remove", { actions.send(Extra.RemoveEmoji(emoji.name), "Emoji removed") }, onClosed)
}

/** The name of a new emoji, whose picture is at [path]. */
@Composable
private fun NameSheet(path: String, onClosed: () -> Unit) {
    val phone = LocalPhone.current
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    var name by remember { mutableStateOf("") }
    val picture by produceState<ImageBitmap?>(null) { value = phone.read(path, 256) }
    Sheet("New emoji", onClosed) { close ->
        fun save() = sending.send(Extra.AddEmoji(name, path), "Emoji added") {
            haptics.confirm()
            close()
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
        Form({ MainButton(if (sending.busy) "Saving…" else "Add emoji", ::save, enabled = !sending.busy && name.isNotBlank()) }) {
            Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(56.dp)) { picture?.let { Image(it, null, Modifier.size(56.dp)) } }
                Plain(name, { name = it }, "party_cat", type(22f, Medium, -0.02f), Modifier.weight(1f).focusRequester(focus), KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false), ::save)
            }
            Quiet("In a message, type a colon and the name: :party_cat:", Modifier.padding(top = 10.dp), 14f)
        }
    }
}
