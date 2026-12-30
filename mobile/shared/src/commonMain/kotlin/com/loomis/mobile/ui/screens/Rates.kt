package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Earner
import com.loomis.mobile.ui.model.HourRate
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.RatesData
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.DayTile
import com.loomis.mobile.ui.parts.Dot
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type

private sealed interface RateOver {
    /** Every rate of a person so far. */
    class Of(val user: String) : RateOver

    /** Another one, or the one with this [id] to change. */
    class One(val user: String, val id: String?) : RateOver

    class Remove(val id: String) : RateOver
}

/** What an hour of everyone costs and is billed at, for those who set it. */
@Composable
internal fun RatesPage() {
    Watch(Screen.Rates)
    val data by LocalActions.current.loomis.rates.collectAsStateWithLifecycle()
    val sheets = remember { Sheets<RateOver>() }
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
    val rates = data
    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead { }
        OfflineBanner()
        if (rates == null) return@Column Skeleton()
        Entering {
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 4.dp, bottom = under + 28.dp)) {
                item("head") {
                    Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 14.dp)) {
                        Text("Rates", Modifier.semantics { heading() }, style = type(27f, Strong, -0.03f, 1.16f))
                        Quiet("What an hour of everyone costs and is billed at, in ${rates.currency}. A project can have its own.")
                    }
                }
                itemsIndexed(rates.people, key = { _, one -> one.person.id }) { at, earner ->
                    val now = earner.now
                    val own = earner.rates.mapNotNull { it.project?.id }.distinct().size
                    PanelRow(at, rates.people.size, Modifier.padding(horizontal = 20.dp)) {
                        LinkRow(
                            earner.person.name,
                            now?.words() ?: "No rate yet",
                            { sheets.show(if (earner.rates.isEmpty()) RateOver.One(earner.person.id, null) else RateOver.Of(earner.person.id)) },
                            end = {
                                if (own > 0) Quiet("+${count(own, "project")}", size = 13f)
                                if (now == null) Dot(LoomisTheme.colors.warn.mark, size = 8.dp) else Icon(Icons.Next, null, Modifier.size(15.dp), tint = LoomisTheme.colors.faint)
                            },
                        ) { Avatar(earner.person, size = 40.dp) }
                    }
                }
            }
        }
    }
    if (rates != null) RateSheets(rates, sheets)
}

@Composable
private fun RateSheets(data: RatesData, sheets: Sheets<RateOver>) {
    @Composable
    fun of(user: String, sheet: @Composable (Earner) -> Unit) {
        val earner = data.people.find { it.person.id == user }
        if (earner == null) LaunchedEffect(Unit) { sheets.closed() } else sheet(earner)
    }
    when (val over = sheets.open) {
        null -> Unit
        is RateOver.Of -> of(over.user) { SoFar(it, data.today, sheets) }
        is RateOver.One -> of(over.user) { earner ->
            val was = remember { earner.rates.find { it.id == over.id } }
            val remove = was?.let { { sheets.show(RateOver.Remove(it.id)) } }
            RateSheet(earner.person, data.today, data.currency, was, earner.rates, was?.project, data.projects.takeIf { was == null }, remove, sheets::closed)
        }
        is RateOver.Remove -> {
            val actions = LocalActions.current
            Confirm("Remove this rate?", "The hours it covered count at the rate before it, or at none.", "Remove", { actions.send(Call.RemoveRate(over.id), "Rate removed") }, sheets::closed)
        }
    }
}

@Composable
private fun SoFar(earner: Earner, today: Int, sheets: Sheets<RateOver>) = Sheet("Rates of ${earner.person.name}", sheets::closed) { close ->
    val open = { id: String? -> { sheets.show(RateOver.One(earner.person.id, id)); close() } }
    SheetRows {
        SheetRow("New rate", "From a day on, everywhere or in one project", mark = { Icon(Icons.Plus, null, Modifier.size(20.dp), tint = LoomisTheme.colors.accent) }, onClick = open(null))
        earner.rates.forEach { rate ->
            val place = rate.project?.let { "in ${it.name}" } ?: "in every project"
            SheetRow(rate.words(), "From ${shortDay(rate.from, today)} on, $place" + if (rate.id == earner.now?.id) ". Counts now" else "", onClick = open(rate.id))
        }
    }
}

/** What a rate from the day [from] on does to those there [are] for the same place. */
internal fun effect(are: List<HourRate>, project: String?, from: Int, today: Int): String {
    val here = are.filter { it.project?.id == project }
    val day = shortDay(from, today)
    return when {
        here.any { it.from == from } -> "Replaces the rate that starts $day."
        here.any { it.from < from } -> "Time before $day keeps the rate it had."
        else -> "Counts for time from $day on."
    }
}

/** What an hour of [person] costs from a day on, in the project [place] or in one of [places]. It starts as [was]. */
@Composable
internal fun RateSheet(
    person: Person,
    today: Int,
    currency: String,
    was: HourRate?,
    are: List<HourRate>,
    place: ProjectRef?,
    places: List<ProjectRef>?,
    onRemove: (() -> Unit)?,
    onClosed: () -> Unit,
) {
    val sending = rememberOnce()
    val haptics = LocalHaptics.current
    var cost by rememberSaveable { mutableStateOf(was?.cost?.typed.orEmpty()) }
    var bill by rememberSaveable { mutableStateOf(was?.bill?.typed.orEmpty()) }
    // A rate that is changed keeps its day; one for this project alone starts today.
    var from by rememberSaveable { mutableIntStateOf(was?.from?.takeIf { was.project?.id == place?.id } ?: today) }
    var project by rememberSaveable { mutableStateOf(place?.id) }
    var picking by rememberSaveable { mutableStateOf(false) }
    var dating by rememberSaveable { mutableStateOf(false) }
    var done by remember { mutableStateOf(false) }
    val before = remember { listOf(cost, bill, from, project) }
    val named = (places.orEmpty() + listOfNotNull(place)).find { it.id == project }
    Written({ !done && listOf(cost, bill, from, project) != before }, onClosed) { closed ->
        Sheet("Rate of ${person.name}", closed) { close ->
            fun save() = sending.send(Call.SaveRate(person.id, project, cost, bill, from), "Rate of ${person.name} saved") {
                haptics.confirm()
                done = true
                close()
            }
            Form({ MainButton("Save", ::save, enabled = !sending.busy) }) {
                Typed("An hour costs", cost, { cost = it }, "Like 60 or 75.50", "In $currency.")
                Typed("Billed at", bill, { bill = it }, "Like 120", "What a client pays for an hour. Leave it empty if nobody does.")
                Column(Modifier.layoutOut(12.dp)) {
                    SheetRow("Counts in", end = named?.name ?: "Every project", onClick = if (places == null) null else ({ picking = true }))
                }
                DayTile("From", shortDay(from, today)) { dating = true }
                Quiet(effect(are, project, from, today))
                if (onRemove != null) {
                    TextAction("Remove this rate", {
                        done = true
                        onRemove()
                        close()
                    }, color = LoomisTheme.colors.bad.text, size = 15f)
                }
            }
        }
        if (dating) DaySheet("From which day?", from, today, { if (it != null) from = it }, { dating = false }, needed = true)
        if (picking) {
            val every = Option<String?>(null, "Every project", "Where a project has no rate of its own") { }
            Picker("Where does it count?", listOf(every) + places.orEmpty().map { Option<String?>(it.id, it.name) { ProjectMark(it) } }, setOf(project), { project = it }, { picking = false })
        }
    }
}
