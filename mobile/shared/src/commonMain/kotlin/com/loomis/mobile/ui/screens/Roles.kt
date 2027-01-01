package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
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
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Grant
import com.loomis.mobile.ui.model.Level
import com.loomis.mobile.ui.model.Permission
import com.loomis.mobile.ui.model.Right
import com.loomis.mobile.ui.model.Role
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.held
import com.loomis.mobile.ui.parts.jsonSaver
import com.loomis.mobile.ui.parts.line
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.words
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlin.math.min
import kotlinx.coroutines.flow.map
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.serializer

/** The rights of a role, as the page groups them. */
private val PARTS = listOf(
    "Projects and tasks" to listOf(Permission.SeeProjects, Permission.EditTasks, Permission.PlanTimeline, Permission.CreateProjects),
    "Time and people" to listOf(Permission.SeeTime, Permission.ApproveTime, Permission.SeePeople),
    "Money" to listOf(Permission.SeeBudgets, Permission.SeeRates, Permission.ManageBilling),
    "Chat" to listOf(
        Permission.PostPublicly, Permission.CreateChannels, Permission.TellEveryone, Permission.CallPeople,
        Permission.ShareScreen, Permission.ModerateCalls, Permission.ModeratePeople,
    ),
    "Workspace" to listOf(Permission.ManageMembers, Permission.ManageRoles, Permission.ReadAudit),
)

private val Permission.text: String
    get() = when (this) {
        Permission.SeeProjects -> "See projects"
        Permission.EditTasks -> "Create and edit tasks"
        Permission.PlanTimeline -> "Change dates on the timeline"
        Permission.CreateProjects -> "Create projects"
        Permission.SeeTime -> "See time entries"
        Permission.ApproveTime -> "Approve timesheets"
        Permission.SeePeople -> "See the People page"
        Permission.SeeBudgets -> "See project budgets"
        Permission.SeeRates -> "See rates and costs"
        Permission.ManageBilling -> "Manage invoices and billing"
        Permission.PostPublicly -> "Post in public channels"
        Permission.CreateChannels -> "Create channels"
        Permission.TellEveryone -> "Tell a whole channel with @everyone"
        Permission.CallPeople -> "Call people"
        Permission.ShareScreen -> "Share a screen or camera"
        Permission.ModerateCalls -> "Mute, move and disconnect others"
        Permission.ModeratePeople -> "Time out, ban and delete messages"
        Permission.ManageMembers -> "Invite and remove people"
        Permission.ManageRoles -> "Change roles"
        Permission.ReadAudit -> "Read the audit log"
    }

/** How far a [permission] reaches, in words. */
internal fun Level.words(permission: Permission): String = when (this) {
    Level.No -> "No"
    Level.Own -> when (permission) {
        Permission.SeeProjects -> "Theirs"
        Permission.EditTasks -> "Their own tasks"
        else -> "Own"
    }
    Level.Team -> when (permission) {
        Permission.SeeProjects -> "Theirs"
        Permission.EditTasks -> "In their projects"
        else -> "Team"
    }
    Level.All -> when (permission) {
        Permission.SeeProjects -> "All"
        Permission.EditTasks -> "In all projects"
        Permission.SeeTime, Permission.ApproveTime, Permission.SeePeople -> "Everyone"
        else -> "Yes"
    }
}

/** The roles of the workspace and who has them. */
@Composable
internal fun RolesPage() {
    Watch(Screen.Roles)
    val go = LocalGo.current
    val data by LocalActions.current.loomis.roles.collectAsStateWithLifecycle()
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    var starting by remember { mutableStateOf(false) }
    val from = data?.roles.orEmpty().filter { it.canCopy }
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead(end = { if (from.isNotEmpty()) TextAction("New", { starting = true }, size = 15f) }) { Spacer(Modifier.weight(1f)) }
        OfflineBanner()
        val shown = data ?: return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 4.dp, bottom = under + 28.dp)) {
                item("title") { Text("Roles", Modifier.padding(bottom = 16.dp).semantics { heading() }, style = type(27f, Strong, -0.03f, 1.16f)) }
                itemsIndexed(shown.roles, { _, role -> role.id }) { at, role ->
                    val held = if (role.holders.isEmpty()) "Nobody has it" else count(role.holders.size, "person", "people")
                    PanelRow(at, shown.roles.size, moves()) {
                        SheetRow(role.name, role.about, end = if (role.custom) "$held, custom" else held, mark = { Tile(Icons.Shield) }) { go.role(role.id) }
                    }
                }
            }
        }
    }
    if (starting) Picker("Start from", from.map { Option(it.id, it.name, it.about) {} }, emptySet(), { go.role(null, it) }, { starting = false })
}

/** What someone changed about a role and did not save yet. */
@Serializable
private data class RoleDraft(val name: String, val about: String, val changed: Map<Permission, Level> = emptyMap())

/** What a role can see and do. Without an [id] it is a new one that starts [from] another. */
@Composable
internal fun RolePage(id: String?, from: String?) {
    Watch(Screen.Roles)
    val data by LocalActions.current.loomis.roles.collectAsStateWithLifecycle()
    val role = data?.roles?.find { it.id == (id ?: from) }
    if (role != null) return RoleForm(role, id == null)
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead { Spacer(Modifier.weight(1f)) }
        OfflineBanner()
        if (data == null) Skeleton() else Quiet("This role is gone.", Modifier.padding(horizontal = 16.dp), 15f)
    }
}

private fun Role.draft(new: Boolean) = if (new) RoleDraft("$name copy", "A copy of $name.") else RoleDraft(name, about)

@Composable
private fun RoleForm(role: Role, new: Boolean) {
    val go = LocalGo.current
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    var draft by rememberSaveable(stateSaver = jsonSaver(RoleDraft.serializer())) { mutableStateOf(role.draft(new)) }
    var asking by remember { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    var picking by remember { mutableStateOf<Right?>(null) }
    val changed = draft.changed.filter { (permission, level) -> role.rights.any { it.permission == permission && it.level != level } }
    val named = draft.name.trim() != role.name || draft.about.trim() != role.about
    val unsaved = new || named || changed.isNotEmpty()
    val touched = if (new) draft != role.draft(true) else unsaved
    val back = { if (touched) leaving = true else go.back() }
    NavigationBackHandler(rememberNavigationEventState(NavigationEventInfo.None), isBackEnabled = touched, onBackCompleted = back)
    fun save() {
        val rights = role.rights.map { Grant(it.permission, changed[it.permission] ?: it.level) }.filter { new || it.permission in changed }
        sending.send(Call.SaveRole(role.id.takeIf { !new }, role.id.takeIf { new }, draft.name, draft.about, rights), "${draft.name.trim()} saved") {
            haptics.confirm()
            go.back()
        }
    }
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground).imePadding()) {
        PageHead(onBack = back) { Spacer(Modifier.weight(1f)) }
        OfflineBanner()
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 16.dp)) {
            RoleHead(role, new, draft) { draft = it }
            PARTS.forEach { (title, permissions) ->
                Panel(title, Modifier.padding(top = 24.dp)) {
                    role.rights.filter { it.permission in permissions }.sortedBy { permissions.indexOf(it.permission) }.forEach { right ->
                        RightRow(right, changed[right.permission] ?: right.level, role.guest && right.notForGuests, new || role.canEdit, { picking = right }) {
                            haptics.toggle(it != Level.No)
                            draft = draft.copy(changed = draft.changed + (right.permission to it))
                        }
                    }
                }
            }
            Spacer(Modifier.height(24.dp))
        }
        if (unsaved) {
            val holders = role.holders.size
            Column(Modifier.navigationBarsPadding().padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 12.dp)) {
                MainButton(if (new) "Save role" else "Save changes", { if (!new && holders > 0 && changed.isNotEmpty()) asking = true else save() }, enabled = !sending.busy)
            }
        }
    }
    picking?.let { right ->
        Picker(right.permission.text, right.levels.map { Option(it, it.words(right.permission)) {} }, setOf(changed[right.permission] ?: right.level), {
            haptics.tick()
            draft = draft.copy(changed = draft.changed + (right.permission to it))
        }, { picking = null })
    }
    if (asking) {
        val who = role.holders.singleOrNull()?.name ?: "${role.holders.size} people"
        Confirm("Update ${role.name}?", "What $who can see and do changes straight away.", "Update role", ::save, { asking = false }, needs = true)
    }
    if (leaving) Confirm("Discard what you changed?", "The role was not saved.", "Discard", go::back, { leaving = false }, no = "Keep editing")
}

@Composable
private fun RoleHead(role: Role, new: Boolean, draft: RoleDraft, onChange: (RoleDraft) -> Unit) {
    if (new || (role.canEdit && role.custom)) {
        Plain(draft.name, { onChange(draft.copy(name = it.replace('\n', ' '))) }, "Role name", type(24f, Strong, -0.025f, 1.2f), Modifier.padding(vertical = 8.dp))
        Plain(draft.about, { onChange(draft.copy(about = it.replace('\n', ' '))) }, "What the role is for", type(15f, line = 1.45f), Modifier.heightIn(min = 48.dp))
    } else {
        Text(role.name, Modifier.semantics { heading() }, style = type(24f, Strong, -0.025f, 1.2f))
        Quiet(if (role.canEdit) role.about else "${role.about} You can’t change this role.".trim(), Modifier.padding(top = 4.dp), 15f)
    }
    if (!new) {
        val names = role.holders.take(3).joinToString { it.name }
        val more = role.holders.size - 3
        Quiet(if (role.holders.isEmpty()) "Nobody has this role yet." else "Held by $names${if (more > 0) " and $more more" else ""}.", Modifier.padding(top = 8.dp))
    }
}

/** One right: a switch where there is only yes and no, otherwise a choice of how far it reaches. */
@Composable
private fun RightRow(right: Right, level: Level, never: Boolean, can: Boolean, onPick: () -> Unit, onSet: (Level) -> Unit) {
    val open = can && !never && right.levels.size > 1
    val other = right.levels.singleOrNull { it != level }
    when {
        open && other != null && Level.No in right.levels -> SheetRow(right.permission.text, turned = level != Level.No) { onSet(other) }
        open -> SheetRow(right.permission.text, end = level.words(right.permission), onClick = onPick)
        never -> SheetRow(right.permission.text, "Not available for guests", onClick = null)
        else -> SheetRow(right.permission.text, end = level.words(right.permission), onClick = null)
    }
}
