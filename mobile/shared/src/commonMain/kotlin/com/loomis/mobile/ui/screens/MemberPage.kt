package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.InProject
import com.loomis.mobile.ui.model.Keep
import com.loomis.mobile.ui.model.Member
import com.loomis.mobile.ui.model.MemberData
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.ProjectRole
import com.loomis.mobile.ui.model.RoleOffer
import com.loomis.mobile.ui.model.Seat
import com.loomis.mobile.ui.model.Teammate
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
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
                    Row(moves().padding(top = 24.dp, bottom = 4.dp).heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically) {
                        Heading("Projects", Modifier.weight(1f), count = theirs.size)
                        if (!data.suspended && data.projects.any { it.role == null }) TextAction("Add", { sheets.show(MemberOver.Add) })
                    }
                    if (data.member.everywhere) Quiet("The ${data.member.role} role sees every project.")
                }
                items(theirs, { it.project.id }) { one ->
                    val row = moves().layoutOut(12.dp)
                    val pick = if (one.canChange && !data.suspended) ({ sheets.show(MemberOver.Place(one)) }) else null
                    Box(row) { SheetRow(one.project.name, end = one.role?.name, mark = { ProjectMark(one.project) }, onClick = pick) }
                }
                if (theirs.isEmpty() && !data.member.everywhere) item("none") { Quiet("Not in a project yet.", size = 15f) }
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
        Row(Modifier.padding(bottom = 10.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
            Avatar(member.person, size = 56.dp)
            Column {
                Text(member.person.name, Modifier.semantics { heading() }, style = type(24f, Strong, -0.025f, 1.2f))
                val state = if (member.banned) "Banned" else if (data.suspended) "Suspended" else ""
                val about = listOf(state, member.title).filter { it.isNotEmpty() }
                if (about.isNotEmpty()) Quiet(about.joinToString(", "))
            }
        }
        Column(Modifier.layoutOut(12.dp)) {
            if (member.email.isNotEmpty()) {
                SheetRow("Email", member.email, mark = null) {
                    phone.copy(member.email)
                    actions.say("Email address copied")
                }
            }
            SheetRow("Role", end = member.role, onClick = if (data.roles.isNotEmpty() && !data.suspended) ({ sheets.show(MemberOver.Role) }) else null)
            SheetRow("Team lead", end = member.lead?.name ?: "No team lead", onClick = if (data.leads.isNotEmpty() && !data.suspended) ({ sheets.show(MemberOver.Lead) }) else null)
            val sees = member.finance ?: return@Column
            val change = {
                haptics.toggle(!sees)
                actions.send(Call.SetFinance(member.person.id, !sees), "${member.person.first} ${if (sees) "can no longer see money" else "can now see budgets and rates"}")
            }
            if (data.financeFixed == null) SheetRow("Finance access", "Sees budgets and rates", turned = sees, onClick = change)
            else SheetRow("Finance access", data.financeFixed, end = if (sees) "Yes" else "No", onClick = null)
        }
    }
}

@Composable
private fun MemberEnd(data: MemberData, sheets: Sheets<MemberOver>) {
    if (!data.canManage) return
    val actions = LocalActions.current
    val person = data.member.person
    Column(Modifier.padding(top = 28.dp)) {
        if (data.suspended) {
            val banned = data.member.banned
            MainButton(if (banned) "Lift the ban" else "Let them back in", {
                actions.send(Call.LetIn(person.id, if (banned) Keep.Workspace() else Keep.Suspend), "${person.first} can sign in again")
            })
        } else {
            WideButton("Sign out everywhere", { sheets.show(MemberOver.SignOut) }, outline = true)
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
        MemberOver.SignOut -> Confirm("Sign ${person.name} out everywhere?", "Every device they use has to sign in again. Scripts that use their API tokens stop working for good.", "Sign out", {
            actions.send(Call.SignOutMember(person.id), "${person.first} is signed out everywhere")
        }, sheets::closed)
    }
}
