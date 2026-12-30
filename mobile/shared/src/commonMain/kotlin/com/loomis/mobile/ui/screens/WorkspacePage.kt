package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.Makers
import com.loomis.mobile.ui.model.Off
import com.loomis.mobile.ui.model.Offer
import com.loomis.mobile.ui.model.WorkspaceData
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.longDay
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.weekdayName
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.type
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer

private sealed interface WorkspaceOver {
    data object Name : WorkspaceOver
    data object Zone : WorkspaceOver
    data object Money : WorkspaceOver
    data class NewMoney(val code: String) : WorkspaceOver
    data object Makers : WorkspaceOver
    data object Week : WorkspaceOver
    data object Day : WorkspaceOver
    data object NewOff : WorkspaceOver
    data class NameOff(val day: Int) : WorkspaceOver
    data class Back(val off: Off) : WorkspaceOver
}

/** The days most companies have, in minutes. */
private val WORK_DAYS = listOf(480, 450, 420, 360)

/** 1970 had its first Monday on this day. */
private const val MONDAY = 4

/** "Mon to Fri", "Mon, Wed", "Every day": the working days of a [week] that starts on Monday. */
internal fun workDays(week: List<Boolean>): String {
    val on = week.indices.filter { week[it] }
    fun short(at: Int) = weekdayName(MONDAY + at).take(3)
    return when {
        on.size == 7 -> "Every day"
        on.size > 2 && on.last() - on.first() == on.size - 1 -> "${short(on.first())} to ${short(on.last())}"
        else -> on.joinToString { short(it) }
    }
}

/** What the workspace is called and how it counts days and money, and the ways to its other settings. */
@Composable
internal fun WorkspacePage() {
    Watch(Screen.Workspace)
    val go = LocalGo.current
    val loomis = LocalActions.current.loomis
    val data by loomis.workspace.collectAsStateWithLifecycle()
    val offers = LocalSession.current.offers
    val sheets = remember { Sheets<WorkspaceOver>() }
    val zones by produceState(emptyList<String>()) { value = loomis.call(Setup.TimeZones).read(ListSerializer(String.serializer())).orEmpty() }
    val own = Offer.Workspace in offers
    SetupPage("Workspace settings", ready = !own || data != null, offered = offers.any { it != Offer.NewWorkspace }) {
        val shown = data?.takeIf { own }
        if (shown != null) {
            item("general") { General(shown, zones.isNotEmpty(), sheets) }
            item("work") { Work(shown, sheets) }
            daysOff(shown, sheets)
        }
        item("more") {
            Panel("Safety and connections", Modifier.padding(top = if (shown == null) 0.dp else 24.dp)) {
                if (Offer.Security in offers) SheetRow("Security", "Ways to sign in, and signing out when idle", mark = { Tile(Icons.Shield) }) { go.security() }
                if (Offer.Audit in offers) SheetRow("Audit log", "Who did what, when and from where", mark = { Tile(Icons.Clock) }) { go.auditLog() }
                if (Offer.Connections in offers) SheetRow("Connections", "Task updates in Slack and Microsoft Teams", mark = { Tile(Icons.Link) }) { go.connections() }
            }
        }
    }
    data?.takeIf { own }?.let { WorkspaceSheets(it, zones, sheets) }
}

@Composable
private fun General(data: WorkspaceData, zones: Boolean, sheets: Sheets<WorkspaceOver>) = Panel("General") {
    @Composable
    fun Fact(name: String, detail: String, value: String, can: Boolean, over: WorkspaceOver) =
        SheetRow(name, detail, end = value, onClick = if (can) ({ sheets.show(over) }) else null)
    Fact("Name", "Shown on invitations too", data.name, data.canRun, WorkspaceOver.Name)
    Fact("Time zone", "Days and weeks start by this clock", zoneWords(data.zone), data.canRun && zones, WorkspaceOver.Zone)
    data.money?.let { money ->
        val why = when {
            !money.canChange -> "Only admins with finance access change it"
            money.inUse -> "Stays while a rate or a money budget uses it"
            else -> "For budgets, rates and reports"
        }
        Fact("Currency", why, money.code ?: "Not set", money.canChange && !money.inUse, WorkspaceOver.Money)
    }
    Fact("New projects", "Who creates them", data.makers?.label ?: "Set in Roles", data.canSetMakers, WorkspaceOver.Makers)
}

@Composable
private fun Work(data: WorkspaceData, sheets: Sheets<WorkspaceOver>) =
    Panel("Working time", Modifier.padding(top = 24.dp)) {
        SheetRow("Working days", "The timeline skips the others", end = workDays(data.week), onClick = if (data.canRun) ({ sheets.show(WorkspaceOver.Week) }) else null)
        SheetRow("Hours in a day", "For capacity and planned work", end = weekWords(data.dayMinutes), onClick = if (data.canRun) ({ sheets.show(WorkspaceOver.Day) }) else null)
    }

/** The days nobody works, those to come first. */
private fun LazyListScope.daysOff(data: WorkspaceData, sheets: Sheets<WorkspaceOver>) {
    val (past, coming) = data.daysOff.sortedBy { it.day }.partition { it.day < data.today }
    item("days off") {
        Row(moves().padding(top = 24.dp, bottom = 4.dp).heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically) {
            Heading("Days off", Modifier.weight(1f).padding(start = 6.dp), count = data.daysOff.size.takeIf { it > 0 })
            if (data.canRun) TextAction("Add", { sheets.show(WorkspaceOver.NewOff) })
        }
    }
    if (data.daysOff.isEmpty()) item("no days off") { Quiet("Public holidays and other days when nobody works.", Modifier.padding(start = 6.dp), 15f) }
    itemsIndexed(coming + past.asReversed(), { _, off -> "off ${off.day}" }) { at, off ->
        PanelRow(at, data.daysOff.size, moves()) {
            SheetRow(off.name, "${weekdayName(off.day)}, ${shortDay(off.day, data.today)}", onClick = if (data.canRun) ({ sheets.show(WorkspaceOver.Back(off)) }) else null)
        }
    }
}

@Composable
private fun WorkspaceSheets(data: WorkspaceData, zones: List<String>, sheets: Sheets<WorkspaceOver>) {
    val actions = LocalActions.current
    when (val sheet = sheets.open) {
        null -> {}
        WorkspaceOver.Name -> WordSheet("Name", data.name, "What is it called?", "Everyone sees it, and it stands on invitations.", { "The workspace is now $it" }, { Setup.RenameWorkspace(it) }, sheets::closed)
        WorkspaceOver.Zone -> Picker(
            "Time zone",
            (listOf(data.zone) + zones).distinct().map { Option(it, zoneWords(it)) {} },
            setOf(data.zone),
            { if (it != data.zone) actions.send(Setup.SetTimeZone(it), "Days now count in ${zoneWords(it)}") },
            sheets::closed,
        )
        WorkspaceOver.Money -> MoneySheet(data.money?.code, sheets::closed) { sheets.show(WorkspaceOver.NewMoney(it)) }
        is WorkspaceOver.NewMoney -> Confirm("Change the currency to ${sheet.code}?", "Every amount in the workspace is shown in it from now on. Amounts are not converted.", "Change currency", {
            actions.send(Setup.SetCurrency(sheet.code), "The currency is now ${sheet.code}")
        }, sheets::closed, needs = true)
        WorkspaceOver.Makers -> Picker(
            "Who creates projects?",
            Makers.entries.map { Option(it, it.label) {} },
            setOfNotNull(data.makers),
            { if (it != data.makers) actions.send(Setup.SetMakers(it), "${it.label} can create projects") },
            sheets::closed,
        )
        WorkspaceOver.Week -> WeekSheet(data, sheets::closed)
        WorkspaceOver.Day -> Picker(
            "How long is a day?",
            (WORK_DAYS + data.dayMinutes).distinct().sortedDescending().map { Option(it, weekWords(it)) {} },
            setOf(data.dayMinutes),
            { if (it != data.dayMinutes) actions.send(Setup.SetWorkWeek(data.week, it), "A day is now ${weekWords(it)}") },
            sheets::closed,
        )
        WorkspaceOver.NewOff -> DaySheet("Which day is off?", null, data.today, { day -> if (day != null) sheets.show(WorkspaceOver.NameOff(day)) }, sheets::closed, needed = true)
        is WorkspaceOver.NameOff -> WordSheet(longDay(sheet.day), "", "Office closed", "What the day is. Everyone sees it on the timeline.", { "$it added. The timeline skips it" }, { Setup.SetDayOff(sheet.day, it) }, sheets::closed)
        is WorkspaceOver.Back -> Confirm("Remove the day off “${sheet.off.name}”?", "${longDay(sheet.off.day)} counts as a normal day again for everyone. You can add it back.", "Remove day off", {
            actions.send(Setup.SetDayOff(sheet.off.day), "${sheet.off.name} removed")
        }, sheets::closed)
    }
}

/** Any of the world's currencies by its three letters. */
@Composable
private fun MoneySheet(now: String?, onClosed: () -> Unit, onNext: (String) -> Unit) {
    var code by rememberSaveable { mutableStateOf(now.orEmpty()) }
    Sheet("Currency", onClosed) { close ->
        fun next() {
            if (code.length != 3) return
            if (code != now) onNext(code)
            close()
        }
        Form({ MainButton("Next", ::next, enabled = code.length == 3) }) {
            Plain(
                code,
                { typed -> code = typed.uppercase().filter { it in 'A'..'Z' }.take(3) },
                "EUR",
                type(22f),
                Modifier.fillMaxWidth(),
                KeyboardOptions(KeyboardCapitalization.Characters, autoCorrectEnabled = false),
                ::next,
            )
            Quiet("Its three letters, such as EUR, USD or INR.")
        }
    }
}

/** Each day turns by itself; one always stays. */
@Composable
private fun WeekSheet(data: WorkspaceData, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    Sheet("Working days", onClosed) { close ->
        SheetRows {
            data.week.forEachIndexed { at, on ->
                val name = weekdayName(MONDAY + at)
                val last = on && data.week.count { it } == 1
                SheetRow(name, if (last) "A week needs a working day" else null, turned = on, onClick = if (last) null else ({
                    haptics.toggle(!on)
                    actions.send(Setup.SetWorkWeek(data.week.mapIndexed { day, was -> if (day == at) !on else was }, data.dayMinutes))
                }))
            }
            MainButton("Done", close, Modifier.padding(start = 10.dp, end = 10.dp, top = 12.dp))
        }
    }
}
