package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Loomis
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.ui.model.FileKind
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.Listing
import com.loomis.mobile.ui.model.Place
import com.loomis.mobile.ui.model.StoredFile
import com.loomis.mobile.ui.model.StoredFiles
import com.loomis.mobile.ui.model.StoredList
import com.loomis.mobile.ui.model.Thing
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.ProjectMark
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.Tick
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.fileSize
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

private sealed interface StoredOver {
    data object Which : StoredOver
    data object Kind : StoredOver
    data object Project : StoredOver
    data object Person : StoredOver
    data object Days : StoredOver
    data class About(val one: StoredFile) : StoredOver
    data class Delete(val some: List<StoredFile>) : StoredOver
    data class Erase(val some: List<StoredFile>) : StoredOver
}

private val StoredList.title: String
    get() = when (this) {
        StoredList.Newest -> "Newest"
        StoredList.Largest -> "Largest"
        StoredList.Trash -> "Trash"
        StoredList.Unsent -> "Not sent"
        StoredList.Failed -> "No preview"
    }

private val DAYS = listOf(null to "Any time", 7 to "Last 7 days", 30 to "Last 30 days", 365 to "Last year")

private val KeptListing = Saver<Listing, String>({ LoomisJson.encodeToString(it) }, { LoomisJson.decodeFromString(it) })

private val List<StoredFile>.things: List<Thing> get() = map { Thing.File(it.file.id) }
private val List<StoredFile>.room: String get() = fileSize(sumOf { it.file.size })

/** The files the server has listed so far. */
@Stable
private class Shelf(private val loomis: Loomis) {
    var got by mutableStateOf<StoredFiles?>(null)
        private set
    var problem by mutableStateOf<String?>(null)
    var busy by mutableStateOf(false)
        private set
    private var listing: Listing? = null

    /** Lists afresh, at least [had] files if there are so many, so that who comes back finds their place. */
    suspend fun open(next: Listing, had: Int) {
        val same = next == listing
        listing = next
        var all: StoredFiles? = null
        do {
            val before = all?.files?.size
            // Files of another list do not stay under the new filters.
            all = after(next, all) ?: return run { if (!same) got = null }
        } while (all.more && all.files.size < had && all.files.size != before)
        got = all
    }

    suspend fun more() {
        val asked = listing ?: return
        if (busy) return
        busy = true
        val next = after(asked, got)
        // The filters may be others by now.
        if (next != null && asked == listing) got = next
        busy = false
    }

    private suspend fun after(asked: Listing, before: StoredFiles?): StoredFiles? {
        val shown = before?.files.orEmpty()
        val reply = loomis.call(Call.ListFiles(asked.copy(skip = shown.size)))
        problem = reply.error
        // A file that was added meanwhile moves the others on: some come twice.
        return reply.read(StoredFiles.serializer())?.let { it.copy(files = (shown + it.files).distinctBy { one -> one.file.id }) }
    }

    /** Off the list at once; the next one from the server says what holds. */
    fun drop(some: List<StoredFile>) {
        got = got?.let { it.copy(files = it.files - some.toSet()) }
    }
}

/** The files of the whole workspace, or those of a part of it. For owners and admins. */
@Composable
internal fun StoredPage(start: Listing) {
    val actions = LocalActions.current
    val go = LocalGo.current
    val haptics = LocalHaptics.current
    val scope = rememberCoroutineScope()
    val online = LocalSession.current.link == Link.Online
    val sheets = remember { Sheets<StoredOver>() }
    val shelf = remember { Shelf(actions.loomis) }
    val list = rememberLazyListState()
    var listing by rememberSaveable(stateSaver = KeptListing) { mutableStateOf(start) }
    val words = rememberTextFieldState(start.text)
    var had by rememberSaveable { mutableIntStateOf(0) }
    var tries by remember { mutableIntStateOf(0) }
    var picked by rememberSaveable { mutableStateOf(emptyList<String>()) }

    val typed = words.text.toString()
    LaunchedEffect(typed) {
        if (typed == listing.text) return@LaunchedEffect
        delay(TYPING_MS)
        listing = listing.copy(text = typed)
        had = 0
    }
    LaunchedEffect(listing, online, tries) {
        shelf.open(listing, had)
        had = shelf.got?.files?.size ?: 0
    }
    LaunchedEffect(actions.changes) {
        if (shelf.got == null) return@LaunchedEffect
        delay(SETTLED_MS)
        shelf.open(listing, had)
    }
    val show = { next: Listing ->
        listing = next
        had = 0
        picked = emptyList()
        list.requestScrollToItem(0)
    }

    val got = shelf.got
    val trash = listing.list == StoredList.Trash
    val chosen = got?.files.orEmpty().filter { it.file.id in picked }
    val choosing = chosen.isNotEmpty()
    val pick = { one: StoredFile ->
        haptics.tick()
        picked = if (one.file.id in picked) picked - one.file.id else picked + one.file.id
    }
    val done = { some: List<StoredFile> ->
        shelf.drop(some)
        picked = emptyList()
    }
    val visit = { one: StoredFile ->
        scope.launch { go.toPlace(one, actions) }
        Unit
    }
    NavigationBackHandler(rememberNavigationEventState(NavigationEventInfo.None), isBackEnabled = choosing, onBackCompleted = { picked = emptyList() })
    val under = WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding()

    Box(Modifier.fillMaxSize().background(LoomisTheme.colors.ground).imePadding()) {
        Column(Modifier.fillMaxSize()) {
            PageHead(onBack = { if (choosing) picked = emptyList() else go.back() }) { }
            OfflineBanner()
            LazyColumn(Modifier.fillMaxSize(), list, contentPadding = PaddingValues(bottom = under + 28.dp + if (choosing) CHOSEN_BAR else 0.dp)) {
                item("head") {
                    Column(Modifier.padding(bottom = 8.dp), Arrangement.spacedBy(12.dp)) {
                        Text("Files of the workspace", Modifier.padding(horizontal = 20.dp).semantics { heading() }, style = type(27f, Strong, -0.03f, 1.16f))
                        Row(Modifier.padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                            SoftField(words, "Search files by name", Modifier.weight(1f), one = true, keyboard = KeyboardOptions(imeAction = ImeAction.Search))
                            if (words.text.isNotEmpty()) IconAction(Icons.Close, "Clear the search", { words.clearText() }, Modifier.offset(x = 8.dp), size = 20.dp)
                        }
                        Filters(listing, got, sheets)
                    }
                }
                when {
                    shelf.problem != null && got == null -> item("problem") {
                        Message(Icons.Offline, "Not loaded", shelf.problem.orEmpty(), action = "Try again") {
                            shelf.problem = null
                            tries++
                        }
                    }
                    got == null -> item("waiting") { Skeleton() }
                    got.files.isEmpty() -> item("nothing") { NoFiles(listing) }
                }
                items(got?.files.orEmpty(), key = { it.file.id }) { one ->
                    val open = {
                        when {
                            choosing -> if (one.alone) pick(one) else haptics.reject()
                            trash -> sheets.show(StoredOver.About(one))
                            else -> visit(one)
                        }
                    }
                    StoredRow(one, if (choosing) one in chosen else null, moves(), open, { pick(one) }.takeIf { one.alone }) { sheets.show(StoredOver.About(one)) }
                }
                if (got?.more == true) {
                    item("more") {
                        val more = {
                            scope.launch {
                                shelf.more()
                                shelf.problem?.let(actions::refuse)
                                had = shelf.got?.files?.size ?: 0
                            }
                            Unit
                        }
                        WideButton(if (shelf.busy) "Loading" else "Show more", more, Modifier.padding(horizontal = 20.dp, vertical = 14.dp), outline = true)
                    }
                }
            }
        }
        if (choosing) {
            ChosenActions("${chosen.size} chosen, ${chosen.room}", Modifier.align(Alignment.BottomCenter).padding(start = 12.dp, end = 12.dp, bottom = under + 12.dp), { picked = emptyList() }) {
                if (trash) {
                    BarAction("Restore") { actions.bringBack(chosen, done) }
                    BarAction("Erase") { sheets.show(StoredOver.Erase(chosen)) }
                } else {
                    BarAction("Delete") { sheets.show(StoredOver.Delete(chosen)) }
                }
            }
        }
    }
    StoredSheets(listing, got, sheets, show, visit, done)
}

private const val TYPING_MS = 250L

private fun Actions.bringBack(some: List<StoredFile>, onDone: (List<StoredFile>) -> Unit) =
    send(Call.TrashDocuments(some.things, false), "Restored ${count(some.size, "file")}") { onDone(some) }

/** Opens what the file belongs to: its task, the documents of its project, or the message it was sent on. */
private suspend fun Go.toPlace(one: StoredFile, actions: Actions) {
    val (task, project, channel) = Triple(one.task, one.project, one.channel)
    when {
        task != null -> task(task)
        project != null -> documents(project)
        channel != null -> {
            val reply = one.message?.let { actions.loomis.call(Call.FindMessage(it)) }
            val place = reply?.read(Place.serializer())
            chat(channel, place?.thread, one.message.takeIf { place != null })
        }
    }
}

/** What the button to that place says. */
private val StoredFile.goes: String get() = if (task != null) "Go to the task" else if (project != null) "Go to the documents" else "Go to the chat"

@Composable
private fun Filters(listing: Listing, got: StoredFiles?, sheets: Sheets<StoredOver>) =
    LazyRow(Modifier.fillMaxWidth(), contentPadding = PaddingValues(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        item { ChipButton(listing.list.title, true, { sheets.show(StoredOver.Which) }, strong = true) }
        item { ChipButton(listing.kind?.many ?: "Every kind", listing.kind != null, { sheets.show(StoredOver.Kind) }) }
        item { ChipButton(got?.everywhere?.find { it.id == listing.project }?.name ?: if (listing.project == null) "Every project" else "One project", listing.project != null, { sheets.show(StoredOver.Project) }) }
        item { ChipButton(got?.everyone?.find { it.id == listing.person }?.name ?: if (listing.person == null) "Everyone" else "One person", listing.person != null, { sheets.show(StoredOver.Person) }) }
        item { ChipButton(DAYS.find { it.first == listing.days }?.second ?: "Any time", listing.days != null, { sheets.show(StoredOver.Days) }) }
    }

@Composable
private fun StoredRow(one: StoredFile, chosen: Boolean?, modifier: Modifier, onOpen: () -> Unit, onPick: (() -> Unit)?, onMore: () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        modifier.fillMaxWidth().background(if (chosen == true) colors.soft else colors.ground).tap(onOpen, holdLabel = "Choose several", onHold = onPick)
            .semantics { if (chosen != null) selected = chosen }.heightIn(min = 72.dp).padding(horizontal = 20.dp, vertical = 9.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterVertically,
    ) {
        FileMark(one.file, 40.dp)
        Column(Modifier.weight(1f)) {
            Text(one.file.name, style = type(15.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(one.place, color = colors.text2, style = type(13f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(one.about(), color = colors.quiet, style = type(13f, figures = true), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        if (chosen == null) {
            IconAction(Icons.More, "More actions for ${one.file.name}", onMore, Modifier.offset(x = 14.dp), size = 20.dp, tint = colors.quiet)
        } else if (one.alone) {
            Tick(chosen)
        }
    }
}

@Composable
private fun StoredFile.about(): String {
    val here = LocalHere.current
    val deleted = archivedMs?.let { "deleted ${moment(it, here).inside}" }
    return listOfNotNull(fileSize(file.size), file.by?.first, deleted ?: file.createdMs?.let { moment(it, here).inside }).joinToString(", ")
}

@Composable
private fun NoFiles(listing: Listing) {
    val (title, text) = when {
        listing.narrowed -> "Nothing found" to "Try another word or fewer filters."
        listing.list == StoredList.Trash -> "The trash is empty" to "Deleted files wait here until they are erased."
        listing.list == StoredList.Unsent -> "Nothing is waiting" to "Files put into a chat and not sent yet are listed here."
        listing.list == StoredList.Failed -> "Every file has its preview" to "Files no preview could be made of are listed here."
        else -> "No files yet" to "Files added to tasks, documents and chats are listed here."
    }
    Message(Icons.Folder, title, text)
}

@Composable
private fun StoredSheets(listing: Listing, got: StoredFiles?, sheets: Sheets<StoredOver>, onShow: (Listing) -> Unit, onVisit: (StoredFile) -> Unit, onDone: (List<StoredFile>) -> Unit) {
    val actions = LocalActions.current
    when (val sheet = sheets.open) {
        null -> {}
        StoredOver.Which -> Picker("Which files?", StoredList.entries.map { Option(it, it.title) {} }, setOf(listing.list), { onShow(listing.copy(list = it)) }, sheets::closed)
        StoredOver.Kind -> Picker(
            "Which kind?",
            listOf(Option<FileKind?>(null, "Every kind") {}) + FileKind.entries.map { Option(it, it.many) {} },
            setOf(listing.kind),
            { onShow(listing.copy(kind = it)) },
            sheets::closed,
        )
        StoredOver.Project -> Picker(
            "Which project?",
            listOf(Option<String?>(null, "Every project") {}) + got?.everywhere.orEmpty().map { Option(it.id, it.name) { ProjectMark(it) } },
            setOf(listing.project),
            { onShow(listing.copy(project = it)) },
            sheets::closed,
        )
        StoredOver.Person -> Picker(
            "Added by",
            listOf(Option<String?>(null, "Everyone") { Avatar(null, size = 36.dp) }) + got?.everyone.orEmpty().map { Option(it.id, it.name) { Avatar(it, size = 36.dp) } },
            setOf(listing.person),
            { onShow(listing.copy(person = it)) },
            sheets::closed,
        )
        StoredOver.Days -> Picker("Added", DAYS.map { (days, name) -> Option(days, name) {} }, setOf(listing.days), { onShow(listing.copy(days = it)) }, sheets::closed)
        is StoredOver.About -> AboutStored(sheet.one, sheets, onVisit, onDone)
        is StoredOver.Delete -> Confirm(
            "Delete ${count(sheet.some.size, "file")}?",
            if (sheet.some.size == 1) "It moves to the trash of its task or project, where it can be restored." else "They move to the trash of their task or project, where they can be restored.",
            "Delete",
            { actions.send(Call.TrashDocuments(sheet.some.things, true), "Moved ${count(sheet.some.size, "file")} to the trash") { onDone(sheet.some) } },
            sheets::closed,
        )
        is StoredOver.Erase -> Confirm(
            "Erase ${count(sheet.some.size, "file")} for good?",
            "${sheet.some.room} leave the server at once and nobody can bring them back.",
            "Erase",
            { actions.send(Call.EraseDocuments(sheet.some.things), "Erased ${count(sheet.some.size, "file")}") { onDone(sheet.some) } },
            sheets::closed,
        )
    }
}

/** What can be done to one file. One of a chat goes with its message. */
@Composable
private fun AboutStored(one: StoredFile, sheets: Sheets<StoredOver>, onVisit: (StoredFile) -> Unit, onDone: (List<StoredFile>) -> Unit) {
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val go = LocalGo.current
    val bad = LoomisTheme.colors.bad.text
    Sheet(one.file.name, sheets::closed) { close ->
        Quiet("${one.place}\n${one.about()}", Modifier.padding(start = 22.dp, end = 22.dp, bottom = 8.dp))
        SheetRows {
            if (one.archivedMs != null) {
                if (!one.alone) return@SheetRows
                SheetRow("Restore") { actions.bringBack(listOf(one), onDone); close() }
                SheetRow("Erase for good", color = bad) { sheets.show(StoredOver.Erase(listOf(one))); close() }
                return@SheetRows
            }
            SheetRow("Open") { close(); go.files(listOf(one.file), one.file.id) }
            SheetRow(one.goes) { close(); onVisit(one) }
            SheetRow("Download") { close(); actions.download(one.file, phone) }
            if (one.alone) SheetRow("Delete", color = bad) { sheets.show(StoredOver.Delete(listOf(one))); close() }
        }
    }
}
