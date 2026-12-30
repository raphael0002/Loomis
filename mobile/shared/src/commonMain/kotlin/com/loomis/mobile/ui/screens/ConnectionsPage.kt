package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.Hook
import com.loomis.mobile.ui.model.HookKind
import com.loomis.mobile.ui.model.Offer
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Group
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.soft
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.type

private sealed interface ConnectionOver {
    data object New : ConnectionOver
    data class Out(val hook: Hook) : ConnectionOver
}

private val HookKind.label: String get() = if (this == HookKind.Slack) "Slack" else "Microsoft Teams"

/** How one gets the address, and where that is explained. */
private val HookKind.help: Pair<String, String>
    get() = when (this) {
        HookKind.Slack -> "In Slack, add an incoming webhook to the channel and copy its address." to "https://api.slack.com/messaging/webhooks"
        HookKind.Teams -> "In Teams, open the channel’s menu, choose Workflows, then the webhook that posts to a channel, and copy its address." to
            "https://learn.microsoft.com/en-us/microsoftteams/platform/webhooks-and-connectors/how-to/add-incoming-webhook"
    }

/** The chat apps that get a project's task updates. */
@Composable
internal fun ConnectionsPage() {
    Watch(Screen.Connections)
    val actions = LocalActions.current
    val data by actions.loomis.connections.collectAsStateWithLifecycle()
    val sheets = remember { Sheets<ConnectionOver>() }
    SetupPage("Connections", ready = data != null, offered = Offer.Connections in LocalSession.current.offers) {
        val shown = data ?: return@SetupPage
        item("about") { Quiet("Post a project’s task updates to a Slack or Microsoft Teams channel.", Modifier.padding(bottom = 8.dp), 14.5f) }
        itemsIndexed(shown.hooks, { _, hook -> hook.id }) { at, hook ->
            PanelRow(at, shown.hooks.size, moves()) {
                SheetRow(hook.project.name, "${hook.kind.label}, ${hook.host}", mark = { ProjectMark(hook.project) }) { sheets.show(ConnectionOver.Out(hook)) }
            }
        }
        if (shown.hooks.isEmpty()) item("none") { Quiet("No project is connected yet.", size = 15f) }
        item("new") { WideButton("Connect a project", { sheets.show(ConnectionOver.New) }, moves().padding(top = 20.dp), outline = true, icon = Icons.Plus) }
    }
    when (val sheet = sheets.open) {
        null -> {}
        ConnectionOver.New -> HookSheet(data?.projects.orEmpty(), sheets::closed)
        is ConnectionOver.Out -> Confirm("Disconnect ${sheet.hook.project.name} from ${sheet.hook.kind.label}?", "New task updates no longer reach the channel. Messages already there stay.", "Disconnect", {
            actions.send(Setup.RemoveHook(sheet.hook.id), "${sheet.hook.project.name} no longer posts to ${sheet.hook.kind.label}")
        }, sheets::closed)
    }
}

@Composable
private fun HookSheet(projects: List<ProjectRef>, onClosed: () -> Unit) {
    val haptics = LocalHaptics.current
    val browser = LocalUriHandler.current
    var kind by rememberSaveable { mutableStateOf(HookKind.Slack) }
    var chosen by rememberSaveable { mutableStateOf(projects.singleOrNull()?.id) }
    // Whoever has the address can post there, so it is never kept with the page.
    var url by remember { mutableStateOf("") }
    var saved by remember { mutableStateOf(false) }
    val sending = rememberOnce()
    val project = projects.find { it.id == chosen }
    Written({ !saved && url.isNotBlank() }, onClosed) { closed ->
        Sheet("Connect a project", closed) { close ->
            fun connect() {
                if (project == null || url.isBlank()) return
                sending.send(Setup.ConnectHook(project.id, kind, url.trim()), "${project.name} now posts to ${kind.label}") {
                    haptics.confirm()
                    saved = true
                    close()
                }
            }
            Form({ MainButton("Connect", ::connect, enabled = !sending.busy && project != null && url.isNotBlank()) }) {
                Segments(HookKind.entries.map { it to it.label }, kind, { kind = it }, Modifier.fillMaxWidth())
                Group("Project") { projects.forEach { ChipButton(it.name, it.id == chosen, { chosen = it.id }, color = LoomisTheme.colors.chosen(it.color)) } }
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Quiet("Address of the channel")
                    Plain(url, { url = it.trim() }, "https://", type(16f), Modifier.soft().fillMaxWidth(), KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Uri), ::connect)
                    Quiet(kind.help.first, size = 13f)
                    TextAction("Show me how", { browser.openUri(kind.help.second) })
                }
            }
        }
    }
}
