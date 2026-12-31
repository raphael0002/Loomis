package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.InProject
import com.loomis.mobile.ui.model.Keep
import com.loomis.mobile.ui.model.Member
import com.loomis.mobile.ui.model.MemberData
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.ProjectRole
import com.loomis.mobile.ui.model.RoleOffer
import com.loomis.mobile.ui.model.Teammate
import com.loomis.mobile.ui.parts.ActTile
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Hero
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import kotlin.math.min
import kotlinx.coroutines.flow.map

private sealed interface MemberOver {
    data object Role : MemberOver
    data class NewRole(val role: RoleOffer) : MemberOver
    data object Lead : MemberOver
    data object Add : MemberOver
    data class Place(val at: InProject) : MemberOver
    data class Out(val project: ProjectRef) : MemberOver
    data object SignOut : MemberOver
    data object ResetStep : MemberOver
}

/** Someone: their role, whose team they are in, and their projects. */
@Composable
internal fun MemberPage(user: String) {
    Watch(Screen.Member(user))
    val go = LocalGo.current
    val open by LocalActions.current.loomis.openMembers.collectAsStateWithLifecycle()
    val data = open[user]
    val sheets = remember { Sheets<MemberOver>() }
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead(end = {
            if (data != null && !data.member.me && !data.suspended) IconAction(Icons.More, "More about ${data.member.person.name}", { go.open(Over.Someone(user, null)) })
        }) { Spacer(Modifier.weight(1f)) }
        OfflineBanner()
        if (data == null) return@Column Skeleton()
        val theirs = data.projects.filter { it.role != null }
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 4.dp, bottom = under + 28.dp)) {
                item("head") { MemberHead(data, sheets) }
                item("projects") {
                    Row(moves().padding(start = 6.dp, top = 24.dp, bottom = 6.dp).heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically) {
                        Heading("Projects", Modifier.weight(1f), count = theirs.size)
                        if (!data.suspended && data.projects.any { it.role == null }) TextAction("Add", { sheets.show(MemberOver.Add) })
                    }
                    if (data.member.everywhere) Quiet("The ${data.member.role} role sees every project.", Modifier.padding(start = 6.dp, bottom = 8.dp))
                }
                itemsIndexed(theirs, { _, one -> one.project.id }) { at, one ->
                    val pick = if (one.canChange && !data.suspended) ({ sheets.show(MemberOver.Place(one)) }) else null
                    PanelRow(at, theirs.size, moves()) { SheetRow(one.project.name, end = one.role?.name, mark = { ProjectMark(one.project) }, onClick = pick) }
                }
                if (theirs.isEmpty() && !data.member.everywhere) item("none") { Quiet("Not in a project yet.", Modifier.padding(start = 6.dp), 15f) }
                item("end") { MemberEnd(data, sheets) }
            }
        }
    }
    if (data != null) MemberSheets(data, sheets)
}

@Composable
private fun MemberHead(data: MemberData, sheets: Sheets<MemberOver>) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val phone = LocalPhone.current
    val member = data.member
    Column {
        val state = if (member.banned) "Banned" else if (data.suspended) "Suspended" else ""
        Hero(member.person, listOf(state, member.title.ifEmpty { member.role }).filter { it.isNotEmpty() }.joinToString(" · "), size = 104.dp)
        if (!member.me && !data.suspended) Reach(member.person)
        Panel("About", Modifier.padding(top = 24.dp)) {
            if (member.email.isNotEmpty()) {
                SheetRow("Email", member.email, end = "Copy", mark = { Tile(Icons.Mail) }, leads = false) {
                    phone.copy(member.email)
                    actions.say("Email address copied")
                }
            }
            SheetRow("Role", end = member.role, mark = { Tile(Icons.Shield) }, onClick = if (data.roles.isNotEmpty() && !data.suspended) ({ sheets.show(MemberOver.Role) }) else null)
            SheetRow("Team lead", end = member.lead?.name ?: "No team lead", mark = { Tile(Icons.People) }, onClick = if (data.leads.isNotEmpty() && !data.suspended) ({ sheets.show(MemberOver.Lead) }) else null)
            val sees = member.finance ?: return@Panel
            val change = {
                haptics.toggle(!sees)
                actions.send(Call.SetFinance(member.person.id, !sees), "${member.person.first} ${if (sees) "can no longer see money" else "can now see budgets and rates"}")
            }
            if (data.financeFixed == null) SheetRow("Finance access", "Sees budgets and rates", turned = sees, mark = { Tile(Icons.Coins) }, onClick = change)
            else SheetRow("Finance access", data.financeFixed, end = if (sees) "Yes" else "No", mark = { Tile(Icons.Coins) }, onClick = null)
        }
    }
}

/** The ways to reach them that this person has. */
@Composable
private fun Reach(person: Person) {
    Watch(Screen.Someone(person.id, null))
    val go = LocalGo.current
    val actions = LocalActions.current
    val people by actions.loomis.openPeople.collectAsStateWithLifecycle()
    val data = people[person.id]?.takeIf { it.channel == null } ?: return Spacer(Modifier.height(84.dp))
    if (!data.mayMessage && !data.mayCall) return
    Row(Modifier.padding(top = 16.dp).fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
        if (data.mayMessage) ActTile(Icons.Chat, "Message", Modifier.weight(1f)) { openDirect(person.id, go, actions) }
        if (data.mayCall) {
            ActTile(Icons.Phone, if (data.callRuns) "Join call" else "Call", Modifier.weight(1f)) {
                if (data.callRuns) go.open(Over.Join(data.direct)) else go.dial(person, data.status)
            }
        }
    }
}

@Composable
private fun MemberEnd(data: MemberData, sheets: Sheets<MemberOver>) {
    if (!data.canManage) return
    val actions = LocalActions.current
    val person = data.member.person
    Column(Modifier.padding(top = 28.dp), Arrangement.spacedBy(10.dp)) {
        if (data.suspended) {
            val banned = data.member.banned
            MainButton(if (banned) "Lift the ban" else "Let them back in", {
                actions.send(Call.LetIn(person.id, if (banned) Keep.Workspace() else Keep.Suspend), "${person.first} can sign in again")
            })
        } else {
            WideButton("Sign out of this workspace", { sheets.show(MemberOver.SignOut) }, outline = true)
            if (data.canResetStep) WideButton("Reset second step", { sheets.show(MemberOver.ResetStep) }, outline = true)
        }
    }
}

@Composable
private fun MemberSheets(data: MemberData, sheets: Sheets<MemberOver>) {
    val actions = LocalActions.current
    val person = data.member.person
    when (val sheet = sheets.open) {
        null -> {}
        MemberOver.Role -> Picker("Role of ${person.first}", data.roles.map { Option(it, it.name, it.about) {} }, data.roles.filter { it.id == data.role }.toSet(), {
            if (it.id != data.role) sheets.show(MemberOver.NewRole(it))
        }, sheets::closed)
        is MemberOver.NewRole -> Confirm("Change ${person.name}’s role to ${sheet.role.name}?", "What they can see and do changes straight away.", "Change role", {
            actions.send(Call.SetRole(person.id, sheet.role.id), "${person.first} is now ${sheet.role.name}")
        }, sheets::closed, needs = true)
        MemberOver.Lead -> Picker(
            "Whose team are they in?",
            listOf(Option<String?>(null, "No team lead") { Avatar(null, size = 36.dp) }) + data.leads.map { Option(it.id, it.name) { Avatar(it, size = 36.dp) } },
            setOf(data.member.lead?.id),
            { id -> actions.send(Call.SetTeamLead(person.id, id), data.leads.find { it.id == id }?.let { "${it.first} now leads ${person.first}" } ?: "${person.first} has no team lead") },
            sheets::closed,
        )
        MemberOver.Add -> Picker("Add ${person.first} to", data.projects.filter { it.role == null }.map { Option(it.project, it.project.name) { ProjectMark(it.project) } }, emptySet(), {
            actions.send(Call.SetProjectRole(it.id, person.id, ProjectRole.Member), "${person.first} joined ${it.name}")
        }, sheets::closed)
        is MemberOver.Place -> RoleSheet(sheet.at.project, Teammate(person, sheet.at.role ?: ProjectRole.Member, sheet.at.canLead), { sheets.show(MemberOver.Out(sheet.at.project)) }, sheets::closed)
        is MemberOver.Out -> LeaveSheet(sheet.project, person, sheets::closed)
        MemberOver.SignOut -> Confirm("Sign ${person.name} out?", "Every device they use has to sign in again for this workspace. Their API keys stop working for good.", "Sign out", {
            actions.send(Call.SignOutMember(person.id), "${person.first} is signed out")
        }, sheets::closed)
        MemberOver.ResetStep -> Confirm("Reset the second step of ${person.name}?", "For a lost phone and lost spare codes. It signs them out everywhere and ends their API keys. Be sure that it is really them who ask.", "Reset second step", {
            actions.send(Call.ResetSecondStep(person.id), "${person.first} has to set up a new second step")
        }, sheets::closed)
    }
}
