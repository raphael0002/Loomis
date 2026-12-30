package com.loomis.mobile.ui.screens

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.selection.SelectionContainer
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
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.AuditKind
import com.loomis.mobile.ui.model.AuditLog
import com.loomis.mobile.ui.model.Audited
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.Offer
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.DAY_MS
import com.loomis.mobile.ui.parts.DaysSheet
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.Trouble
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.daysBetween
import com.loomis.mobile.ui.parts.dayOf
import com.loomis.mobile.ui.parts.jsonSaver
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.longDay
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.nowMs
import com.loomis.mobile.ui.parts.pastDay
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.parts.timeOf
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.Tone
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.serializer

private val FILTERS = listOf(
    null to "Everything",
    AuditKind.Private to "Private data",
    AuditKind.Role to "Roles",
    AuditKind.Member to "Members",
    AuditKind.Security to "Security",
    AuditKind.Work to "Work",
)

/** How far back the log goes: the days before today, or all of it. */
private val SINCE = listOf(null to "Any time", 0 to "Today", 6 to "Last 7 days", 29 to "Last 30 days", 89 to "Last 90 days")

/** The log is asked for once the typing stops this long. */
private const val TYPED_MS = 250L

/** What else narrows the log than its kind and the words looked for. */
@Serializable
private data class AuditBy(val person: String? = null, val days: Int? = null, val ip: String? = null, val dates: Dates? = null)

@Serializable
private data class Dates(val from: Int, val to: Int)

private sealed interface AuditOver {
    data object People : AuditOver
    data object Since : AuditOver
    data object Dates : AuditOver
    data class About(val entry: Audited) : AuditOver
}

private val Audited.who: String
    get() = by?.name ?: if (left) "Former member" else "Not signed in"

/** What was done, by whom, when and from where, the newest first. */
@Composable
internal fun AuditPage() {
    val actions = LocalActions.current
    val here = LocalHere.current
    val loomis = actions.loomis
    val scope = rememberCoroutineScope()
    val online = LocalSession.current.link == Link.Online
    val sheets = remember { Sheets<AuditOver>() }
    val query = rememberTextFieldState()
    val words = query.text.trim().toString()
    var kind by rememberSaveable { mutableStateOf<AuditKind?>(null) }
    var narrow by rememberSaveable(stateSaver = jsonSaver(AuditBy.serializer())) { mutableStateOf(AuditBy()) }
    var log by remember { mutableStateOf<AuditLog?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var tries by remember { mutableIntStateOf(0) }
    var loading by remember { mutableStateOf(false) }
    fun ask(before: String? = null): Setup.Audit {
        val now = nowMs()
        // When a day here begins.
        fun start(day: Int) = day * DAY_MS - (here.local(now) - now)
        val from = narrow.dates?.from ?: narrow.days?.let { here.today - it }
        return Setup.Audit(kind, words, before, narrow.person, narrow.ip, from?.let(::start), narrow.dates?.let { start(it.to + 1) })
    }
    LaunchedEffect(kind, words, narrow, tries) {
        if (log != null) delay(TYPED_MS)
        loading = false
        val reply = loomis.call(ask())
        problem = reply.error
        reply.read(AuditLog.serializer())?.let {
            log = it
            // Older entries asked for meanwhile belong to the list before.
            loading = false
        }
    }
    LaunchedEffect(online) { if (online && problem != null) tries++ }
    fun older(now: AuditLog) {
        if (loading) return
        loading = true
        scope.launch {
            val reply = loomis.call(ask(now.entries.last().id))
            // Another search answered meanwhile.
            if (log !== now) return@launch
            loading = false
            reply.error?.let(actions::refuse)
            reply.read(AuditLog.serializer())?.let { log = AuditLog(now.entries + it.entries, it.more, now.counts) }
        }
    }
    val again: () -> Unit = {
        problem = null
        tries++
    }
    Watch(Screen.People)
    val everyone by loomis.everyone.collectAsStateWithLifecycle()
    val people = everyone?.members.orEmpty().map { it.person }
    SetupPage("Audit log", ready = log != null, offered = Offer.Audit in LocalSession.current.offers, problem = problem, onAgain = again) {
        val shown = log ?: return@SetupPage
        val all = kind == null && words.isEmpty() && narrow == AuditBy()
        item("search") {
            Column(Modifier.padding(bottom = 6.dp), Arrangement.spacedBy(10.dp)) {
                SoftField(query, "Search what, who, device or address", Modifier.fillMaxWidth(), one = true)
                Chips {
                    val person = narrow.person?.let { id -> people.find { it.id == id }?.name ?: "One person" }
                    ChipButton(person ?: "Anyone", person != null, { sheets.show(AuditOver.People) }, icon = Icons.Person)
                    val time = narrow.dates?.let { daysBetween(it.from, it.to, here.today) } ?: SINCE.first { it.first == narrow.days }.second
                    ChipButton(time, narrow.dates != null || narrow.days != null, { sheets.show(AuditOver.Since) }, icon = Icons.Calendar)
                    narrow.ip?.let { ChipButton("From $it", true, { narrow = narrow.copy(ip = null) }, icon = Icons.Close) }
                }
                Chips {
                    val total = shown.counts.sumOf { it.count }
                    FILTERS.forEach { (one, name) ->
                        // Security finds the sign-ins too.
                        val count = if (one == null) total else shown.counts.filter { it.kind == one || one == AuditKind.Security && it.kind == AuditKind.SignIn }.sumOf { it.count }
                        ChipButton(if (shown.counts.isEmpty()) name else "$name  $count", one == kind, { kind = one })
                    }
                }
            }
        }
        problem?.let { item("problem") { Trouble(it, Modifier.padding(vertical = 8.dp)) } }
        // One card for each day.
        shown.entries.groupBy { dayOf(it.atMs, here) }.forEach { (day, entries) ->
            item("day $day") { Heading(if (day >= here.today - 1) pastDay(day, here.today) else longDay(day), Modifier.padding(top = 16.dp, bottom = 8.dp).then(moves())) }
            itemsIndexed(entries, { _, it -> it.id }) { at, entry -> PanelRow(at, entries.size, moves()) { Entry(entry) { sheets.show(AuditOver.About(entry)) } } }
        }
        if (shown.entries.isEmpty()) {
            item("none") {
                Quiet(if (all) "Nothing here yet. Changes to people, roles, sign-in and work appear in this list." else "Nothing found. Try another word or filter.", Modifier.padding(top = 12.dp), 15f)
            }
        } else {
            item("end") {
                Column(Modifier.padding(top = 16.dp), Arrangement.spacedBy(12.dp)) {
                    if (shown.more) WideButton(if (loading) "Loading…" else "Show older entries", { older(shown) }, outline = true)
                    Quiet("Entries can’t be edited or deleted. They are kept for 2 years.", size = 13.5f)
                }
            }
        }
    }
    when (val over = sheets.open) {
        null -> {}
        AuditOver.People -> Picker("Who did it?", listOf(Option<String?>(null, "Anyone") { Icon(Icons.People, null, Modifier.size(22.dp)) }) + people.map { Option(it.id, it.name) { Avatar(it, size = 32.dp, signed = false) } }, setOf(narrow.person), { narrow = narrow.copy(person = it) }, sheets::closed)
        AuditOver.Since -> Picker(
            "When was it?",
            SINCE.map { (days, name) -> Option(days, name) {} },
            if (narrow.dates == null) setOf(narrow.days) else emptySet(),
            { narrow = narrow.copy(days = it, dates = null) },
            sheets::closed,
            foot = { close ->
                SheetRow("Pick dates", end = narrow.dates?.let { daysBetween(it.from, it.to, here.today) }, chosen = narrow.dates != null) {
                    sheets.show(AuditOver.Dates)
                    close()
                }
            },
        )
        AuditOver.Dates -> DaysSheet("Entries between", narrow.dates?.from, narrow.dates?.to, here.today, { from, to -> narrow = narrow.copy(days = null, dates = Dates(from, to)) }, sheets::closed)
        is AuditOver.About -> About(over.entry, people, sheets::closed) {
            kind = null
            narrow = it
        }
    }
}

/** Chips in a line that runs to both edges of the page. */
@Composable
private fun Chips(content: @Composable RowScope.() -> Unit) =
    Row(Modifier.layoutOut(20.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 20.dp), Arrangement.spacedBy(8.dp), content = content)

private val AuditKind.title: String
    get() = when (this) {
        AuditKind.SignIn -> "Sign-in"
        AuditKind.Unknown -> "Other"
        else -> FILTERS.first { it.first == this }.second
    }

private val AuditKind.icon: ImageVector
    get() = when (this) {
        AuditKind.Role -> Icons.Shield
        AuditKind.Member -> Icons.Invite
        AuditKind.Security -> Icons.Lock
        AuditKind.Private -> Icons.Reports
        AuditKind.SignIn -> Icons.Person
        AuditKind.Work -> Icons.Tasks
        AuditKind.Unknown -> Icons.Clock
    }

private val AuditKind.tone: Tone
    @Composable get() = with(LoomisTheme.colors) {
        when (this@tone) {
            AuditKind.Role -> info
            AuditKind.Member -> ok
            AuditKind.Security -> bad
            AuditKind.Private -> warn
            else -> neutral
        }
    }

@Composable
private fun Entry(entry: Audited, onOpen: () -> Unit) {
    val from = listOf(entry.who, entry.device).filter { it.isNotEmpty() }.joinToString(", ")
    Row(
        Modifier.fillMaxWidth().tap(onOpen, Corners.Control).padding(horizontal = 10.dp, vertical = 10.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        Tile(entry.kind.icon, entry.kind.tone)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(entry.what, style = type(15f, Medium, line = 1.35f))
            Quiet(from, size = 13f)
        }
        Quiet(timeOf(entry.atMs, LocalHere.current), Modifier.padding(top = 2.dp), 13f)
    }
}

/** All that is known about an entry. What was not kept is said, so nobody takes it for a fault of the page. */
@Composable
private fun About(entry: Audited, people: List<Person>, onClosed: () -> Unit, onNarrow: (AuditBy) -> Unit) {
    val here = LocalHere.current
    val facts = listOf(
        "Time" to "${longDay(dayOf(entry.atMs, here))}, ${timeOf(entry.atMs, here)}",
        "Kind" to entry.kind.title,
        "Person" to entry.who,
        "Device" to entry.device,
        "App" to entry.app,
        "Address" to entry.ip,
        "Signed in with" to entry.provider?.name,
        "Sign-in ID" to entry.session,
        "Entry ID" to entry.id,
    )
    Sheet(null, onClosed) { close ->
        SheetRows {
            Row(Modifier.padding(start = 10.dp, end = 10.dp, bottom = 14.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Tile(entry.kind.icon, entry.kind.tone)
                Text(entry.what, Modifier.weight(1f).semantics { heading() }, style = type(18f, Strong, -0.015f, 1.3f))
            }
            Panel(null) {
                SelectionContainer {
                    Column {
                        facts.forEach { (name, value) ->
                            Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.padding(horizontal = 10.dp, vertical = 9.dp), Arrangement.spacedBy(12.dp)) {
                                Quiet(name, Modifier.width(112.dp), 14.5f)
                                Text(value?.ifEmpty { null } ?: "Not recorded", Modifier.weight(1f), if (value.isNullOrEmpty()) LoomisTheme.colors.quiet else LoomisTheme.colors.text, style = type(14.5f, line = 1.4f, figures = true))
                            }
                        }
                    }
                }
            }
            entry.by?.takeIf { by -> people.any { it.id == by.id } }?.let { by ->
                SheetRow("Everything this person did", mark = { Icon(Icons.Person, null, Modifier.size(20.dp)) }) {
                    onNarrow(AuditBy(person = by.id))
                    close()
                }
            }
            entry.ip?.let { ip ->
                SheetRow("Everything from this address", mark = { Icon(Icons.Search, null, Modifier.size(20.dp)) }) {
                    onNarrow(AuditBy(ip = ip))
                    close()
                }
            }
        }
    }
}
