package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.InviteLink
import com.loomis.mobile.ui.model.Invited
import com.loomis.mobile.ui.model.Member
import com.loomis.mobile.ui.model.PeopleData
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DAY_MS
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.nowMs
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.flow.map

private sealed interface PeopleOver {
    data class Asked(val who: Invited) : PeopleOver
    data class Cancel(val who: Invited) : PeopleOver
}

private enum class Listed(val title: String, val none: String) {
    Active("Active", "Nobody is here yet."),
    Invited("Invited", "Invitations waiting for an answer appear in this list."),
    Suspended("Suspended", "People you suspend appear in this list."),
}

/** "All projects", "No projects" or "3 projects". */
internal fun Member.projectWords(): String = when {
    everywhere -> "All projects"
    projects == 0 -> "No projects"
    else -> count(projects, "project")
}

/** When an invitation runs out, in days. */
internal fun runsOut(ms: Long, now: Long): String = when (val days = ((ms - now) / DAY_MS).toInt()) {
    0 -> if (ms <= now) "Expired" else "Expires today"
    1 -> "Expires in 1 day"
    else -> if (ms <= now) "Expired" else "Expires in $days days"
}

/** Everyone in the workspace, who is asked to join, and the ways to their roles and to the invite link. */
@Composable
internal fun PeoplePage() {
    Watch(Screen.People)
    val go = LocalGo.current
    val data by LocalActions.current.loomis.everyone.collectAsStateWithLifecycle()
    var listed by rememberSaveable { mutableStateOf(Listed.Active) }
    val sheets = remember { Sheets<PeopleOver>() }
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead(end = { if (data?.inviting != null) TextAction("Invite", { go.open(Over.InvitePeople) }, size = 15f) }) { Spacer(Modifier.weight(1f)) }
        OfflineBanner()
        val shown = data ?: return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 4.dp, bottom = under + 28.dp)) {
                // The last one may have come back meanwhile, and the choice goes with them.
                val here = if (shown.sorted) listed else Listed.Active
                item("head") { PeopleHead(shown, here) { listed = it } }
                people(shown, here, sheets, go)
            }
        }
    }
    when (val sheet = sheets.open) {
        null -> {}
        is PeopleOver.Asked -> AskedSheet(sheet.who, { sheets.show(PeopleOver.Cancel(sheet.who)) }, sheets::closed)
        is PeopleOver.Cancel -> LocalActions.current.let { actions ->
            Confirm("Cancel this invitation?", "The link mailed to ${sheet.who.email} stops working.", "Cancel invitation", {
                actions.send(Call.CancelInvitation(sheet.who.id), "Invitation cancelled")
            }, sheets::closed, no = "Keep it")
        }
    }
}

@Composable
private fun PeopleHead(data: PeopleData, listed: Listed, onList: (Listed) -> Unit) {
    val go = LocalGo.current
    val sizes = mapOf(Listed.Active to data.members.size, Listed.Invited to data.invitations.size, Listed.Suspended to data.suspended.size)
    Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 10.dp)) {
        Text("People", Modifier.padding(bottom = 6.dp).semantics { heading() }, style = type(27f, Strong, -0.03f, 1.16f))
        Panel(null) {
            SheetRow("Roles", "What each role can see and do", mark = { Tile(Icons.Shield) }, onClick = go::roles)
            if (data.inviting != null) SheetRow("Invite link", "For everyone with an address at your company", mark = { Tile(Icons.Link) }) { go.open(Over.InviteLink) }
        }
        if (data.sorted) {
            Segments(Listed.entries.map { it to "${it.title} ${sizes[it]}" }, listed, onList, Modifier.padding(top = 14.dp))
        }
    }
}

/** Whether there is more than the people who are active to choose from. */
private val PeopleData.sorted: Boolean get() = inviting != null || suspended.isNotEmpty()

private fun LazyListScope.people(data: PeopleData, listed: Listed, sheets: Sheets<PeopleOver>, go: Go) {
    val members = if (listed == Listed.Suspended) data.suspended else data.members
    if (listed == Listed.Invited) {
        itemsIndexed(data.invitations, { _, one -> one.id }) { at, one ->
            val by = one.by?.let { "by ${it.first}" } ?: "through the link"
            PanelRow(at, data.invitations.size, moves().padding(horizontal = 20.dp)) {
                LinkRow(one.email, "${one.role}, $by. ${runsOut(one.expiresMs, nowMs())}", { sheets.show(PeopleOver.Asked(one)) }) { Avatar(null, size = 40.dp) }
            }
        }
    } else {
        itemsIndexed(members, { _, one -> one.person.id }) { at, one ->
            val about = listOfNotNull(one.role, one.projectWords(), "Finance".takeIf { one.finance == true }, "Banned".takeIf { one.banned }).joinToString(", ")
            PanelRow(at, members.size, moves().padding(horizontal = 20.dp)) {
                LinkRow(if (one.me) "${one.person.name} (you)" else one.person.name, about, { go.member(one.person.id) }) { Avatar(one.person, size = 40.dp) }
            }
        }
    }
    val none = if (listed == Listed.Invited) data.invitations.isEmpty() else members.isEmpty()
    if (none) item("none") { Quiet(listed.none, Modifier.padding(horizontal = 20.dp, vertical = 12.dp), 15f) }
}

@Composable
private fun AskedSheet(who: Invited, onCancel: () -> Unit, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val space = LocalSession.current.workspaceName
    Sheet(who.email, onClosed) { close ->
        SheetRows {
            if (who.canChange) SheetRow("Send again", "It lasts another 7 days") {
                actions.send(Call.ResendInvitation(who.id), "Sent again. It lasts another 7 days")
                close()
            }
            SheetRow("Copy invitation", "Words to send them yourself") {
                phone.copy("You’re invited to $space on Loomis. Install Loomis and sign in with ${who.email}.")
                actions.say("Invitation copied")
                close()
            }
            if (who.canChange) SheetRow("Cancel invitation", color = LoomisTheme.colors.bad.text) {
                onCancel()
                close()
            }
        }
    }
}
