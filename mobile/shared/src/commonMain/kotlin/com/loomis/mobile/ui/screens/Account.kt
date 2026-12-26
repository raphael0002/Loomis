package com.loomis.mobile.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.onClick
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Letters
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.Prefs
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.Look
import com.loomis.mobile.ui.theme.LoomisTheme


@Composable
internal fun AccountSheet(prefs: Prefs, onClosed: () -> Unit) {
    val session = LocalSession.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    var asking by rememberSaveable { mutableStateOf(false) }
    if (asking) {
        return Confirm(
            if (session.waiting == 1) "1 change is not sent yet" else "${session.waiting} changes are not sent yet",
            "Signing out now loses what was not sent. To keep it, go online and wait a moment.",
            "Sign out anyway",
            { actions.send(Call.SignOut) },
            onClosed,
        )
    }
    Sheet(session.me.name, onClosed) { close ->
        SheetRows {
            session.workspaces.forEach { workspace ->
                val here = workspace.id == session.workspace
                SheetRow(workspace.name, chosen = here, mark = {
                    val fill = if (here) colors.main else colors.track
                    Letters(workspace.name.take(1).uppercase(), fill, if (here) colors.onMain else colors.text2, shape = Corners.Small)
                }) {
                    if (!here) {
                        haptics.tick()
                        actions.send(Call.SwitchWorkspace(workspace.id), "Switched to ${workspace.name}")
                    }
                    close()
                }
            }
            val set = { look: Look ->
                haptics.toggle(look != Look.Light)
                prefs.look = look
            }
            SheetRow("Dark mode", turned = colors.dark) { set(if (colors.dark) Look.Light else Look.Dark) }
            SheetRow("Match the phone", "Dark when the phone is dark", turned = prefs.look == Look.System) {
                set(if (prefs.look != Look.System) Look.System else if (colors.dark) Look.Dark else Look.Light)
            }
            SheetRow("Touch feedback", "A light tap when something is done", turned = prefs.haptics) {
                prefs.haptics = !prefs.haptics
                haptics.toggle(prefs.haptics)
            }
            SheetRow("Server", session.server.substringAfter("://"), session.link.said, onClick = null)
            SheetRow("Sign out", color = colors.bad.text) { if (session.waiting > 0) asking = true else actions.send(Call.SignOut) }
        }
    }
}

private val Link.said: String
    get() = when (this) {
        Link.Connecting -> "Connecting"
        Link.Online -> "Connected"
        Link.Offline -> "Offline"
        Link.TooOld -> "Needs a newer app"
        Link.Removed -> "No longer a member"
    }
