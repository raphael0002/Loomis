package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.ImportSeen
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Loading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.Picked
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Segments
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.type
import kotlinx.serialization.builtins.serializer

/** Whose exports are read, as `domain::ImportFormat` names them. */
private val FORMATS = listOf("jira" to "Jira", "linear" to "Linear", "csv" to "Spreadsheet")

/** Tasks of another tracker for [project]: what a file makes shows before anything is made. */
@Composable
internal fun ImportSheet(project: ProjectRef, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    val sending = rememberOnce()
    var file by remember { mutableStateOf<Picked?>(null) }
    var format by remember { mutableStateOf<String?>(null) }
    var seen by remember { mutableStateOf<ImportSeen?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    val choose = {
        phone.files {
            file = it
            format = null
            seen = null
            problem = null
        }
    }
    LaunchedEffect(file, format) {
        val chosen = file ?: return@LaunchedEffect
        val reply = actions.loomis.call(Setup.ReadImport(project.id, chosen.path, format))
        val read = reply.read(ImportSeen.serializer())
        seen = read
        problem = reply.error ?: read?.problem
    }
    Sheet("Import tasks", onClosed) { close ->
        val chosen = file
        val found = seen
        val ready = found != null && found.tasks > 0 && problem == null
        fun import() {
            if (chosen == null || found == null) return
            sending.send(Setup.Import(project.id, chosen.path, found.format)) {
                haptics.confirm()
                actions.say(it.read(String.serializer()).orEmpty())
                close()
            }
        }
        Form({
            when {
                sending.busy -> MainButton("Importing\u2026", { }, enabled = false)
                ready -> MainButton("Import ${count(found.tasks, "task")}", ::import)
                else -> MainButton(if (chosen == null) "Choose a file" else "Choose another file", choose)
            }
        }) {
            if (chosen == null) {
                Text("Bring tasks from Jira, Linear or a spreadsheet into ${project.name}.", color = colors.text2, style = type(15.5f, line = 1.5f))
                Quiet("Export them there as a CSV file and choose it here. You see what it makes before anything is added, and no task is made twice.", size = 14.5f)
                return@Form
            }
            Panel(null) {
                SheetRow(chosen.name, found?.let { count(it.tasks, "task") }, end = "Change", mark = { Tile(Icons.Rows) }, onClick = if (sending.busy) null else choose)
            }
            if (found != null) Segments(FORMATS, found.format, { if (!sending.busy) format = it })
            problem?.let { Text(it, color = colors.bad.text, style = type(15f, line = 1.45f)) }
            if (found == null && problem == null) Loading()
            if (found == null || !ready) return@Form
            Panel("Where they go") { found.lands.forEach { SheetRow(it.name, end = "${it.tasks}", onClick = null) } }
            Panel("What comes in") {
                found.first.forEach { SheetRow(it, onClick = null) }
                val more = found.tasks - found.first.size
                if (more > 0) Quiet("and $more more", Modifier.padding(start = 12.dp, top = 4.dp, bottom = 8.dp))
            }
            found.leftOut?.let { Text(it, color = colors.warn.text, style = type(14.5f, line = 1.45f)) }
        }
    }
}
