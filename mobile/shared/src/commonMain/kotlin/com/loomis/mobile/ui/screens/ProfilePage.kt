package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.TimePicker
import androidx.compose.material3.TimePickerDefaults
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.ProfileChange
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.ProfileData
import com.loomis.mobile.ui.parts.Hero
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.StatusPill
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.clockTime
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.hm
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme

private sealed interface ProfileOver {
    data object Name : ProfileOver
    data object Title : ProfileOver
    data object Week : ProfileOver
    data object OtherWeek : ProfileOver
    data object Hours : ProfileOver
    data object Starts : ProfileOver
    data class Ends(val starts: Int) : ProfileOver
}

/** The weeks most people have, in minutes. */
private val WEEKS = listOf(2400, 2250, 2100, 1920, 1200)

/** The days most people have, from when to when. */
private val DAYS = listOf(480 to 990, 540 to 1080, 600 to 1140)

/** "40 hours", "37.5 hours", "37h 20m". */
internal fun weekWords(minutes: Int): String = when {
    minutes % 60 == 0 -> count(minutes / 60, "hour")
    minutes % 30 == 0 -> "${minutes / 60}.5 hours"
    else -> hm(minutes)
}

/** Who this person is to the others, and when they work. */
@Composable
internal fun ProfilePage() {
    Watch(Screen.Profile)
    val go = LocalGo.current
    val data by LocalActions.current.loomis.profile.collectAsStateWithLifecycle()
    val session = LocalSession.current
    val here = LocalHere.current
    val step = rememberSecondStep()
    val sheets = remember { Sheets<ProfileOver>() }
    SetupPage(null, ready = data != null) {
        val shown = data ?: return@SetupPage
        item("hero") {
            Hero(session.me.copy(name = shown.name), listOf(shown.title, session.workspaceName).filter { it.isNotEmpty() }.joinToString(" at "), size = 104.dp, onPicture = { go.open(Over.Portrait(workspace = false)) }) {
                StatusPill(session.me.presence, session.said(here), Modifier.padding(top = 10.dp)) { go.open(Over.Status) }
            }
        }
        item("who") { Who(shown, sheets) }
        item("hours") { Hours(shown, sheets) }
        item("devices") {
            Panel("Safety", Modifier.padding(top = 24.dp)) {
                SheetRow("Signed-in devices", "Where you are signed in, and signing out there", mark = { Tile(Icons.Screen) }) { go.devices() }
                if (step?.offered == true) {
                    SheetRow("Second step", "A code from an app, for workspaces that ask for it", end = if (step.on) "On" else "Off", mark = { Tile(Icons.Shield) }) { go.open(Over.SecondStep(pass = false)) }
                }
            }
        }
    }
    data?.let { ProfileSheets(it, sheets) }
}

@Composable
private fun Who(data: ProfileData, sheets: Sheets<ProfileOver>) = Panel("About you", Modifier.padding(top = 24.dp)) {
    SheetRow("Name", end = data.name, mark = { Tile(Icons.Person) }) { sheets.show(ProfileOver.Name) }
    SheetRow("Job title", end = data.title.ifEmpty { "Add" }, mark = { Tile(Icons.Tag) }) { sheets.show(ProfileOver.Title) }
    SheetRow("Email", data.email, mark = { Tile(Icons.Mail) }, onClick = null)
}

@Composable
private fun Hours(data: ProfileData, sheets: Sheets<ProfileOver>) {
    val full = LocalHere.current.fullDay
    Panel("Working hours", Modifier.padding(top = 24.dp)) {
        SheetRow(
            "Agreed week",
            if (data.canSetWeek) "Used for your timesheet and planned work" else "Someone who manages members sets it",
            end = weekWords(data.weekMinutes),
            mark = { Tile(Icons.Calendar) },
            onClick = if (data.canSetWeek) ({ sheets.show(ProfileOver.Week) }) else null,
        )
        SheetRow("Usual day", "Teammates see it before they write to you", end = dayWords(data.starts, data.ends, full), mark = { Tile(Icons.Clock) }) { sheets.show(ProfileOver.Hours) }
        SheetRow("Time zone", "The same for the whole workspace", end = zoneWords(data.zone), mark = { Tile(Icons.Today) }, onClick = null)
    }
}

/** "9:00 am to 6:00 pm". */
internal fun dayWords(starts: Int?, ends: Int?, fullDay: Boolean): String =
    if (starts == null || ends == null) "Not set" else "${clockTime(starts, fullDay)} to ${clockTime(ends, fullDay)}"

internal fun zoneWords(zone: String): String = zone.replace('_', ' ')

@Composable
private fun ProfileSheets(data: ProfileData, sheets: Sheets<ProfileOver>) {
    val actions = LocalActions.current
    val full = LocalHere.current.fullDay
    fun day(starts: Int?, ends: Int?) = actions.send(
        Setup.EditProfile(ProfileChange.Day(starts, ends)),
        if (starts == null) "Your usual day is not set" else "Your usual day is ${dayWords(starts, ends, full)}",
    )
    when (val sheet = sheets.open) {
        null -> {}
        ProfileOver.Name -> WordSheet("Your name", data.name, "What are you called?", "Shown on tasks, chat and reports.", { "You are $it now" }, { Setup.EditProfile(ProfileChange.Name(it)) }, sheets::closed)
        ProfileOver.Title -> WordSheet(
            "Job title",
            data.title,
            "What do you do?",
            "Helps new people know who does what. Leave it empty to show your role.",
            { "Profile saved" },
            { Setup.EditProfile(ProfileChange.Title(it)) },
            sheets::closed,
            optional = true,
        )
        ProfileOver.Week -> Picker(
            "How long is your week?",
            (WEEKS + data.weekMinutes).distinct().sortedDescending().map { Option(it, weekWords(it)) {} },
            setOf(data.weekMinutes),
            { if (it != data.weekMinutes) actions.send(Setup.SetHours(hm(it)), "Your week is now ${weekWords(it)}") },
            sheets::closed,
            foot = { close ->
                SheetRow("Something else") {
                    sheets.show(ProfileOver.OtherWeek)
                    close()
                }
            },
        )
        ProfileOver.OtherWeek -> WordSheet("Your week", "", "37h 30m", "The hours you agreed to work in a week, such as 38 or 37h 30m.", { "Your week is saved" }, { Setup.SetHours(it) }, sheets::closed)
        ProfileOver.Hours -> Picker(
            "When do you work?",
            (listOfNotNull(data.starts?.let { from -> data.ends?.let { from to it } }) + DAYS).distinct().map { Option<Pair<Int, Int>?>(it, dayWords(it.first, it.second, full)) {} } + Option(null, "Not set") {},
            setOf(data.starts?.let { from -> data.ends?.let { from to it } }),
            { day(it?.first, it?.second) },
            sheets::closed,
            foot = { close ->
                SheetRow("Other times") {
                    sheets.show(ProfileOver.Starts)
                    close()
                }
            },
        )
        ProfileOver.Starts -> MinuteSheet("When do you start?", data.starts ?: DAYS[1].first, "Next", sheets::closed) { sheets.show(ProfileOver.Ends(it)) }
        is ProfileOver.Ends -> MinuteSheet("When do you finish?", data.ends ?: DAYS[1].second, "Save", sheets::closed) { day(sheet.starts, it) }
    }
}

/** A time of day, on the clock the task dates have. */
@Composable
private fun MinuteSheet(title: String, start: Int, act: String, onClosed: () -> Unit, onPick: (Int) -> Unit) {
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    val state = rememberTimePickerState(start / 60, start % 60, LocalHere.current.fullDay)
    Sheet(title, onClosed) { close ->
        Column(
            Modifier.verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 22.dp),
            Arrangement.spacedBy(10.dp),
            Alignment.CenterHorizontally,
        ) {
            TimePicker(state, colors = TimePickerDefaults.colors(clockDialColor = colors.track, selectorColor = colors.accent, periodSelectorBorderColor = colors.track))
            MainButton(act, {
                haptics.tick()
                onPick(state.hour * 60 + state.minute)
                close()
            })
        }
    }
}
