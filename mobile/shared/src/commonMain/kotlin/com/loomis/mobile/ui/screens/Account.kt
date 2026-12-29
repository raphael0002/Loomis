package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Event
import com.loomis.mobile.core.Looked
import com.loomis.mobile.ui.model.EmailChoices
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.Offer
import com.loomis.mobile.ui.parts.Alerts
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Prefs
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.WorkspaceMark
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.Look
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.launch

@Composable
internal fun AccountSheet(prefs: Prefs, onClosed: () -> Unit) {
    val go = LocalGo.current
    val session = LocalSession.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    var asking by rememberSaveable { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    var looked by remember { mutableStateOf("Whether a newer Loomis is out") }
    if (asking) {
        return Confirm(
            when (session.waiting) {
                0 -> "Sign out of Loomis?"
                1 -> "1 change is not sent yet"
                else -> "${session.waiting} changes are not sent yet"
            },
            if (session.waiting == 0) {
                "This phone stops getting your notifications and calls until you sign in again."
            } else {
                "Signing out now loses what was not sent. To keep it, go online and wait a moment."
            },
            if (session.waiting == 0) "Sign out" else "Sign out anyway",
            { actions.send(Call.SignOut) },
            onClosed,
        )
    }
    Sheet(session.me.name, onClosed) { close ->
        SheetRows {
            SheetRow("Status", session.said(LocalHere.current), mark = { Avatar(session.me, size = 36.dp) }) {
                go.open(Over.Status)
                close()
            }
            SheetRow("Your picture", if (session.me.picture == null) "People see your initials" else "Change or remove it") {
                go.open(Over.Portrait(workspace = false))
                close()
            }
            SheetRow("Your profile", "Name, working hours and signed-in devices") {
                go.profile()
                close()
            }
            if (session.dresses) {
                SheetRow("Workspace picture", "A picture or a shape for ${session.workspaceName}") {
                    go.open(Over.Portrait(workspace = true))
                    close()
                }
                SheetRow("Files", "How much room they take, and what may be uploaded") {
                    go.storage()
                    close()
                }
            }
            if (session.addsEmoji) {
                SheetRow("Emoji", "Your workspace’s own emoji") {
                    go.open(Over.OwnEmoji)
                    close()
                }
            }
            if (session.offers.any { it != Offer.NewWorkspace }) {
                SheetRow("Workspace settings", "What ${session.workspaceName} is called, days off, security") {
                    go.workspace()
                    close()
                }
            }
            SheetRow("People", "Members, invitations and roles") {
                go.people()
                close()
            }
            SheetRow("Projects", "Their names, leads, dates and people") {
                go.projects()
                close()
            }
            if (session.setsRates) {
                SheetRow("Rates", "What an hour of everyone costs and is billed at") {
                    go.rates()
                    close()
                }
            }
            session.workspaces.forEach { workspace ->
                val here = workspace.id == session.workspace
                SheetRow(workspace.name, chosen = here, mark = {
                    WorkspaceMark(workspace.mark, size = 36.dp)
                }) {
                    if (!here) {
                        haptics.tick()
                        actions.send(Call.SwitchWorkspace(workspace.id), "Switched to ${workspace.name}")
                    }
                    close()
                }
            }
            if (Offer.NewWorkspace in session.offers) {
                SheetRow("New workspace", mark = { Box(Modifier.size(36.dp), Alignment.Center) { Icon(Icons.Plus, null) } }) {
                    go.open(Over.NewWorkspace)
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
            LocalPhone.current.alerts?.let { alerts ->
                SheetRow("Notifications", "Mentions, tasks and messages while Loomis is closed", turned = alerts.on) {
                    haptics.toggle(!alerts.on)
                    alerts.turn(!alerts.on)
                }
            }
            val calls = actions.loomis.calls.collectAsStateWithLifecycle().value
            if (calls != null && actions.loomis.chats.collectAsStateWithLifecycle().value?.voice == true) {
                SheetRow("Let calls ring", calls.ringsFrom.said) {
                    go.open(Over.RingsFrom)
                    close()
                }
                val atOnce = prefs.turnsCameraOn(session.me.id)
                SheetRow("Turn my camera on without asking", "Otherwise you see yourself first", turned = atOnce) {
                    haptics.toggle(!atOnce)
                    prefs.turnCameraOn(session.me.id, !atOnce)
                }
            }
            SheetRow("Email", "What you get when you have not read it here") {
                go.open(Over.Email)
                close()
            }
            SheetRow("Check for updates", looked) {
                if (looked == LOOKING) return@SheetRow
                haptics.tick()
                looked = LOOKING
                scope.launch {
                    val reply = actions.loomis.call(Call.LookForUpdate)
                    val found = reply.read(Looked.serializer())
                    val newer = found?.newer
                    looked = reply.error ?: "This is the newest one, ${found?.running}"
                    if (newer != null) {
                        go.open(Over.Update(newer))
                        close()
                    }
                }
            }
            SheetRow("Server", session.server.substringAfter("://"), session.link.said, onClick = null)
            SheetRow("Sign out", color = colors.bad.text) { asking = true }
        }
    }
}

private const val LOOKING = "Looking…"

/** Offers a newer version now or later. However it closes, it does not come by itself again today. */
@Composable
internal fun UpdateSheet(found: Event.Update, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val browser = LocalUriHandler.current
    val colors = LoomisTheme.colors
    val closed = {
        actions.send(Call.PutOffUpdate(found.version))
        onClosed()
    }
    Sheet("Loomis ${found.version} is out", closed) { close ->
        Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 22.dp), Arrangement.spacedBy(10.dp)) {
            Text(
                "Your phone downloads it. Open the file once it is there: it takes the place of this version, and you stay signed in.",
                Modifier.padding(start = 2.dp, bottom = 8.dp),
                colors.text2,
                style = type(15.5f, line = 1.5f),
            )
            MainButton("Update now", { browser.openUri(found.file); close() })
            WideButton("Later", close)
            WideButton("What’s new", { browser.openUri(found.page) }, outline = true)
        }
    }
}

/** What comes by email from this workspace. A switch moves at once, and back when the server did not take it. */
@Composable
internal fun EmailSheet(onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    var saved by remember { mutableStateOf<EmailChoices?>(null) }
    var wanted by remember { mutableStateOf<EmailChoices?>(null) }
    var failed by remember { mutableStateOf<String?>(null) }
    var tries by remember { mutableIntStateOf(0) }
    LaunchedEffect(tries) {
        val got = actions.loomis.call(Call.Email())
        failed = got.error
        saved = got.read(EmailChoices.serializer())
        wanted = saved
    }
    Sheet("Email", onClosed) { _ ->
        val problem = failed
        if (problem != null) {
            return@Sheet Message(Icons.Offline, "Not loaded", problem, action = "Try again") {
                failed = null
                tries++
            }
        }
        SheetRows {
            Quiet("Sent when you have not read it in the app.", Modifier.padding(start = 12.dp, end = 12.dp, bottom = 8.dp), 14.5f)
            val now = wanted
            @Composable
            fun Choice(name: String, detail: String, on: Boolean?, turn: EmailChoices.(Boolean) -> EmailChoices) =
                SheetRow(name, detail, turned = on, onClick = if (now == null || on == null) null else ({
                    haptics.toggle(!on)
                    val next = now.turn(!on)
                    wanted = next
                    actions.send(Call.Email(next), failed = { if (wanted == next) wanted = saved }) { saved = next }
                }))
            Choice("Tasks", "Mentions, assignments, comments and moves", now?.tasks) { copy(tasks = it) }
            Choice("Messages", "Direct messages, mentions and replies", now?.chat) { copy(chat = it) }
            Choice("Pull requests", "Opened, merged and closed for your tasks", now?.github) { copy(github = it) }
            Choice("Timesheets", "Weeks to decide, and decisions on yours", now?.timesheets) { copy(timesheets = it) }
        }
    }
}

/** Asks once, with the reason, before the phone asks its own question. */
@Composable
internal fun AlertsSheet(alerts: Alerts, onClosed: () -> Unit) {
    val colors = LoomisTheme.colors
    var turned by remember { mutableStateOf(false) }
    // Swiped away is a no as well; it can be turned on later under the name.
    Sheet("Know when you are needed", { if (!turned) alerts.turn(false); onClosed() }) { close ->
        Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 22.dp), Arrangement.spacedBy(10.dp)) {
            Sample(Icons.Tasks, "Ada mentioned you in WEB-12")
            Sample(Icons.Chat, "New message from Ben")
            Text(
                "Loomis can tell you while it is closed. Notifications show who and which task, never titles, messages or money.",
                Modifier.padding(start = 2.dp, top = 6.dp, bottom = 8.dp),
                colors.text2,
                style = type(15.5f, line = 1.5f),
            )
            MainButton("Turn on notifications", {
                turned = true
                alerts.turn(true)
                close()
            })
            Box(Modifier.fillMaxWidth().press(close, CircleShape).heightIn(min = 52.dp), Alignment.Center) {
                Text("Not now", color = colors.text2, style = type(16f, Medium))
            }
        }
    }
}

/** What one looks like. */
@Composable
private fun Sample(icon: ImageVector, text: String) {
    val colors = LoomisTheme.colors
    Row(
        Modifier.fillMaxWidth().background(colors.track, Corners.Control).padding(12.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Box(Modifier.size(36.dp).background(colors.info.fill, CircleShape), Alignment.Center) { Icon(icon, null, Modifier.size(19.dp), tint = colors.info.text) }
        Text(text, style = type(15f, Medium))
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
