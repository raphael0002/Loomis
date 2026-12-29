package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Call
import com.loomis.mobile.ui.model.Document
import com.loomis.mobile.ui.model.DocumentsBy
import com.loomis.mobile.ui.model.DocumentsData
import com.loomis.mobile.ui.model.File
import com.loomis.mobile.ui.model.FileKind
import com.loomis.mobile.ui.model.FolderPlace
import com.loomis.mobile.ui.model.Going
import com.loomis.mobile.ui.model.Looking
import com.loomis.mobile.ui.model.Same
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Loading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.SheetRows
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
import kotlinx.serialization.builtins.ListSerializer

/** What is open over the documents of a project. */
internal sealed interface DocumentsOver {
    data object Add : DocumentsOver
    data object NewFolder : DocumentsOver
    data object Kind : DocumentsOver
    data object Person : DocumentsOver
    data object Sort : DocumentsOver
    data class About(val one: Document) : DocumentsOver
    data class RenameFolder(val folder: Document.Folder) : DocumentsOver
    data class RenameFile(val file: File) : DocumentsOver
    data class Drop(val file: Going) : DocumentsOver
    data class Move(val some: List<Document>) : DocumentsOver
    data class Delete(val some: List<Document>) : DocumentsOver
    data class Erase(val some: List<Document>) : DocumentsOver
}

/** The sheets of the page. [onDone] ends the choosing once something was done to the chosen. */
@Composable
internal fun DocumentsSheets(data: DocumentsData, desk: Desk, sheets: Sheets<DocumentsOver>, onPlace: (Looking) -> Unit, onDone: () -> Unit) {
    val actions = LocalActions.current
    when (val sheet = sheets.open) {
        null -> desk.taken.firstOrNull()?.let { clash -> key(clash) { TakenSheet(clash, desk) } }
        DocumentsOver.Add -> AddSheet(data, desk, sheets)
        DocumentsOver.NewFolder -> NameSheet("New folder", "", "Make folder", { Call.MakeFolder(data.project.id, data.looking.folder, it) }, "Folder made", sheets::closed)
        is DocumentsOver.RenameFolder -> NameSheet("Rename folder", sheet.folder.name, "Rename", { Call.RenameFolder(sheet.folder.id, it) }, null, sheets::closed)
        is DocumentsOver.RenameFile -> RenameSheet(sheet.file, sheets::closed)
        is DocumentsOver.About -> AboutDocument(sheet.one, data, sheets, onPlace)
        is DocumentsOver.Move -> MoveSheet(sheet.some, sheets::closed, onDone)
        is DocumentsOver.Drop -> Confirm(
            "Do not send this file?",
            "“${sheet.file.name}” is not among the documents yet. To send it later, choose it again.",
            "Do not send",
            { actions.send(Call.CancelFile(sheet.file.id)) },
            sheets::closed,
        )
        is DocumentsOver.Delete -> Confirm(
            if (sheet.some.size > 1) "Delete ${sheet.some.called}?" else if (sheet.some.first() is Document.Folder) "Delete the folder “${sheet.some.called}”?" else "Delete the file “${sheet.some.called}”?",
            if (sheet.some.any { it is Document.Folder }) "Everything in it goes to the trash too, for everyone. You can restore it from there." else "It goes to the trash for everyone. You can restore it from there.",
            "Delete",
            { actions.send(Call.TrashDocuments(sheet.some.map { it.thing }, true), "Moved ${sheet.some.called} to the trash") { onDone() } },
            sheets::closed,
        )
        is DocumentsOver.Erase -> Confirm(
            if (sheet.some.size > 1) "Erase ${sheet.some.called} for good?" else "Erase “${sheet.some.called}” for good?",
            "It leaves the server at once, with everything in it, and nobody can bring it back.",
            "Erase",
            { actions.send(Call.EraseDocuments(sheet.some.map { it.thing }), "Erased ${sheet.some.called}") { onDone() } },
            sheets::closed,
        )
        DocumentsOver.Kind -> Picker(
            "Which type?",
            listOf(Option<FileKind?>(null, "Any type") {}) + FileKind.entries.filter { it != FileKind.Other }.map { Option(it, it.many) {} },
            setOf(data.looking.kind),
            { desk.show(desk.looking.copy(kind = it)) },
            sheets::closed,
        )
        DocumentsOver.Person -> Picker(
            "Added by",
            listOf(Option<String?>(null, "Anyone") { Avatar(null, size = 36.dp) }) + data.people.map { Option(it.id, it.name) { Avatar(it, size = 36.dp) } },
            setOf(data.looking.person),
            { desk.show(desk.looking.copy(person = it)) },
            sheets::closed,
        )
        DocumentsOver.Sort -> SortSheet(desk, sheets::closed)
    }
}

/** Chosen again, the same order turns. */
@Composable
private fun SortSheet(desk: Desk, onClosed: () -> Unit) {
    val haptics = LocalHaptics.current
    Sheet("Sort", onClosed) {
        SheetRows {
            DocumentsBy.entries.forEach { by ->
                val on = desk.looking.by == by
                SheetRow(by.title, if (on) "${desk.looking.sorting}. Tap to turn it round" else null, chosen = on) {
                    haptics.tick()
                    desk.show(desk.looking.sorted(by))
                }
            }
        }
    }
}

@Composable
private fun AddSheet(data: DocumentsData, desk: Desk, sheets: Sheets<DocumentsOver>) {
    val phone = LocalPhone.current
    // Files that arrive once another folder is open still go where they were meant to.
    val folder = data.looking.folder
    Sheet("Add to ${data.path.lastOrNull()?.name ?: "documents"}", sheets::closed) { close ->
        val after = { act: () -> Unit -> { close(); act() } }
        SheetRows {
            SheetRow("Choose files", onClick = after { phone.files { desk.add(it, folder) } })
            SheetRow("Choose photos", onClick = after { phone.media { desk.add(it, folder) } })
            SheetRow("Take a photo", onClick = after { phone.photo { desk.add(it, folder) } })
            SheetRow("New folder") { sheets.show(DocumentsOver.NewFolder); close() }
        }
    }
}

@Composable
private fun NameSheet(title: String, start: String, button: String, call: (String) -> Call, done: String?, onClosed: () -> Unit) {
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    var name by rememberSaveable { mutableStateOf(start) }
    Sheet(title, onClosed) { close ->
        fun save() {
            if (name.isBlank()) return
            sending.send(call(name.trim()), done) {
                haptics.confirm()
                close()
            }
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
        Form({ MainButton(button, ::save, enabled = !sending.busy && name.isNotBlank()) }) {
            Plain(name, { name = it }, "Name", type(20f, Medium, -0.02f), Modifier.fillMaxWidth().padding(vertical = 4.dp).focusRequester(focus), onDone = ::save)
        }
    }
}

/** What can be done to one folder or file. */
@Composable
private fun AboutDocument(one: Document, data: DocumentsData, sheets: Sheets<DocumentsOver>, onPlace: (Looking) -> Unit) {
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val go = LocalGo.current
    val bad = LoomisTheme.colors.bad.text
    Sheet(one.name, sheets::closed) { close ->
        val then = { next: DocumentsOver -> { sheets.show(next); close() } }
        if (one is Document.Paper) Quiet(one.file.about(), Modifier.padding(start = 22.dp, end = 22.dp, bottom = 8.dp))
        SheetRows {
            if (data.looking.trash) {
                if (data.canEdit) SheetRow("Restore") { actions.restore(listOf(one)); close() }
                if (data.canErase) SheetRow("Erase for good", color = bad, onClick = then(DocumentsOver.Erase(listOf(one))))
                return@SheetRows
            }
            when (one) {
                is Document.Folder -> SheetRow("Open") { close(); onPlace(data.looking.at(one.id)) }
                is Document.Paper -> {
                    SheetRow("Open") { close(); go.files(listOf(one.file), one.id, project = data.project.id) }
                    SheetRow("Download") { close(); actions.download(one.file, phone) }
                    if (one.file.opens) SheetRow("Open with another app") { close(); actions.openOutside(one.file, phone) }
                }
            }
            if (!data.canEdit) return@SheetRows
            SheetRow("Rename", onClick = then(if (one is Document.Paper) DocumentsOver.RenameFile(one.file) else DocumentsOver.RenameFolder(one as Document.Folder)))
            SheetRow("Move", onClick = then(DocumentsOver.Move(listOf(one))))
            SheetRow("Delete", color = bad, onClick = then(DocumentsOver.Delete(listOf(one))))
        }
    }
}

/** The tree of folders. Those that these things cannot go to only show where the others lie. */
@Composable
private fun MoveSheet(some: List<Document>, onClosed: () -> Unit, onDone: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val things = some.map { it.thing }
    val places by produceState<List<FolderPlace>?>(null) { value = actions.loomis.call(Call.PlacesFor(things)).read(ListSerializer(FolderPlace.serializer())).orEmpty() }
    Sheet(if (some.size > 1) "Move ${some.called} to" else "Move “${some.called}” to", onClosed) { close ->
        val tree = places ?: return@Sheet Loading()
        if (tree.none { it.can }) return@Sheet Quiet("There is no other folder yet. Make one first.", Modifier.padding(start = 22.dp, end = 22.dp, bottom = 30.dp), 15f)
        LazyColumn(Modifier.fillMaxWidth().weight(1f, fill = false), contentPadding = PaddingValues(start = 10.dp, end = 10.dp, bottom = 22.dp)) {
            items(tree, key = { it.folder ?: "top" }) { place ->
                val color = if (place.can) LoomisTheme.colors.text else LoomisTheme.colors.quiet
                val move = {
                    haptics.confirm()
                    actions.send(Call.MoveDocuments(things, place.folder), "Moved to ${place.name.removeSuffix(" (top)")}") { onDone() }
                    close()
                }
                SheetRow(place.name, color = color, mark = { Icon(Icons.Folder, null, Modifier.padding(start = 18.dp * place.depth.coerceAtMost(DEEP)).size(22.dp), tint = color) }, onClick = move.takeIf { place.can })
            }
        }
    }
}

/** Folders deeper than this are set in no further, so their names stay readable. */
private const val DEEP = 6

/** What to do with a file whose name is taken, and with the others like it. Put away without an answer, the file is left out. */
@Composable
private fun TakenSheet(clash: Clash, desk: Desk) {
    val others = desk.taken.size - 1
    var all by remember { mutableStateOf(true) }
    var same by remember(clash) { mutableStateOf<Same?>(null) }
    val answered = {
        val some = if (all) desk.taken.toList() else listOf(clash)
        desk.taken.removeAll(some)
        same?.let { how -> some.forEach { desk.add(it.file, it.folder, how) } }
    }
    Sheet("This name is taken", { answered() }) { close ->
        val answer = { how: Same? -> { same = how; close() } }
        Quiet("There is already a file called “${clash.taken.name}”${clash.taken.folder?.let { " in $it" }.orEmpty()}.", Modifier.padding(start = 22.dp, end = 22.dp, bottom = 8.dp), 15f)
        SheetRows {
            SheetRow("Keep both", "The new one gets a number", onClick = answer(Same.KeepBoth))
            SheetRow("Replace", "The old one goes to the trash", onClick = answer(Same.Replace))
            SheetRow("Skip", "The new one is not added", onClick = answer(null))
            if (others > 0) SheetRow("Do this for ${count(others, "other")} too", turned = all) { all = !all }
        }
    }
}
