package com.loomis.mobile.ui.screens

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Document
import com.loomis.mobile.ui.model.DocumentsBy
import com.loomis.mobile.ui.model.DocumentsData
import com.loomis.mobile.ui.model.FileKind
import com.loomis.mobile.ui.model.FoundFile
import com.loomis.mobile.ui.model.FoundFiles
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.Looking
import com.loomis.mobile.ui.model.Same
import com.loomis.mobile.ui.model.Taken
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Entering
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalBottomSpace
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPrefs
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Picked
import com.loomis.mobile.ui.parts.Prefs
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tick
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.fileSize
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.floats
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.parted
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlin.random.Random
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first

/** The core forgets how a page was sorted when Android ends the app, while the page itself remembers more: this tells one run from the next. */
private val RUN = Random.nextLong()

/** The files of a project in their folders. */
@Composable
internal fun DocumentsPage(project: String) {
    Watch(Screen.Documents(project))
    val loomis = LocalActions.current.loomis
    val prefs = LocalPrefs.current
    val open by loomis.openDocuments.collectAsStateWithLifecycle()
    // It opens at the top, sorted as last time. Back from a file it is as it was left.
    var readyIn by rememberSaveable { mutableStateOf(0L) }
    val ready = readyIn == RUN
    LaunchedEffect(project) {
        if (ready) return@LaunchedEffect
        val look = prefs.documents(project)
        loomis.call(Call.ShowDocuments(project, look))
        loomis.openDocuments.first { it[project]?.looking == look }
        readyIn = RUN
    }
    val data = open[project]?.takeIf { ready }
    Box(Modifier.fillMaxSize().background(LoomisTheme.colors.ground).imePadding()) {
        if (data != null) return@Box Documents(data)
        Column {
            ProjectHead(project, ProjectPage.Documents)
            Skeleton()
        }
    }
}

/** What the page of a project's documents asks the core for. */
@Stable
internal class Desk(data: DocumentsData, private val actions: Actions, private val prefs: Prefs) {
    val project = data.project.id

    /** As it was asked for last: a quick second choice builds on the first. */
    var looking by mutableStateOf(data.looking)

    /** The files whose name is taken, which wait for a word on what to do. */
    val taken = mutableStateListOf<Clash>()

    /** Nobody sees the page any more, and so no question on it. */
    var left = false

    fun show(next: Looking) {
        if (next.at(null) != looking.at(null)) prefs.keepDocuments(project, next)
        looking = next
        actions.send(Call.ShowDocuments(project, next))
    }

    fun add(file: Picked, folder: String? = looking.folder, same: Same? = null) =
        actions.send(Call.AddDocument(project, folder, file.name, file.path, same)) { reply ->
            val clash = reply.read(Taken.serializer()) ?: return@send
            if (left) actions.refuse("${file.name} was not added: its name is taken there") else taken += Clash(file, folder, clash)
        }
}

/** A file that was chosen for a [folder] where its name is taken. */
internal class Clash(val file: Picked, val folder: String?, val taken: Taken)

@Composable
private fun Documents(data: DocumentsData) {
    val actions = LocalActions.current
    val prefs = LocalPrefs.current
    val go = LocalGo.current
    val haptics = LocalHaptics.current
    val desk = remember(data.project.id) { Desk(data, actions, prefs) }
    DisposableEffect(desk) {
        desk.left = false
        onDispose { desk.left = true }
    }
    val sheets = remember { Sheets<DocumentsOver>() }
    val words = rememberTextFieldState()
    LaunchedEffect(data.looking) { desk.looking = data.looking }
    val typed = words.text.toString()
    LaunchedEffect(typed) { if (typed != desk.looking.query) desk.show(desk.looking.copy(query = typed)) }
    var picked by rememberSaveable(data.looking.folder, data.looking.trash) { mutableStateOf(emptyList<String>()) }
    // What went elsewhere meanwhile, or is filtered away, is not changed unseen.
    val chosen = data.items.filter { it.id in picked }
    val choosing = chosen.isNotEmpty()
    val pick = { one: Document ->
        haptics.tick()
        picked = chosen.map { it.id }.let { if (one.id in it) it - one.id else it + one.id }
    }
    val place = { next: Looking ->
        words.clearText()
        desk.show(next)
    }
    val above = data.looking.back(data.path)
    val back = {
        when {
            choosing -> picked = emptyList()
            above != null -> place(above)
            else -> go.back()
        }
    }
    NavigationBackHandler(rememberNavigationEventState(NavigationEventInfo.None), isBackEnabled = choosing || above != null, onBackCompleted = back)
    val found = rememberFound(data.looking.query, data.project.id, data.looking.kind, data.looking.person, asks = !data.looking.trash)
    val add = New("Add files or a folder") { sheets.show(DocumentsOver.Add) }
    val bar: @Composable () -> Unit = { ChosenThings(chosen, data, sheets, Modifier.widthIn(max = 560.dp).padding(start = 12.dp, end = 12.dp, bottom = 10.dp)) { picked = emptyList() } }

    Floating(bar.takeIf { choosing }, add.takeIf { data.canEdit && !data.looking.trash }) {
        BoxWithConstraints(Modifier.fillMaxSize(), Alignment.TopCenter) {
            val across = if (data.looking.grid) (maxWidth / CARD).toInt().coerceAtLeast(2) else 1
            Column(Modifier.fillMaxSize(), horizontalAlignment = Alignment.CenterHorizontally) {
                ProjectHead(data.project.id, ProjectPage.Documents, back) { if (!data.bare) LookAction(data.looking.grid) { desk.show(desk.looking.copy(grid = !desk.looking.grid)) } }
                Entering {
                    LazyColumn(
                        Modifier.fillMaxHeight().widthIn(max = if (across == 1) READS else Dp.Unspecified).fillMaxWidth(),
                        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = LocalBottomSpace.current),
                    ) {
                        if (data.looking.trash || data.path.isNotEmpty()) item("head") { Place(data, place) }
                        if (!data.bare) item("tools") { Tools(data, words, desk, sheets, place) }
                        itemsIndexed(data.going, key = { _, one -> "going ${one.id}" }) { at, file ->
                            PanelRow(at, data.going.size, moves()) { GoingRow(file, Modifier.parted().padding(start = 14.dp, end = 6.dp), { actions.send(Call.RetryFile(file.id)) }) { sheets.show(DocumentsOver.Drop(file)) } }
                        }
                        if (data.going.isNotEmpty()) item("going end") { Spacer(Modifier.height(14.dp)) }
                        if (data.looking.searches && data.items.isNotEmpty()) {
                            item("found") { Quiet("${data.items.size} found", Modifier.padding(start = 4.dp, bottom = 8.dp).semantics { liveRegion = LiveRegionMode.Polite }) }
                        }
                        documents(data, across, chosen, {
                            when {
                                choosing -> pick(it)
                                data.looking.trash -> if (data.canEdit || data.canErase) sheets.show(DocumentsOver.About(it))
                                it is Document.Folder -> place(desk.looking.at(it.id))
                                else -> go.files(data.items.filterIsInstance<Document.Paper>().map { one -> one.file }, it.id, project = data.project.id)
                            }
                        }, pick.takeIf { data.canEdit }) { sheets.show(DocumentsOver.About(it)) }
                        if (data.items.isEmpty() && found.files.hits.isEmpty()) item("nothing") { Nothing(data, found.busy) { sheets.show(DocumentsOver.Add) } }
                        insideFiles(found.files) { hit -> go.files(found.files.hits.map { it.file }.distinctBy { it.id }, hit.file.id, project = data.project.id, page = hit.page) }
                    }
                }
            }
        }
    }
    DocumentsSheets(data, desk, sheets, place) { picked = emptyList() }
}

/** The bar with what can be done to the chosen things, and the space it needs. */
internal val CHOSEN_BAR = 84.dp

/** How wide a card is at least. */
private val CARD = 168.dp

/** Rows or cards. */
@Composable
private fun LookAction(grid: Boolean, onLook: () -> Unit) = HeadAction(if (grid) Icons.Rows else Icons.Everything, if (grid) "Show as a list" else "Show as cards", onLook)

/** Which folder is open, and the way to it, each step of which can be tapped. */
@Composable
private fun Place(data: DocumentsData, onPlace: (Looking) -> Unit) = Column(Modifier.padding(bottom = 12.dp)) {
    val looking = data.looking
    val name = if (looking.trash) "Trash" else data.path.lastOrNull()?.name.orEmpty()
    Row(
        Modifier.layoutOut(8.dp).fillMaxWidth().semantics { contentDescription = "Where you are" }.horizontalScroll(rememberScrollState()),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val steps = listOf<Pair<String?, String>>(null to "All documents") + data.path.dropLast(1).map { it.id to it.name }
        steps.forEach { (folder, step) ->
            TextAction(step, { onPlace(looking.at(folder)) })
            Icon(Icons.Next, null, Modifier.size(14.dp), tint = LoomisTheme.colors.quiet)
        }
    }
    Text(name, Modifier.padding(horizontal = 4.dp).semantics { heading() }, style = type(22f, Strong, -0.025f, 1.2f), maxLines = 2, overflow = TextOverflow.Ellipsis)
    if (looking.trash) Quiet("They are erased for good once this workspace’s time for the trash is over.", Modifier.padding(horizontal = 4.dp, vertical = 4.dp), 13.5f)
}

@Composable
private fun Tools(data: DocumentsData, words: TextFieldState, desk: Desk, sheets: Sheets<DocumentsOver>, onPlace: (Looking) -> Unit) = Column(Modifier.padding(bottom = 16.dp), Arrangement.spacedBy(10.dp)) {
    val looking = data.looking
    if (!looking.trash) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            SoftField(words, "Search names and inside files", Modifier.weight(1f), one = true, keyboard = KeyboardOptions(imeAction = ImeAction.Search))
            if (words.text.isNotEmpty()) IconAction(Icons.Close, "Clear the search", { words.clearText() }, Modifier.offset(x = 8.dp), size = 20.dp)
        }
    }
    LazyRow(Modifier.layoutOut(16.dp).fillMaxWidth(), contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        if (!looking.trash) {
            item { ChipButton(looking.kind?.many ?: "Any type", looking.kind != null, { sheets.show(DocumentsOver.Kind) }, icon = Icons.Filter) }
            item { ChipButton(data.people.find { it.id == looking.person }?.name ?: "Anyone", looking.person != null, { sheets.show(DocumentsOver.Person) }, icon = Icons.Person) }
        }
        item { ChipButton(looking.sorting, false, { sheets.show(DocumentsOver.Sort) }, icon = Icons.Order) }
        item { ChipButton("Trash", looking.trash, { onPlace(desk.looking.at(null, trash = !looking.trash)) }, icon = Icons.Bin) }
    }
}

/** What files of a kind are called in a filter. */
internal val FileKind.many: String
    get() = when (this) {
        FileKind.Picture -> "Pictures"
        FileKind.Pdf -> "PDFs"
        FileKind.Text -> "Text and code"
        FileKind.Word -> "Word"
        FileKind.Excel -> "Excel"
        FileKind.PowerPoint -> "PowerPoint"
        FileKind.Video -> "Videos"
        FileKind.Sound -> "Sounds"
        FileKind.Other -> "Other"
    }

internal val DocumentsBy.title: String
    get() = when (this) {
        DocumentsBy.Name -> "Name"
        DocumentsBy.Kind -> "Type"
        DocumentsBy.Owner -> "Added by"
        DocumentsBy.Size -> "Size"
        DocumentsBy.Added -> "Date added"
    }

/** The order in words: "Newest first". */
internal val Looking.sorting: String
    get() = when (by) {
        DocumentsBy.Added -> if (down) "Newest first" else "Oldest first"
        DocumentsBy.Size -> if (down) "Largest first" else "Smallest first"
        else -> "${by.title}, ${if (down) "Z to A" else "A to Z"}"
    }

/** The folders and files in rows, or in cards with [across] beside each other. */
private fun LazyListScope.documents(data: DocumentsData, across: Int, chosen: List<Document>, onOpen: (Document) -> Unit, onPick: ((Document) -> Unit)?, onMore: (Document) -> Unit) {
    val choosing = chosen.isNotEmpty()
    if (across == 1) {
        itemsIndexed(data.items, key = { _, one -> one.id }) { at, one ->
            val on = one in chosen
            PanelRow(at, data.items.size, moves()) {
                LinkRow(
                    one.name,
                    one.about(),
                    { onOpen(one) },
                    Modifier.background(if (on) LoomisTheme.colors.info.fill else Color.Transparent).semantics { if (choosing) selected = on },
                    holdLabel = "Choose several",
                    onHold = onPick?.let { { it(one) } },
                    end = {
                        if (choosing) Tick(on) else if (data.hasMore(one)) IconAction(Icons.More, "More actions for ${one.name}", { onMore(one) }, Modifier.offset(x = 10.dp), size = 20.dp, tint = LoomisTheme.colors.quiet)
                    },
                ) { DocumentMark(one, 36.dp) }
            }
        }
        return
    }
    items(data.items.chunked(across), key = { it.first().id }) { row ->
        Row(moves().padding(bottom = 12.dp), Arrangement.spacedBy(12.dp)) {
            row.forEach { one ->
                DocumentCard(one, if (choosing) one in chosen else null, Modifier.weight(1f), { onOpen(one) }, onPick?.let { { it(one) } }, { onMore(one) }.takeIf { data.hasMore(one) })
            }
            repeat(across - row.size) { Spacer(Modifier.weight(1f)) }
        }
    }
}

/** Whoever only looks can do nothing with a folder but open it. */
private fun DocumentsData.hasMore(one: Document) = canEdit || one is Document.Paper

@Composable
private fun Document.about(): String {
    val here = LocalHere.current
    val facts = when (this) {
        is Document.Folder -> listOf(if (items == 0) "Empty" else count(items, "item"))
        is Document.Paper -> listOfNotNull(fileSize(file.size), file.by?.first, file.createdMs?.let { moment(it, here).inside })
    }
    return (facts + listOfNotNull(within?.takeIf { it.isNotEmpty() }?.let { "in $it" })).joinToString(", ")
}

@Composable
private fun DocumentMark(one: Document, size: Dp) = when (one) {
    is Document.Folder -> Box(Modifier.size(size), Alignment.Center) { FolderSign(size * 0.78f) }
    is Document.Paper -> FileMark(one.file, size)
}

/** A folder, filled and in the colour folders have everywhere. */
@Composable
private fun FolderSign(size: Dp) = Icon(Icons.Folded, null, Modifier.size(size), tint = LoomisTheme.colors.chosen("#CA8A04"))

@Composable
private fun DocumentCard(one: Document, chosen: Boolean?, modifier: Modifier, onOpen: () -> Unit, onPick: (() -> Unit)?, onMore: (() -> Unit)?) {
    val colors = LoomisTheme.colors
    Column(
        modifier.press(onOpen, Corners.Card, label = "Open", holdLabel = "Choose several", onHold = onPick).semantics { if (chosen != null) selected = chosen }
            .background(if (chosen == true) colors.soft else colors.card, Corners.Card).border(if (chosen == true) 2.dp else 1.dp, if (chosen == true) colors.accent else colors.line, Corners.Card).padding(8.dp),
    ) {
        Box(Modifier.fillMaxWidth().heightIn(min = 104.dp, max = 104.dp).clip(Corners.Small)) {
            CardPicture(one)
            if (chosen != null) Tick(chosen, Modifier.align(Alignment.TopEnd).padding(6.dp))
        }
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(start = 6.dp, top = 6.dp, bottom = 2.dp)) {
                Text(one.name, style = type(14.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(one.about(), color = colors.quiet, style = type(12.5f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (chosen == null && onMore != null) IconAction(Icons.More, "More actions for ${one.name}", onMore, Modifier.offset(x = 8.dp), size = 20.dp, tint = colors.quiet)
        }
    }
}

@Composable
private fun CardPicture(one: Document) {
    if (one !is Document.Paper) return Box(Modifier.fillMaxSize().background(LoomisTheme.colors.track), Alignment.Center) { FolderSign(48.dp) }
    val picture = if (one.file.pictured) shot(one.file, small = true).picture else null
    if (picture != null) return Image(picture, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
    Box(Modifier.fillMaxSize().background(LoomisTheme.colors.track), Alignment.Center) { FileMark(one.file.copy(pictured = false), 48.dp) }
}

@Composable
private fun Nothing(data: DocumentsData, busy: Boolean, onAdd: () -> Unit) {
    val folder = data.looking.folder != null
    when {
        data.looking.searches && busy -> Message(Icons.Search, "Looking inside files", "One moment.")
        data.looking.searches -> Message(Icons.Search, "No documents found", "Try a shorter search, or take a filter away.")
        data.looking.trash -> Message(Icons.Bin, "The trash is empty", "Files and folders deleted here can be brought back from it.")
        data.going.isNotEmpty() -> {}
        data.canEdit -> Message(
            Icons.Folder,
            if (folder) "This folder is empty" else "No documents yet",
            "Add files and folders that everyone in ${data.project.name} should find.",
            action = "Add files or a folder",
            onAction = onAdd,
        )
        folder -> Message(Icons.Folder, "This folder is empty", "Nothing was put in it yet.")
        else -> Message(Icons.Folder, "No documents yet", "Members who edit this project’s tasks add them.")
    }
}

/** What was found inside files. [busy] until the newest words were looked for. */
internal class Found(val files: FoundFiles, val busy: Boolean)

/** Looks for [query] inside files once the typing rests: in one [project], or in all that this person can see. */
@Composable
internal fun rememberFound(query: String, project: String? = null, kind: FileKind? = null, person: String? = null, asks: Boolean = true): Found {
    val loomis = LocalActions.current.loomis
    val online = LocalSession.current.link == Link.Online
    val words = query.trim()
    val ask = Call.SearchFiles(words, project, kind, person).takeIf { asks && online && words.isNotEmpty() }
    val got by produceState<Pair<Call?, FoundFiles>>(null to FoundFiles(), ask) {
        if (ask != null) delay(TYPING_MS)
        value = ask to (ask?.let { loomis.call(it).read(FoundFiles.serializer()) } ?: FoundFiles())
    }
    return Found(if (ask == null) FoundFiles() else got.second, busy = got.first != ask)
}

private const val TYPING_MS = 220L

/** The files with the searched words in them. */
internal fun LazyListScope.insideFiles(found: FoundFiles, modifier: Modifier = Modifier, onOpen: (FoundFile) -> Unit) {
    if (found.hits.isEmpty()) return
    item("inside files") {
        Column(modifier.padding(start = 4.dp, top = 22.dp, bottom = 8.dp)) {
            Heading("Inside files")
            if (found.more) Quiet("The best matches. Add a word to find fewer.")
        }
    }
    itemsIndexed(found.hits, key = { _, one -> "inside ${one.file.id} ${one.page}" }) { at, hit -> PanelRow(at, found.hits.size, moves().then(modifier)) { FoundRow(hit) { onOpen(hit) } } }
}

/** A file with the line round the words that were looked for. */
@Composable
private fun FoundRow(hit: FoundFile, onOpen: () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        Modifier.fillMaxWidth().tap(onOpen, label = "Open").parted(62.dp).heightIn(min = 62.dp).padding(horizontal = 14.dp, vertical = 10.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        FileMark(hit.file, 36.dp)
        Column(Modifier.weight(1f)) {
            Text(hit.file.name, style = type(15.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                hit.line.marked(),
                color = colors.text2,
                style = type(14f, line = 1.4f),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            Quiet(if (hit.page > 1) "Page ${hit.page} · ${hit.place}" else hit.place, size = 13f)
        }
    }
}

@Composable
private fun ChosenThings(chosen: List<Document>, data: DocumentsData, sheets: Sheets<DocumentsOver>, modifier: Modifier, onDone: () -> Unit) {
    val actions = LocalActions.current
    ChosenActions("${chosen.size} chosen", modifier, onDone) {
        if (data.looking.trash) {
            BarAction("Restore") { actions.restore(chosen, onDone) }
            if (data.canErase) BarAction("Erase") { sheets.show(DocumentsOver.Erase(chosen)) }
        } else {
            BarAction("Move") { sheets.show(DocumentsOver.Move(chosen)) }
            BarAction("Delete") { sheets.show(DocumentsOver.Delete(chosen)) }
        }
    }
}

/** The bar that floats over a list while things in it are chosen: how many, and what can be done to them. */
@Composable
internal fun ChosenActions(text: String, modifier: Modifier, onDone: () -> Unit, acts: @Composable () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        modifier.fillMaxWidth().floats(Corners.Card).background(colors.main, Corners.Card).heightIn(min = 60.dp).padding(horizontal = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconAction(Icons.Close, "Stop choosing", onDone, tint = colors.onMain)
        Text(text, Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite }, colors.onMain, style = type(15f, Strong, figures = true))
        acts()
    }
}

@Composable
internal fun BarAction(text: String, onClick: () -> Unit) = Box(Modifier.press(onClick, Corners.Control).heightIn(min = 48.dp).padding(horizontal = 12.dp), Alignment.Center) {
    Text(text, color = LoomisTheme.colors.onMain, style = type(15f, Strong), maxLines = 1)
}

/** Those that were chosen, in a few words: a name, or how many. */
internal val List<Document>.called: String get() = singleOrNull()?.name ?: count(size, "item")

internal fun Actions.restore(some: List<Document>, onDone: () -> Unit = {}) = send(Call.TrashDocuments(some.map { it.thing }, false), "Restored ${some.called}") { onDone() }
