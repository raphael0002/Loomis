package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.ProjectChange
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Health
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.ProjectRole
import com.loomis.mobile.ui.model.SettingsData
import com.loomis.mobile.ui.model.Teammate
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.Square
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.firstDay
import com.loomis.mobile.ui.parts.label
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.planDay
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

private sealed interface SettingsOver {
    data object Name : SettingsOver
    data object Color : SettingsOver
    data object Lead : SettingsOver
    data object Health : SettingsOver
    data object Start : SettingsOver
    data object Target : SettingsOver
    data object Add : SettingsOver
    data object Import : SettingsOver
    data class Role(val who: Teammate) : SettingsOver
    data class Out(val who: Teammate) : SettingsOver
    data object Archive : SettingsOver
}

/** What each role in a project can do there. */
internal val ProjectRole.about: String
    get() = when (this) {
        ProjectRole.Lead -> "Manages the project"
        ProjectRole.Member -> "Creates and edits tasks"
        ProjectRole.Viewer -> "Reads and comments"
    }

/** Every project, and the archived ones one can bring back. */
@Composable
internal fun ProjectsPage() {
    Watch(Screen.Projects)
    val go = LocalGo.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val data by actions.loomis.projects.collectAsStateWithLifecycle()
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead(end = { if (data?.canCreate == true) TextAction("New", { go.open(Over.NewProject) }, size = 15f) }) { Column(Modifier.weight(1f)) {} }
        OfflineBanner()
        val shown = data ?: return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 4.dp, bottom = under + 28.dp)) {
                item("title") { Text("Projects", Modifier.padding(start = 20.dp, end = 20.dp, bottom = 12.dp).semantics { heading() }, style = type(27f, Strong, -0.03f, 1.16f)) }
                itemsIndexed(shown.projects, { _, card -> card.project.id }) { at, card ->
                    PanelRow(at, shown.projects.size, moves().padding(horizontal = 20.dp)) {
                        LinkRow(card.project.name, "${card.project.key}, ${count(card.people, "person", "people")}", { go.settings(card.project.id) }) { ProjectMark(card.project) }
                    }
                }
                if (shown.projects.isEmpty()) item("none") { Quiet("Projects you are added to show up here.", Modifier.padding(horizontal = 20.dp), 15f) }
                if (shown.archived.isEmpty()) return@LazyColumn
                item("archived") { Heading("Archived", moves().padding(start = 20.dp, end = 20.dp, top = 24.dp, bottom = 10.dp), count = shown.archived.size) }
                itemsIndexed(shown.archived, { _, one -> one.id }) { at, project ->
                    PanelRow(at, shown.archived.size, moves().padding(horizontal = 20.dp)) {
                        LinkRow(project.name, "Bring it back", {
                            haptics.confirm()
                            actions.send(Call.EditProject(project.id, ProjectChange.Archived(false)), "Restored ${project.name}")
                        }) { ProjectMark(project) }
                    }
                }
            }
        }
    }
}

/** What a project is and who is in it, to read and, for those who look after it, to change. */
@Composable
internal fun SettingsPage(project: String) {
    Watch(Screen.Settings(project))
    val open by LocalActions.current.loomis.openSettings.collectAsStateWithLifecycle()
    val asked = open[project]
    // Nothing in an archived project changes until it is brought back.
    val data = if (asked?.archived == true) asked.copy(canManage = false) else asked
    val sheets = remember { Sheets<SettingsOver>() }
    val actions = LocalActions.current
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead { Column(Modifier.weight(1f)) {} }
        OfflineBanner()
        if (data == null) return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 4.dp, bottom = under + 28.dp)) {
                if (data.archived) item("archived") {
                    Column(Modifier.padding(bottom = 16.dp), Arrangement.spacedBy(12.dp)) {
                        Quiet("This project is archived. Its tasks and time are kept.", size = 15f)
                        if (asked?.canManage == true) MainButton("Bring it back", {
                            actions.send(Call.EditProject(project, ProjectChange.Archived(false)), "Restored ${data.project.name}")
                        })
                    }
                }
                item("facts") { Facts(data, sheets) }
                item("team") {
                    Row(moves().padding(top = 24.dp, bottom = 4.dp).heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically) {
                        Heading("People", Modifier.weight(1f), count = data.team.size)
                        if (data.canManage && data.others.isNotEmpty()) TextAction("Add", { sheets.show(SettingsOver.Add) })
                    }
                }
                if (data.team.isEmpty()) item("nobody") { Quiet("Nobody is in it yet.", size = 15f) }
                itemsIndexed(data.team, { _, one -> one.person.id }) { at, one ->
                    PanelRow(at, data.team.size, moves()) {
                        SheetRow(one.person.name, one.role.name, mark = { Avatar(one.person, size = 40.dp) }, onClick = if (data.canManage) ({ sheets.show(SettingsOver.Role(one)) }) else null)
                    }
                }
                if (data.canImport) item("import") {
                    Panel(null, moves().padding(top = 24.dp)) {
                        SheetRow("Import tasks", "From Jira, Linear or a spreadsheet", mark = { Tile(Icons.Rows) }) { sheets.show(SettingsOver.Import) }
                    }
                }
                if (data.canManage) item("end") { WideButton("Archive project", { sheets.show(SettingsOver.Archive) }, Modifier.padding(top = 28.dp), outline = true) }
            }
        }
    }
    if (data != null) SettingsSheets(data, sheets)
}

@Composable
private fun Facts(data: SettingsData, sheets: Sheets<SettingsOver>) {
    val color = projectColors.find { it.first.equals(data.project.color, ignoreCase = true) }?.second ?: "Its own"
    val health = data.health?.label ?: "Not known yet"
    @Composable
    fun Fact(name: String, value: String, over: SettingsOver) =
        SheetRow(name, end = value, onClick = if (data.canManage) ({ sheets.show(over) }) else null)
    Column {
        Row(Modifier.padding(bottom = 6.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
            Square(LoomisTheme.colors.chosen(data.project.color), size = 20.dp)
            Text(data.project.name, Modifier.semantics { heading() }, style = type(24f, Strong, -0.025f, 1.2f))
        }
        val who = if (data.private) " Only the people in it can open it." else ""
        val change = if (data.canManage || data.archived) "" else " Admins and the lead can change it."
        Quiet("Its tasks are numbered ${data.project.key}-1 and on.$who$change", Modifier.padding(bottom = 8.dp))
        Panel(null, Modifier.padding(top = 6.dp)) {
            Fact("Name", data.project.name, SettingsOver.Name)
            Fact("Colour", color, SettingsOver.Color)
            Fact("Lead", data.lead?.name ?: "No lead", SettingsOver.Lead)
            Fact("Health", if (data.healthSet || data.health == null) health else "$health, from its dates", SettingsOver.Health)
            Fact("Starts", data.start?.let { firstDay(it, data.today) } ?: "No date", SettingsOver.Start)
            Fact("Target", data.target?.let { planDay(it, data.today) } ?: "No date", SettingsOver.Target)
        }
    }
}

@Composable
private fun SettingsSheets(data: SettingsData, sheets: Sheets<SettingsOver>) {
    val actions = LocalActions.current
    val go = LocalGo.current
    val project = data.project
    val name = project.name
    fun edit(change: ProjectChange, said: String) = actions.send(Call.EditProject(project.id, change), said)
    val dates = { start: Int?, target: Int? ->
        if (start != data.start || target != data.target) edit(ProjectChange.Dates(start, target), "$name has new dates")
    }
    when (val sheet = sheets.open) {
        null -> {}
        SettingsOver.Name -> RenameSheet(project, sheets::closed)
        SettingsOver.Color -> Picker(
            "Colour",
            projectColors.map { (hex, called) -> Option(hex, called) { Square(LoomisTheme.colors.chosen(hex), size = 20.dp) } },
            setOf(project.color),
            { edit(ProjectChange.Color(it), "$name has a new colour") },
            sheets::closed,
        )
        SettingsOver.Lead -> Picker(
            "Who leads it?",
            listOf(Option<String?>(null, "No lead") { Avatar(null, size = 36.dp) }) + data.leads.map { Option(it.id, it.name) { Avatar(it, size = 36.dp) } },
            setOf(data.lead?.id),
            { id -> edit(ProjectChange.Lead(id), data.leads.find { it.id == id }?.let { "${it.name} leads $name" } ?: "$name has no lead") },
            sheets::closed,
        )
        SettingsOver.Health -> Picker(
            "How is it going?",
            listOf(Option<Health?>(null, "Work it out from the dates") {}) + Health.entries.map { Option(it, it.label) {} },
            setOf(data.health.takeIf { data.healthSet }),
            { edit(ProjectChange.Health(it), if (it == null) "$name takes its health from its dates" else "$name is set to ${it.label}") },
            sheets::closed,
        )
        SettingsOver.Start -> DaySheet("When does it start?", data.start, data.today, { dates(it, data.target) }, sheets::closed)
        SettingsOver.Target -> DaySheet("When should it be done?", data.target, data.today, { dates(data.start, it) }, sheets::closed)
        SettingsOver.Add -> ChoosePeople("Add people", data.others, "Add", sheets::closed) { ids, close ->
            val said = if (ids.size == 1) "${data.others.find { it.id == ids.single() }?.first} joined $name" else "${ids.size} people joined $name"
            // Said once everyone is in; a refusal says so itself.
            var left = ids.size
            ids.forEach { id ->
                actions.send(Call.SetProjectRole(project.id, id, ProjectRole.Member), said.takeIf { ids.size == 1 }) {
                    left--
                    if (left == 0 && ids.size > 1) actions.say(said)
                }
            }
            close()
        }
        SettingsOver.Import -> ImportSheet(project, sheets::closed)
        is SettingsOver.Role -> RoleSheet(project, sheet.who, { sheets.show(SettingsOver.Out(sheet.who)) }, sheets::closed)
        is SettingsOver.Out -> LeaveSheet(project, sheet.who.person, sheets::closed)
        SettingsOver.Archive -> Confirm("Archive $name?", "Nobody sees it in their list any more. Its tasks and time are kept, and you can restore it later.", "Archive project", {
            actions.send(Call.EditProject(project.id, ProjectChange.Archived(true)), "Archived $name. Its tasks and time are kept.") { go.back() }
        }, sheets::closed)
    }
}

@Composable
private fun RenameSheet(project: ProjectRef, onClosed: () -> Unit) {
    var name by rememberSaveable { mutableStateOf(project.name) }
    var saved by remember { mutableStateOf(false) }
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    Written({ !saved && name.trim() != project.name }, onClosed) { closed ->
        Sheet("Name", closed) { close ->
            fun save() {
                if (name.trim() == project.name) return close()
                sending.send(Call.EditProject(project.id, ProjectChange.Name(name)), "${project.name} is now ${name.trim()}") {
                    haptics.confirm()
                    saved = true
                    close()
                }
            }
            Form({ MainButton("Save", ::save, enabled = !sending.busy) }) {
                Plain(name, { name = it.replace('\n', ' ') }, "What is it called?", type(22f), Modifier.fillMaxWidth(), onDone = ::save)
                Quiet("The key ${project.key} stays the same.")
            }
        }
    }
}

@Composable
internal fun LeaveSheet(project: ProjectRef, person: Person, onClosed: () -> Unit) {
    val actions = LocalActions.current
    Confirm("Remove ${person.name} from ${project.name}?", "They can no longer open the project. Their tasks and time stay in it.", "Remove", {
        actions.send(Call.SetProjectRole(project.id, person.id, null), "${person.first} left ${project.name}")
    }, onClosed)
}

/** Another role for someone in the project, or none. */
@Composable
internal fun RoleSheet(project: ProjectRef, who: Teammate, onOut: () -> Unit, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val roles = ProjectRole.entries.filter { it != ProjectRole.Lead || who.canLead }
    Picker(
        who.person.name,
        roles.map { Option(it, it.name, it.about) {} },
        setOf(who.role),
        { if (it != who.role) actions.send(Call.SetProjectRole(project.id, who.person.id, it), "${who.person.first} is now a ${it.name.lowercase()} in ${project.name}") },
        onClosed,
        foot = { close ->
            SheetRow("Remove from the project", color = LoomisTheme.colors.bad.text, mark = { Icon(Icons.Close, null, Modifier.size(20.dp), tint = LoomisTheme.colors.bad.text) }) {
                onOut()
                close()
            }
        },
    )
}
