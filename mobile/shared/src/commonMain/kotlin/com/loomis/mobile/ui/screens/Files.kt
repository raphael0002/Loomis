package com.loomis.mobile.ui.screens

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.VerticalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Reply
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Document
import com.loomis.mobile.ui.model.File
import com.loomis.mobile.ui.model.FileFacts
import com.loomis.mobile.ui.model.FileKind
import com.loomis.mobile.ui.model.FileWords
import com.loomis.mobile.ui.model.Going
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.TaskData
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LinkRow
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Named
import com.loomis.mobile.ui.parts.Phone
import com.loomis.mobile.ui.parts.Picked
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.fileSize
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.parts.tap
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.type
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer

internal val FileList = ListSerializer(File.serializer())

/** A picture of a file, or why there is none. */
internal class Shot(val picture: ImageBitmap? = null, val error: String? = null)

/** The picture of [file], or of one [page] of it. Asked for again with every new try, and once there is a connection. */
@Composable
internal fun shot(file: File, small: Boolean, page: Int? = null, tries: Int = 0): Shot {
    val loomis = LocalActions.current.loomis
    val phone = LocalPhone.current
    val online = LocalSession.current.link == Link.Online
    return produceState(Shot(), file.id, page, tries, online) {
        if (value.picture != null) return@produceState
        value = Shot()
        val reply = loomis.call(Call.ShowFile(file.id, page, small, file.kind == FileKind.Picture && file.size <= if (small) SMALL_BYTES else LARGE_BYTES))
        val picture = reply.read(String.serializer())?.let { phone.read(it, if (small) SMALL else LARGE) }
        value = Shot(picture, if (picture == null) reply.error ?: "The file did not open" else null)
    }.value
}

private const val SMALL = 320
private const val LARGE = 1280

/** What is loaded at most for a picture the server has no smaller one of. */
private const val SMALL_BYTES = 4L * 1024 * 1024
private const val LARGE_BYTES = 40L * 1024 * 1024

/** A picture in small, or the sign of what kind of file it is. */
@Composable
internal fun FileMark(file: File, size: Dp) {
    val colors = LoomisTheme.colors
    val picture = if (file.pictured) shot(file, small = true).picture else null
    if (picture != null) {
        Image(picture, null, Modifier.size(size).clip(Corners.Small).border(1.dp, colors.line, Corners.Small), contentScale = ContentScale.Crop)
        return
    }
    val (sign, tint) = when (file.kind) {
        FileKind.Picture -> Icons.FilePicture to colors.info.text
        FileKind.Pdf -> Icons.FileText to colors.bad.text
        FileKind.Word -> Icons.FileText to colors.info.text
        FileKind.Text -> Icons.FileText to colors.text2
        FileKind.Excel -> Icons.FileSheet to colors.ok.text
        FileKind.PowerPoint -> Icons.Picture to colors.warn.text
        FileKind.Video -> Icons.Camera to colors.info.text
        FileKind.Sound -> Icons.Headphones to colors.info.text
        FileKind.Other -> (if (file.name.substringAfterLast('.').lowercase() in Packed) Icons.FileZip else Icons.File) to colors.text2
    }
    Box(Modifier.size(size), Alignment.Center) { Icon(sign, null, Modifier.size(size * 0.66f), tint = tint) }
}

/** How files end that hold others. */
private val Packed = setOf("zip", "rar", "7z", "tar", "gz")

internal sealed interface FileOver {
    data object Add : FileOver
    data class About(val file: File) : FileOver
    data class Rename(val file: File) : FileOver
    data class Delete(val file: File) : FileOver
    data class Drop(val file: Going) : FileOver
    data object Trash : FileOver
}

/** The files of a task, those on their way onto it, and the way to its trash. */
internal fun LazyListScope.files(data: TaskData, sheets: Sheets<FileOver>) {
    val canAdd = data.canComment && !data.archived
    if (data.files.isEmpty() && data.going.isEmpty() && data.trashed.isEmpty() && !canAdd) return
    item("files") {
        Row(Modifier.padding(top = 24.dp, bottom = 4.dp).heightIn(min = 32.dp), verticalAlignment = Alignment.CenterVertically) {
            Heading("Files", Modifier.weight(1f))
            if (data.trashed.isNotEmpty()) TextAction("Trash, ${count(data.trashed.size, "file")}", { sheets.show(FileOver.Trash) }, Modifier.offset(x = 12.dp))
        }
    }
    items(data.files, key = { "file ${it.id}" }) { file ->
        val go = LocalGo.current
        LinkRow(file.name, file.about(), { go.files(data.files, file.id, data.task.id) }, moves().layoutOut(20.dp), onHold = { sheets.show(FileOver.About(file)) }) { FileMark(file, 40.dp) }
    }
    items(data.going, key = { "going ${it.id}" }) { file ->
        val actions = LocalActions.current
        GoingRow(file, moves().layoutOut(10.dp).padding(horizontal = 10.dp), { actions.send(Call.RetryFile(file.id)) }) { sheets.show(FileOver.Drop(file)) }
    }
    if (canAdd) {
        item("add file") {
            val colors = LoomisTheme.colors
            Row(Modifier.fillMaxWidth().tap({ sheets.show(FileOver.Add) }).heightIn(min = 50.dp), Arrangement.spacedBy(13.dp), Alignment.CenterVertically) {
                Box(Modifier.size(25.dp).border(2.dp, colors.edge, round(9)), Alignment.Center) { Icon(Icons.Plus, null, Modifier.size(14.dp), tint = colors.quiet) }
                Text("Add a file", color = colors.quiet, style = type(15.5f))
            }
        }
    }
}

@Composable
internal fun File.about(): String =
    listOfNotNull(fileSize(size), by?.first, createdMs?.let { moment(it, LocalHere.current).inside }).joinToString(", ")

/** The sheets about the files of a task. */
@Composable
internal fun FileSheets(sheets: Sheets<FileOver>, data: TaskData) {
    val actions = LocalActions.current
    val phone = LocalPhone.current
    fun add(file: Picked) = actions.send(Call.AddFile(data.task.id, file.name, file.path))
    when (val sheet = sheets.open) {
        null -> {}
        FileOver.Add -> Sheet("Add a file", sheets::closed) { close ->
            val after = { act: () -> Unit -> { close(); act() } }
            SheetRows {
                SheetRow("Take a photo", onClick = after { phone.photo(::add) })
                SheetRow("Choose photos", onClick = after { phone.media(::add) })
                SheetRow("Choose files", onClick = after { phone.files(::add) })
            }
        }
        is FileOver.Drop -> Confirm(
            "Do not send this file?",
            "“${sheet.file.name}” is not on the task yet. To send it later, choose it again.",
            "Do not send",
            { actions.send(Call.CancelFile(sheet.file.id)) },
            sheets::closed,
        )
        FileOver.Trash -> TrashSheet(data.trashed, sheets::closed)
        else -> AboutFile(sheets, sheet)
    }
}

/** What can be done to one file, wherever it is shown. */
@Composable
private fun AboutFile(sheets: Sheets<FileOver>, sheet: FileOver, onRenamed: (File) -> Unit = {}, onDeleted: () -> Unit = {}) {
    val actions = LocalActions.current
    val phone = LocalPhone.current
    when (sheet) {
        is FileOver.About -> Sheet(sheet.file.name, sheets::closed) { close ->
            val file = sheet.file
            Quiet(file.about(), Modifier.padding(start = 22.dp, end = 22.dp, bottom = 8.dp))
            SheetRows {
                SheetRow("Download") { close(); actions.download(file, phone) }
                if (file.opens) SheetRow("Open with another app") { close(); actions.openOutside(file, phone) }
                if (file.canChange) {
                    SheetRow("Rename") { sheets.show(FileOver.Rename(file)); close() }
                    SheetRow("Delete", color = LoomisTheme.colors.bad.text) { sheets.show(FileOver.Delete(file)); close() }
                }
            }
        }
        is FileOver.Rename -> RenameSheet(sheet.file, sheets::closed, onRenamed)
        is FileOver.Delete -> Confirm(
            "Delete this file?",
            "“${sheet.file.name}” goes to the trash for everyone. You can restore it from there.",
            "Delete file",
            { actions.send(Call.TrashFile(sheet.file.id, true), "Moved to the trash") { onDeleted() } },
            sheets::closed,
        )
        else -> {}
    }
}

@Composable
internal fun RenameSheet(file: File, onClosed: () -> Unit, onRenamed: (File) -> Unit = {}) {
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    var name by rememberSaveable { mutableStateOf(file.name) }
    Sheet("Rename file", onClosed) { close ->
        fun save() = sending.send(Call.RenameFile(file.id, name.trim())) {
            haptics.confirm()
            onRenamed(file.copy(name = name.trim()))
            close()
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
        Form({ MainButton("Rename", ::save, enabled = !sending.busy && name.isNotBlank()) }) {
            Named("Name", name, { name = it }, "What is it called?", Modifier.focusRequester(focus), onDone = ::save)
        }
    }
}

@Composable
private fun TrashSheet(files: List<File>, onClosed: () -> Unit) {
    val actions = LocalActions.current
    Sheet("Trash", onClosed) { close ->
        LaunchedEffect(files.isEmpty()) { if (files.isEmpty()) close() }
        Quiet("They are erased for good once this workspace’s time for the trash is over.", Modifier.padding(start = 22.dp, end = 22.dp, bottom = 8.dp), 14.5f)
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), contentPadding = PaddingValues(bottom = 22.dp)) {
            items(files, key = { it.id }) { file ->
                Row(moves().fillMaxWidth().heightIn(min = 62.dp).padding(start = 22.dp, end = 10.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
                    FileMark(file, 40.dp)
                    Column(Modifier.weight(1f)) {
                        Text(file.name, style = type(15.5f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        Quiet(file.about(), size = 13f)
                    }
                    if (file.canChange) TextAction("Restore", { actions.send(Call.TrashFile(file.id, false), "Restored ${file.name}") })
                }
            }
        }
    }
}

internal fun Actions.download(file: File, phone: Phone) {
    say("Downloading ${file.name}")
    save(file, phone, outside = false) { path ->
        phone.keep(path) { kept -> if (kept) say("Downloaded ${file.name}") else refuse("This phone could not keep the file") }
    }
}

internal fun Actions.openOutside(file: File, phone: Phone) =
    save(file, phone, outside = true) { path -> if (!phone.open(path)) refuse("No app on this phone opens that") }

private fun Actions.save(file: File, phone: Phone, outside: Boolean, then: (String) -> Unit) =
    send(Call.SaveFile(file.id, file.name, phone.outbox(file.id), outside)) { reply: Reply -> reply.read(String.serializer())?.let(then) }

/** Files on the whole phone, one beside the other. Those of a [task] are what it has now, [sent] stands in until it is here. The documents of a [project] have the names they have now. The first one shown opens [atPage]. */
@Composable
internal fun FilesPage(sent: List<File>, at: String, task: String?, project: String?, atPage: Int) {
    if (task != null) Watch(Screen.Task(task))
    if (project != null) Watch(Screen.Documents(project))
    val go = LocalGo.current
    val phone = LocalPhone.current
    val loomis = LocalActions.current.loomis
    val open by loomis.openTasks.collectAsStateWithLifecycle()
    val documents by loomis.openDocuments.collectAsStateWithLifecycle()
    // Without a task or a project nothing else tells of a new name.
    val renamed = remember { mutableStateMapOf<String, File>() }
    val named = project?.let(documents::get)?.items.orEmpty().filterIsInstance<Document.Paper>().associate { it.id to it.file }
    val files = task?.let(open::get)?.files ?: sent.map { named[it.id] ?: renamed[it.id] ?: it }
    LaunchedEffect(files.isEmpty()) { if (files.isEmpty()) go.back() }
    DisposableEffect(phone) {
        phone.lightBars(true)
        onDispose { phone.lightBars(false) }
    }
    val pages = rememberPagerState(sent.indexOfFirst { it.id == at }.coerceAtLeast(0)) { files.size }
    val sheets = remember { Sheets<FileOver>() }
    var bar by rememberSaveable { mutableStateOf(true) }
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        HorizontalPager(pages, key = { files.getOrNull(it)?.id ?: it }) { page ->
            files.getOrNull(page)?.let { FilePage(it, if (it.id == at) atPage else 1) { bar = !bar } }
        }
        val file = files.getOrNull(pages.currentPage)
        if (bar && file != null) {
            Row(
                Modifier.fillMaxWidth().background(OnFilm).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)).padding(horizontal = 8.dp).heightIn(min = BAR),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconAction(Icons.Back, "Back", go::back, tint = Color.White)
                Column(Modifier.weight(1f).padding(horizontal = 4.dp).semantics(mergeDescendants = true) { heading() }) {
                    Text(file.name, color = Color.White, style = type(16f, Strong), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (files.size > 1) Text("${pages.currentPage + 1} of ${files.size}", color = Color.White.copy(alpha = 0.75f), style = type(13f))
                }
                IconAction(Icons.More, "More actions", { sheets.show(FileOver.About(file)) }, tint = Color.White)
            }
        }
    }
    sheets.open?.let { AboutFile(sheets, it, { file -> renamed[file.id] = file }) { if (task == null) go.back() } }
}

private val BAR = 56.dp

@Composable
private fun FilePage(file: File, page: Int, onTap: () -> Unit) = when {
    file.kind == FileKind.Pdf -> Pages(file, page, onTap)
    file.pictured -> Picture(file, null, onTap)
    file.kind == FileKind.Text -> Words(file)
    else -> NoPicture(file)
}

@Composable
private fun Pages(file: File, start: Int, onTap: () -> Unit) {
    val loomis = LocalActions.current.loomis
    // Until the server has counted them there are those up to the one it opens at.
    var count by rememberSaveable { mutableIntStateOf(start) }
    LaunchedEffect(file.id) { loomis.call(Call.AboutFile(file.id)).read(FileFacts.serializer())?.pages?.let { count = it } }
    val pages = rememberPagerState(start - 1) { count }
    Box(Modifier.fillMaxSize()) {
        VerticalPager(pages) { Picture(file, it + 1, onTap) }
        if (count > 1) FilmName("Page ${pages.currentPage + 1} of $count", Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 16.dp))
    }
}

@Composable
private fun Picture(file: File, page: Int?, onTap: () -> Unit) {
    var tries by rememberSaveable { mutableIntStateOf(0) }
    val shot = shot(file, small = false, page, tries)
    if (shot.error != null) return Sorry(shot.error) { TextAction("Try again", { tries++ }, color = Color.White) }
    Zoomed(onTap, if (page == null) file.name else "${file.name}, page $page") { modifier ->
        if (shot.picture == null) OnItsWay() else Image(shot.picture, null, modifier, contentScale = ContentScale.Fit)
    }
}

@Composable
private fun Words(file: File) {
    val loomis = LocalActions.current.loomis
    var tries by rememberSaveable { mutableIntStateOf(0) }
    val reply by produceState<Reply?>(null, file.id, tries) {
        value = null
        value = loomis.call(Call.ReadFile(file.id))
    }
    reply?.error?.let { return Sorry(it) { TextAction("Try again", { tries++ }, color = Color.White) } }
    val words = remember(reply) { reply?.read(FileWords.serializer()) } ?: return Box(Modifier.fillMaxSize()) { OnItsWay() }
    // One long text would be laid out as a whole.
    val lines = remember(words) { words.text.lines() }
    val edges = WindowInsets.safeDrawing.asPaddingValues()
    SelectionContainer {
        LazyColumn(
            Modifier.fillMaxSize(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = edges.calculateTopPadding() + BAR + 16.dp, bottom = edges.calculateBottomPadding() + 24.dp),
        ) {
            items(lines) { Text(it, color = Color.White, fontFamily = mono, style = type(14f, line = 1.5f)) }
            if (words.cut) item { Text("There is more. Download the file to read all of it.", Modifier.padding(top = 16.dp), Color.White.copy(alpha = 0.75f), style = type(14.5f)) }
        }
    }
}

/** A file this app cannot show. */
@Composable
private fun NoPicture(file: File) {
    val actions = LocalActions.current
    val phone = LocalPhone.current
    Sorry("Loomis cannot show this kind of file.") {
        if (file.opens) TextAction("Open with another app", { actions.openOutside(file, phone) }, color = Color.White)
        TextAction("Download, ${fileSize(file.size)}", { actions.download(file, phone) }, color = Color.White)
    }
}

@Composable
private fun Sorry(why: String, acts: @Composable () -> Unit) = Column(
    Modifier.fillMaxSize().padding(32.dp),
    Arrangement.spacedBy(8.dp, Alignment.CenterVertically),
    Alignment.CenterHorizontally,
) {
    Text(why, color = Color.White, style = type(15.5f, Medium), textAlign = TextAlign.Center)
    acts()
}
