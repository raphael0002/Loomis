package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.Listing
import com.loomis.mobile.ui.model.Month
import com.loomis.mobile.ui.model.Part
import com.loomis.mobile.ui.model.RuleChoice
import com.loomis.mobile.ui.model.Storage
import com.loomis.mobile.ui.model.StorageRules
import com.loomis.mobile.ui.model.StoredList
import com.loomis.mobile.ui.parts.ChartCard
import com.loomis.mobile.ui.parts.ColumnChart
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Counted
import com.loomis.mobile.ui.parts.Donut
import com.loomis.mobile.ui.parts.Dot
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Layer
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MONTHS
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.Notice
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Wedge
import com.loomis.mobile.ui.parts.arrives
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.named
import com.loomis.mobile.ui.parts.parted
import com.loomis.mobile.ui.parts.rememberWeek
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.serializer

/** A change reaches the server a moment after it was made; what is counted there is asked for once it has. */
internal const val SETTLED_MS = 700L

/** What the page adds up by. */
private enum class By(val title: String) { Kind("Kind"), Project("Project"), Person("Person") }

/** The settings for files, each with its own sheet. [why] says there what it does. */
private enum class Rule(val title: String, val why: String) {
    Quality("Quality of previews", "The file itself is always kept as it was uploaded."),
    Largest("Largest file", "Larger files are refused, with a word why."),
    Kinds("Kinds that may be uploaded", "Programs never are, whatever is chosen here."),
    Trash("Deleted files stay in the trash", "After that they are erased for good."),
    Space("Room for all files", "When it is used up, nothing more can be uploaded."),
}

private fun StorageRules.choices(rule: Rule): List<RuleChoice>? = when (rule) {
    Rule.Quality -> quality
    Rule.Largest -> largest
    Rule.Kinds -> kinds
    Rule.Trash -> trash
    Rule.Space -> space
}

private fun StorageRules.now(rule: Rule): String = when (rule) {
    Rule.Largest -> largestNow
    Rule.Kinds -> kindsNow
    else -> choices(rule)?.find { it.on }?.name.orEmpty()
}

private sealed interface StorageOver {
    data object Empty : StorageOver
    data class Set(val rule: Rule) : StorageOver
    data class Shorten(val to: RuleChoice) : StorageOver
}

/** What the workspace keeps, how much room it takes, and what may be uploaded. For owners and admins. */
@Composable
internal fun StoragePage() {
    val actions = LocalActions.current
    val loomis = actions.loomis
    val scope = rememberCoroutineScope()
    val haptics = LocalHaptics.current
    val online = LocalSession.current.link == Link.Online
    val sheets = remember { Sheets<StorageOver>() }
    var kept by remember { mutableStateOf<Storage?>(null) }
    var rules by remember { mutableStateOf<StorageRules?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var unruly by remember { mutableStateOf<String?>(null) }
    var saving by remember { mutableStateOf<RuleChoice?>(null) }
    var tries by remember { mutableIntStateOf(0) }

    suspend fun askRules() {
        val reply = loomis.call(Call.StorageRules)
        reply.read(StorageRules.serializer())?.let { rules = it }
        unruly = reply.error
    }
    LaunchedEffect(tries, online, actions.changes) {
        if (kept != null) delay(SETTLED_MS)
        val reply = loomis.call(Call.Storage)
        reply.read(Storage.serializer())?.let { kept = it }
        problem = reply.error
    }
    LaunchedEffect(tries, online) { askRules() }

    // One at a time: each choice holds all the rules, so a second would take back the first.
    val take = { choice: RuleChoice ->
        if (saving == null) {
            saving = choice
            // Also after a refusal: what holds is what the server says.
            val after = {
                scope.launch {
                    askRules()
                    saving = null
                }
                Unit
            }
            actions.send(Call.SetStorageRules(choice.rules), failed = after) { after() }
        }
    }

    Floating(null, null) {
        SetupPage("Files", ready = kept != null, problem = problem, onAgain = {
            problem = null
            tries++
        }) {
            val storage = kept ?: return@SetupPage
            storage.warning?.let { item("warning") { Notice(Icons.Warning, "Little room is left", it, LoomisTheme.colors.bad, Modifier.arrives().padding(bottom = 18.dp).semantics { liveRegion = LiveRegionMode.Polite }) } }
            item("used") { Used(storage, Modifier.arrives()) }
            if (storage.files.files + storage.trash.files > 0) item("months") { Months(storage.months, Modifier.arrives().padding(top = 22.dp)) }
            item("ways") { Ways(storage, Modifier.arrives().padding(top = 22.dp)) { sheets.show(StorageOver.Empty) } }
            if (storage.health.isNotEmpty()) item("health") { Column(Modifier.padding(start = 4.dp, end = 4.dp, top = 12.dp)) { storage.health.forEach { Quiet(it, size = 13.5f) } } }
            settings(rules, unruly, { tries++ }) { sheets.show(StorageOver.Set(it)) }
        }
    }

    when (val sheet = sheets.open) {
        null -> {}
        StorageOver.Empty -> Confirm(
            "Empty the trash?",
            kept?.trash.let { trash ->
                "${count(trash?.files ?: 0, "file")} of up to ${trash?.room} leave the server for good, and nobody can bring them back. Files in projects you are not in stay."
            },
            "Empty the trash",
            {
                actions.send(Call.EmptyFileTrash) { reply ->
                    haptics.confirm()
                    actions.say("Erased ${count(reply.read(Int.serializer()) ?: 0, "file")} for good")
                }
            },
            sheets::closed,
        )
        is StorageOver.Set -> {
            val choices = rules?.choices(sheet.rule).orEmpty()
            val choose = { choice: RuleChoice ->
                // A shorter time erases files at the next clean-up. The choices go from short to long.
                val shorter = sheet.rule == Rule.Trash && choices.indexOf(choice) < choices.indexOfFirst { it.on }
                if (shorter) sheets.show(StorageOver.Shorten(choice)) else take(choice)
            }
            RuleSheet(sheet.rule, choices, saving, choose, sheets::closed)
        }
        is StorageOver.Shorten -> Confirm(
            "Keep deleted files for ${sheet.to.name}?",
            "Files that were deleted more than ${sheet.to.name} ago are erased for good, and nobody can bring them back.",
            "Shorten the time",
            { take(sheet.to) },
            sheets::closed,
        )
    }
}

/** How much room is used, as a ring of what takes it. A tap on a part lists the files behind it. */
@Composable
private fun Used(storage: Storage, modifier: Modifier) = Column(modifier, Arrangement.spacedBy(12.dp)) {
    val colors = LoomisTheme.colors
    val go = LocalGo.current
    var by by rememberSaveable { mutableStateOf(By.Kind) }
    val parts = when (by) {
        By.Kind -> storage.kinds
        By.Project -> storage.projects
        By.Person -> storage.people
    }
    val inks = parts.indices.map { colors.chosen(projectColors[it % projectColors.size].first) }
    Segments(By.entries.map { it to it.title }, by, { by = it })
    Entering {
        Panel(null) {
            Row(Modifier.padding(16.dp), Arrangement.spacedBy(18.dp), Alignment.CenterVertically) {
                Donut(parts.mapIndexed { at, part -> Wedge(part.name, inks[at], part.percent.toLong(), part.room) }) {
                    Counted(storage.used, type(19f, Strong, -0.025f, 1.2f, figures = true))
                }
                Column(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
                    Text(storage.limit?.let { "${storage.used} of $it used" } ?: "${storage.used} used", style = type(16f, Strong, -0.01f, 1.3f))
                    val percent = storage.percent
                    if (percent == null) Quiet("No limit is set", size = 13f)
                    else Meter(percent / 100f, if (percent >= FULL) colors.bad.mark else colors.accent, Modifier.padding(vertical = 2.dp).fillMaxWidth())
                    storage.hidden?.let { Quiet("${it.room} of it in projects and chats you are not in. Only counted, never listed.", size = 13f) }
                }
            }
            if (parts.isEmpty()) Quiet("No files yet. Files added to tasks, documents and chats are counted here.", Modifier.padding(start = 16.dp, end = 16.dp, bottom = 16.dp), 14f)
            parts.forEachIndexed { at, part -> PartRow(part, inks[at]) { go.stored(Listing(StoredList.Largest, kind = part.kind, project = part.project, person = part.person)) } }
        }
    }
}

/** From here the bar is red: soon nothing more can be uploaded. */
private const val FULL = 95

/** The ways from here to the files themselves. */
@Composable
private fun Ways(storage: Storage, modifier: Modifier, onEmpty: () -> Unit) {
    val go = LocalGo.current
    Panel("The files", modifier) {
        SheetRow("All files", "${count(storage.files.files, "file")}, ${storage.files.room} together", mark = { Tile(Icons.Folder) }) { go.stored(Listing(StoredList.Newest)) }
        SheetRow("Largest files", "What to look at when room runs out", mark = { Tile(Icons.Reports) }) { go.stored(Listing(StoredList.Largest)) }
        val room = if (storage.trash.files == 0) "Empty" else "${count(storage.trash.files, "file")}, ${storage.trash.room}"
        SheetRow("Trash", room, mark = { Tile(Icons.Bin) }) { go.stored(Listing(StoredList.Trash)) }
        if (storage.trash.files > 0) SheetRow("Empty the trash\u2026", color = LoomisTheme.colors.bad.text, mark = { Tile(Icons.Close, LoomisTheme.colors.bad) }, onClick = onEmpty)
    }
}

@Composable
private fun PartRow(part: Part, color: Color, onClick: () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        Modifier.fillMaxWidth().tap(onClick, label = "Show these files").parted(38.dp).heightIn(min = 52.dp).padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Dot(color, size = 10.dp)
        Column(Modifier.weight(1f)) {
            Text(part.name, style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Quiet(count(part.files, "file"), size = 13f)
        }
        Text(part.room, style = type(14f, Medium, figures = true))
        Icon(Icons.Next, null, Modifier.size(15.dp), tint = colors.faint)
    }
}

/** What each month added. */
@Composable
private fun Months(months: List<Month>, modifier: Modifier) {
    if (months.isEmpty()) return
    val at = rememberWeek(months.map { it.year * 12 + it.month })
    val names = months.map { it.named }
    val added = Layer("Added", LoomisTheme.colors.chosen("#6366F1"), months.map { it.percent.toLong() }, months.map { it.room })
    val marks = months.mapIndexed { i, month -> if (named(i, months.size)) MONTHS[month.month - 1].take(3) else "" }
    ChartCard("Added in the last 12 months", names[at.at], names, listOf(Triple(added.name, added.color, added.shown)), at, modifier) { ColumnChart(listOf(added), names, marks, at) }
}

private val Month.named: String get() = "${MONTHS[month - 1]} $year"

private fun LazyListScope.settings(rules: StorageRules?, problem: String?, onRetry: () -> Unit, onOpen: (Rule) -> Unit) {
    item("settings") { Heading("Settings for files", Modifier.arrives().padding(start = 4.dp, top = 24.dp, bottom = 8.dp)) }
    if (rules == null) {
        item("no settings") {
            Column(Modifier.padding(horizontal = 4.dp)) {
                Quiet(problem ?: "Loading", size = 14.5f)
                if (problem != null) TextAction("Try again", onRetry)
            }
        }
        return
    }
    item("rules") {
        Panel(null, Modifier.arrives()) {
            Rule.entries.filter { rules.choices(it) != null }.forEach { rule -> SheetRow(rule.title, rules.now(rule)) { onOpen(rule) } }
        }
    }
}

/** The choices of one setting. The kinds are turned on and off one after the other, and the last one stays on. */
@Composable
private fun RuleSheet(rule: Rule, choices: List<RuleChoice>, saving: RuleChoice?, onTake: (RuleChoice) -> Unit, onClosed: () -> Unit) {
    val haptics = LocalHaptics.current
    Sheet(rule.title, onClosed) { close ->
        Quiet(rule.why, Modifier.padding(start = 22.dp, end = 22.dp, bottom = 8.dp), 14.5f)
        SheetRows {
            choices.forEach { choice ->
                if (rule == Rule.Kinds) {
                    val last = choice.on && choices.count { it.on } == 1
                    val on = choice.on != (choice == saving)
                    SheetRow(choice.name, turned = on, onClick = if (last) null else ({ haptics.toggle(!on); onTake(choice) }))
                } else {
                    SheetRow(choice.name, choice.detail, chosen = choice.on) {
                        haptics.tick()
                        if (!choice.on) onTake(choice)
                        close()
                    }
                }
            }
        }
    }
}
