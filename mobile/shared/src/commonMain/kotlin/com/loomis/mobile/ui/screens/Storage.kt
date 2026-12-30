package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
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
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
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
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MONTHS
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Meter
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.theme.Corners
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
    val list = rememberLazyListState()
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

    Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground)) {
        PageHead { }
        OfflineBanner()
        val storage = kept
        if (storage == null) {
            val why = problem ?: return@Column Skeleton()
            Message(Icons.Offline, "Not loaded", why, action = "Try again") {
                problem = null
                tries++
            }
            return@Column
        }
        val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()
        LazyColumn(Modifier.fillMaxSize(), list, contentPadding = PaddingValues(bottom = under + 28.dp)) {
            item("head") { Used(storage) }
            item("ways") { Ways(storage) { sheets.show(StorageOver.Empty) } }
            item("parts") { Parts(storage) }
            if (storage.files.files + storage.trash.files > 0) item("months") { Months(storage.months) }
            items(storage.health) { Quiet(it, Modifier.padding(horizontal = 20.dp, vertical = 5.dp)) }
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

@Composable
private fun Used(storage: Storage) = Column(Modifier.padding(horizontal = 20.dp), Arrangement.spacedBy(8.dp)) {
    val colors = LoomisTheme.colors
    Text("Files", Modifier.semantics { heading() }, style = type(27f, Strong, -0.03f, 1.16f))
    Quiet("What this workspace keeps, how much room it takes, and what may be uploaded.", size = 14.5f)
    storage.warning?.let {
        Text(
            it,
            Modifier.padding(top = 6.dp).fillMaxWidth().background(colors.bad.fill, Corners.Control).padding(horizontal = 16.dp, vertical = 12.dp).semantics { liveRegion = LiveRegionMode.Polite },
            colors.bad.text,
            style = type(14.5f, Medium, line = 1.4f),
        )
    }
    Row(Modifier.padding(top = 10.dp).semantics(mergeDescendants = true) { }, Arrangement.spacedBy(8.dp), Alignment.Bottom) {
        Text(storage.used, style = type(32f, Strong, -0.03f, figures = true))
        Quiet(storage.limit?.let { "used of $it allowed" } ?: "used. No limit is set", Modifier.weight(1f).padding(bottom = 5.dp), 14.5f)
    }
    storage.percent?.let { Meter(it / 100f, if (it >= FULL) colors.bad.mark else colors.accent, Modifier.fillMaxWidth()) }
    storage.hidden?.let { Quiet("${it.room} of it in projects and chats you are not in. Only counted, never listed.", size = 13.5f) }
}

/** From here the bar is red: soon nothing more can be uploaded. */
private const val FULL = 95

/** The ways from here to the files themselves. */
@Composable
private fun Ways(storage: Storage, onEmpty: () -> Unit) = Column(Modifier.padding(top = 14.dp)) {
    val go = LocalGo.current
    Panel(null, Modifier.padding(start = 20.dp, end = 20.dp, top = 8.dp)) {
        SheetRow("All files", "${count(storage.files.files, "file")}, ${storage.files.room} together", mark = { Tile(Icons.Folder) }) { go.stored(Listing(StoredList.Newest)) }
        SheetRow("Largest files", "What to look at when room runs out", mark = { Tile(Icons.Reports) }) { go.stored(Listing(StoredList.Largest)) }
        val room = if (storage.trash.files == 0) "Empty" else "${count(storage.trash.files, "file")}, ${storage.trash.room}"
        SheetRow("Trash", room, mark = { Tile(Icons.Bin) }) { go.stored(Listing(StoredList.Trash)) }
        if (storage.trash.files > 0) SheetRow("Empty the trash\u2026", color = LoomisTheme.colors.bad.text, mark = { Tile(Icons.Close, LoomisTheme.colors.bad) }, onClick = onEmpty)
    }
}

/** What takes the most room. A tap lists the files behind a part. */
@Composable
private fun Parts(storage: Storage) = Column(Modifier.padding(top = 22.dp)) {
    val go = LocalGo.current
    var by by rememberSaveable { mutableStateOf(By.Kind) }
    Heading("Where the room goes", Modifier.padding(horizontal = 20.dp))
    Segments(By.entries.map { it to it.title }, by, { by = it }, Modifier.padding(horizontal = 20.dp, vertical = 12.dp))
    val parts = when (by) {
        By.Kind -> storage.kinds
        By.Project -> storage.projects
        By.Person -> storage.people
    }
    if (parts.isEmpty()) Quiet("No files yet. Files added to tasks, documents and chats are counted here.", Modifier.padding(horizontal = 20.dp, vertical = 8.dp), 14.5f)
    parts.forEach { part -> PartRow(part) { go.stored(Listing(StoredList.Largest, kind = part.kind, project = part.project, person = part.person)) } }
}

@Composable
private fun PartRow(part: Part, onClick: () -> Unit) = Column(
    Modifier.fillMaxWidth().tap(onClick, label = "Show these files").heightIn(min = 62.dp).padding(horizontal = 20.dp, vertical = 10.dp),
    Arrangement.spacedBy(8.dp, Alignment.CenterVertically),
) {
    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(part.name, Modifier.weight(1f), style = type(15.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
        Quiet("${count(part.files, "file")}, ${part.room}", size = 13.5f)
    }
    Meter(part.percent / 100f, LoomisTheme.colors.accent, Modifier.fillMaxWidth())
}

/** What each month added. The one that is tapped is told in words; at first it is this one. */
@Composable
private fun Months(months: List<Month>) = Column(Modifier.padding(start = 20.dp, end = 20.dp, top = 26.dp, bottom = 14.dp)) {
    val colors = LoomisTheme.colors
    val haptics = LocalHaptics.current
    var at by rememberSaveable { mutableIntStateOf(months.lastIndex) }
    Heading("Added in the last 12 months")
    months.getOrNull(at)?.let { Quiet("${it.room} in ${it.named}", Modifier.padding(top = 4.dp), 14.5f) }
    val pick = { i: Int ->
        if (i != at) haptics.tick()
        at = i
    }
    // A bar is narrower than a finger, so sliding along them chooses too.
    val slide = Modifier.pointerInput(months.size) {
        detectHorizontalDragGestures { change, _ -> pick((change.position.x / size.width * months.size).toInt().coerceIn(months.indices)) }
    }
    Row(Modifier.padding(top = 12.dp).fillMaxWidth().height(120.dp).then(slide).selectableGroup()) {
        months.forEachIndexed { i, month ->
            Box(
                Modifier.weight(1f).fillMaxHeight().selectable(i == at, remember { MutableInteractionSource() }, null, role = Role.Tab, onClick = { pick(i) })
                    .semantics { contentDescription = "${month.named}, ${month.room}" }.padding(horizontal = 3.dp),
                Alignment.BottomCenter,
            ) {
                // A month without files keeps a low bar, so there is something to tap.
                Box(Modifier.fillMaxWidth().fillMaxHeight(month.percent.coerceAtLeast(4) / 100f).background(if (i == at) colors.accent else colors.track, Corners.Small))
            }
        }
    }
}

private val Month.named: String get() = "${MONTHS[month - 1]} $year"

private fun LazyListScope.settings(rules: StorageRules?, problem: String?, onRetry: () -> Unit, onOpen: (Rule) -> Unit) {
    item("settings") { Heading("Settings for files", Modifier.padding(start = 20.dp, end = 20.dp, top = 20.dp, bottom = 10.dp)) }
    if (rules == null) {
        item("no settings") {
            Column(Modifier.padding(horizontal = 20.dp, vertical = 8.dp)) {
                Quiet(problem ?: "Loading", size = 14.5f)
                if (problem != null) TextAction("Try again", onRetry)
            }
        }
        return
    }
    item("rules") {
        Panel(null, Modifier.padding(horizontal = 20.dp, vertical = 6.dp)) {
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
