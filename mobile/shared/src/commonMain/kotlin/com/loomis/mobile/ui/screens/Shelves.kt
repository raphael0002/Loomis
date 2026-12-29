package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Extra
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Chat
import com.loomis.mobile.ui.model.Kin
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type

/** The chats of a group, in its order. */
internal fun Kin.of(chats: List<Chat>): List<Chat> = this.chats.mapNotNull { id -> chats.find { it.id == id } }

/** The chats that stand in no group. */
internal fun List<Chat>.outside(groups: List<Kin>): List<Chat> {
    val inside = groups.flatMap { it.chats }.toSet()
    return filter { it.id !in inside }
}

/** What one can do with a chat's place in the list. */
@Composable
internal fun ColumnScope.PlaceRows(chat: Chat, close: () -> Unit, onGroup: () -> Unit) {
    Watch(Screen.Chats)
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val chats by actions.loomis.chats.collectAsStateWithLifecycle()
    val kin = chats?.groups?.find { chat.id in it.chats }
    val favourite = kin != null && kin.id == null
    val sort = { call: Extra, done: String ->
        haptics.tick()
        close()
        actions.send(call, done)
    }
    SheetRow(if (favourite) "Remove from favourites" else "Add to favourites") {
        sort(Extra.Favour(chat.id, !favourite), if (favourite) "Removed from favourites" else "Added to favourites")
    }
    SheetRow("Move to a group", end = kin?.name?.takeIf { !favourite }, onClick = onGroup)
    val at = kin?.chats?.indexOf(chat.id) ?: return
    if (at > 0) SheetRow("Move up") { sort(Extra.MoveInGroup(chat.id, true), "Channel moved") }
    if (at < kin.chats.lastIndex) SheetRow("Move down") { sort(Extra.MoveInGroup(chat.id, false), "Channel moved") }
}

/** What a held chat in the list offers. */
@Composable
internal fun PlaceSheet(chat: Chat, onClosed: () -> Unit) {
    var grouping by rememberSaveable { mutableStateOf(false) }
    if (grouping) return GroupPicker(chat, onClosed)
    Sheet(chat.name, onClosed) { close -> SheetRows { PlaceRows(chat, close) { grouping = true } } }
}

/** Which group a chat is in: another, none, or a new one. */
@Composable
internal fun GroupPicker(chat: Chat, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val chats by actions.loomis.chats.collectAsStateWithLifecycle()
    val groups = chats?.groups.orEmpty().filter { it.id != null }
    val now = groups.find { chat.id in it.chats }?.id
    var new by rememberSaveable { mutableStateOf(false) }
    if (new) return GroupNameSheet("New group", "Make the group", "", { Extra.MakeGroup(it, chat.id) }, { "$it added" }, onClosed)
    Sheet("Move to a group", onClosed) { close ->
        val move = { group: String? ->
            haptics.tick()
            close()
            if (group != now) actions.send(Extra.MoveToGroup(chat.id, group), "Channel moved")
        }
        SheetRows {
            groups.forEach { SheetRow(it.name, chosen = it.id == now) { move(it.id) } }
            if (now != null) SheetRow("No group") { move(null) }
            SheetRow("New group") { new = true }
        }
    }
}

/** What one can do with a group. Its chats stay whatever happens to it. */
@Composable
internal fun GroupSheet(group: Kin, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val id = group.id ?: return
    var naming by rememberSaveable { mutableStateOf(false) }
    if (naming) return GroupNameSheet("Name of the group", "Rename", group.name, { Extra.NameGroup(id, it) }, { "Group renamed" }, onClosed)
    Sheet(group.name, onClosed) { close ->
        SheetRows {
            SheetRow("Rename") { naming = true }
            SheetRow("Remove group", "Its channels stay") {
                haptics.tick()
                close()
                actions.send(Extra.RemoveGroup(id), "${group.name} removed. Its channels stay")
            }
        }
    }
}

@Composable
private fun GroupNameSheet(title: String, verb: String, was: String, call: (String) -> Extra, done: (String) -> String, onClosed: () -> Unit) {
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    var name by rememberSaveable { mutableStateOf(was) }
    Sheet(title, onClosed) { close ->
        fun save() = sending.send(call(name.trim()), done(name.trim())) {
            haptics.confirm()
            close()
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
        Form({ MainButton(verb, ::save, enabled = !sending.busy) }) {
            Plain(name, { name = it }, "Clients, Design, Fun", type(22f, Medium, -0.02f), Modifier.focusRequester(focus), onDone = ::save)
        }
    }
}
