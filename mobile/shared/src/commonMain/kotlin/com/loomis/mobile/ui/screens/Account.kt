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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Event
import com.loomis.mobile.core.Looked
import com.loomis.mobile.core.NewerFile
import com.loomis.mobile.core.Updating
import com.loomis.mobile.core.about
import com.loomis.mobile.ui.model.EmailChoices
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.Offer
import com.loomis.mobile.ui.parts.Alerts
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Figure
import com.loomis.mobile.ui.parts.Hero
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.LocalPrefs
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.StatusPill
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.WorkspaceMark
import com.loomis.mobile.ui.parts.fileSize
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.Look
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.launch

private enum class AccountOver { SignOut }

/** The settings: this person's own things, how the app looks and calls on them, and the workspace's. */
@Composable
internal fun AccountPage() {
    val go = LocalGo.current
    val session = LocalSession.current
    val here = LocalHere.current
    val sheets = remember { Sheets<AccountOver>() }
    val gap = Modifier.padding(top = 24.dp)
    SetupPage("Settings", ready = true) {
        item("hero") {
            Hero(session.me, session.workspaceName, onPicture = { go.open(Over.Portrait(workspace = false)) }) {
                StatusPill(session.me.presence, session.said(here), Modifier.padding(top = 10.dp)) { go.open(Over.Status) }
            }
        }
        item("you") {
            Panel("You", gap) {
                SheetRow("Profile", "Name, job title and working hours", mark = { Tile(Icons.Person, LoomisTheme.colors.info) }, onClick = go::profile)
                SheetRow("Signed-in devices", "Where you are signed in", mark = { Tile(Icons.Screen, LoomisTheme.colors.info) }, onClick = go::devices)
            }
        }
        item("look") { Appearance(gap) }
        item("told") { Told(gap) }
        item("workspace") { Workspace(gap) }
        item("app") { TheApp(gap) }
        item("out") {
            Panel(null, gap) {
                SheetRow("Sign out", color = LoomisTheme.colors.bad.text, mark = { Tile(Icons.Leave, LoomisTheme.colors.bad) }) { sheets.show(AccountOver.SignOut) }
            }
        }
    }
    if (sheets.open != null) SignOutSheet(sheets::closed)
}

@Composable
private fun SignOutSheet(onClosed: () -> Unit) {
    val waiting = LocalSession.current.waiting
    val actions = LocalActions.current
    Confirm(
        when (waiting) {
            0 -> "Sign out of Loomis?"
            1 -> "1 change is not sent yet"
            else -> "$waiting changes are not sent yet"
        },
        if (waiting == 0) {
            "This phone stops getting your notifications and calls until you sign in again."
        } else {
            "Signing out now loses what was not sent. To keep it, go online and wait a moment."
        },
        if (waiting == 0) "Sign out" else "Sign out anyway",
        { actions.send(Call.SignOut) },
        onClosed,
    )
}

@Composable
private fun Appearance(modifier: Modifier) {
    val prefs = LocalPrefs.current
    val haptics = LocalHaptics.current
    Panel("Appearance", modifier) {
        Segments(listOf(Look.System to "Like the phone", Look.Light to "Light", Look.Dark to "Dark"), prefs.look, { prefs.look = it }, Modifier.padding(6.dp))
        SheetRow("Touch feedback", "A light tap when something is done", turned = prefs.haptics, mark = { Tile(Icons.Touch) }) {
            prefs.haptics = !prefs.haptics
            haptics.toggle(prefs.haptics)
        }
    }
}

/** What Loomis calls on this person for, and how. */
@Composable
private fun Told(modifier: Modifier) {
    val go = LocalGo.current
    val me = LocalSession.current.me.id
    val prefs = LocalPrefs.current
    val haptics = LocalHaptics.current
    val loomis = LocalActions.current.loomis
    val tone = LoomisTheme.colors.warn
    Panel("Notifications and calls", modifier) {
        LocalPhone.current.alerts?.let { alerts ->
            SheetRow("Notifications", "Mentions, tasks and messages while Loomis is closed", turned = alerts.on, mark = { Tile(Icons.Bell, tone) }) {
                haptics.toggle(!alerts.on)
                alerts.turn(!alerts.on)
            }
        }
        SheetRow("Email", "What you get when you have not read it here", mark = { Tile(Icons.Mail, tone) }) { go.open(Over.Email) }
        val calls = loomis.calls.collectAsStateWithLifecycle().value
        if (calls != null && loomis.chats.collectAsStateWithLifecycle().value?.voice == true) {
            SheetRow("Let calls ring", calls.ringsFrom.said, mark = { Tile(Icons.Phone, tone) }) { go.open(Over.RingsFrom) }
            val atOnce = prefs.turnsCameraOn(me)
            SheetRow("Camera on without asking", "Otherwise you see yourself first", turned = atOnce, mark = { Tile(Icons.Camera, tone) }) {
                haptics.toggle(!atOnce)
                prefs.turnCameraOn(me, !atOnce)
            }
        }
    }
}

/** The settings of the workspace that this person may open. */
@Composable
private fun Workspace(modifier: Modifier) {
    val go = LocalGo.current
    val session = LocalSession.current
    val tone = LoomisTheme.colors.ok
    Panel(session.workspaceName, modifier) {
        if (session.offers.any { it != Offer.NewWorkspace }) {
            SheetRow("Workspace settings", "Name, working time, days off, security", mark = { Tile(Icons.Settings, tone) }, onClick = go::workspace)
        }
        SheetRow("People", "Members, invitations and roles", mark = { Tile(Icons.People, tone) }, onClick = go::people)
        SheetRow("Projects", "Their names, leads, dates and people", mark = { Tile(Icons.Projects, tone) }, onClick = go::projects)
        if (session.setsRates) SheetRow("Rates", "What an hour of everyone costs and is billed at", mark = { Tile(Icons.Coins, tone) }, onClick = go::rates)
        if (session.dresses) {
            SheetRow("Files", "How much room they take, and what may be uploaded", mark = { Tile(Icons.Folder, tone) }, onClick = go::storage)
            SheetRow("Workspace picture", "A picture or a shape", mark = { Tile(Icons.Pencil, tone) }) { go.open(Over.Portrait(workspace = true)) }
        }
        if (session.addsEmoji) SheetRow("Emoji", "Your workspace’s own", mark = { Tile(Icons.Smile, tone) }) { go.open(Over.OwnEmoji) }
    }
}

/** The workspaces one is in, to switch between them, and the way to this one's settings. */
@Composable
internal fun WorkspacesSheet(onClosed: () -> Unit) {
    val go = LocalGo.current
    val session = LocalSession.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val makes = Offer.NewWorkspace in session.offers
    Sheet("Your workspaces", onClosed) { close -> SheetRows {
        session.workspaces.forEach { workspace ->
            val here = workspace.id == session.workspace
            SheetRow(workspace.name, workspace.needs, chosen = here, leads = false, mark = { WorkspaceMark(workspace.mark, size = 36.dp) }, onClick = {
                close()
                if (!here) {
                    haptics.tick()
                    actions.send(Call.SwitchWorkspace(workspace.id), "Switched to ${workspace.name}")
                }
            })
        }
        if (session.offers.any { it != Offer.NewWorkspace }) SheetRow("Workspace settings", mark = { Tile(Icons.Settings) }) { close(); go.workspace() }
        SheetRow("People", mark = { Tile(Icons.People) }) { close(); go.people() }
        if (makes) SheetRow("New workspace", mark = { Tile(Icons.Plus) }) { close(); go.open(Over.NewWorkspace) }
    } }
}

/** Its version, and the server it talks to. */
@Composable
private fun TheApp(modifier: Modifier) {
    val go = LocalGo.current
    val session = LocalSession.current
    val loomis = LocalActions.current.loomis
    val haptics = LocalHaptics.current
    val scope = rememberCoroutineScope()
    var looked by remember { mutableStateOf("Whether a newer Loomis is out") }
    Panel("App", modifier) {
        SheetRow("Check for updates", looked, mark = { Tile(Icons.Refresh) }, leads = false) {
            if (looked == LOOKING) return@SheetRow
            haptics.tick()
            looked = LOOKING
            scope.launch {
                val reply = loomis.call(Call.LookForUpdate)
                val found = reply.read(Looked.serializer())
                val newer = found?.newer
                looked = reply.error ?: if (newer == null) "This is the newest one, ${found?.running}" else "Loomis ${newer.version} is out"
                if (newer != null) go.open(Over.Update(newer))
            }
        }
        SheetRow("Server", session.server.substringAfter("://"), end = session.link.said, mark = { Tile(Icons.Server) }, onClick = null)
    }
}

private const val LOOKING = "Looking…"

/** Offers a newer version now or later. However it closes, it does not come by itself again today. */
@Composable
internal fun UpdateSheet(found: Event.Update, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val browser = LocalUriHandler.current
    val updates = LocalPhone.current.updates
    val state by updates.state.collectAsStateWithLifecycle()
    // An older one may still wait: this page is about the newer one.
    val now = about(state, updates.wanted, found.file)
    val closed = {
        actions.send(Call.PutOffUpdate(found.version))
        onClosed()
    }
    // Android asks as soon as the file is good, but never while nobody looks at this.
    LaunchedEffect(now) { if (now == Updating.Ready) updates.install() }
    Sheet("Loomis ${found.version} is out", closed) { close ->
        Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 22.dp), Arrangement.spacedBy(10.dp)) {
            val file = found.file
            if (file == null) {
                Told("You get this version from its page.")
                MainButton("Open its page", { browser.openUri(found.page) })
                WideButton("Later", close)
            } else {
                UpdateStep(now, file, close)
                WideButton("What’s new", { browser.openUri(found.page) }, outline = true)
            }
        }
    }
}

/** Where the update is, and what the person can do there. */
@Composable
private fun UpdateStep(step: Updating, file: NewerFile, close: () -> Unit) {
    val updates = LocalPhone.current.updates
    when (step) {
        Updating.No -> {
            Told("${weight(file.size, updates.metered)} Loomis checks it, then Android asks you to install it. You stay signed in.")
            MainButton("Update now", { updates.fetch(file) })
            WideButton("Later", close)
        }
        is Updating.Fetching -> {
            Fetched(step)
            WideButton("Cancel", updates::stop)
        }
        Updating.Checking, Updating.Ready -> Told("Checking that the file is a newer Loomis from the same makers.")
        Updating.NeedsLeave -> {
            Told("Android has to allow Loomis to install updates. Turn it on for Loomis, then come back here.")
            MainButton("Open Android’s settings", updates::allow)
            WideButton("Cancel", updates::stop)
        }
        Updating.Asking, Updating.Declined -> {
            Told(if (step == Updating.Asking) "Android asks you now. Loomis closes while it is replaced: open it again afterwards." else "It was not installed. The file is here, should you want it after all.")
            MainButton("Install", updates::install)
            WideButton("Delete the file", updates::stop)
        }
        is Updating.Failed -> {
            Told(step.why)
            MainButton("Try again", { updates.fetch(file) })
            WideButton("Later", close)
        }
    }
}

/** What fetching [size] bytes means for the person. */
internal fun weight(size: Long, metered: Boolean): String = "It is ${fileSize(size)}${if (metered) " and uses your mobile data" else ""}."

@Composable
private fun Told(text: String) = Text(
    text,
    Modifier.padding(start = 2.dp, bottom = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
    LoomisTheme.colors.text2,
    style = type(15.5f, line = 1.5f),
)

/** How much of the file is here. */
@Composable
private fun Fetched(step: Updating.Fetching) {
    val part = if (step.all > 0) step.got.toFloat() / step.all else 0f
    Column(
        Modifier.padding(start = 2.dp, end = 2.dp, top = 4.dp, bottom = 12.dp).semantics(mergeDescendants = true) { progressBarRangeInfo = ProgressBarRangeInfo(part, 0f..1f) },
        Arrangement.spacedBy(12.dp),
    ) {
        Row(verticalAlignment = Alignment.Bottom) {
            Figure("${(part * 100).toInt()}%", Modifier.weight(1f))
            Quiet(if (step.all > 0) "${fileSize(step.got)} of ${fileSize(step.all)}" else fileSize(step.got), size = 13.5f)
        }
        Meter(part, LoomisTheme.colors.accent, Modifier.fillMaxWidth())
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
        Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 22.dp), Arrangement.spacedBy(10.dp)) {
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
        Link.SignIn -> "Asks for another sign-in"
        Link.SecondStep -> "Asks for a second step"
    }
