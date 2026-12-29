package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.SignedInOn
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer

private val SignedInOn.name: String get() = device.ifEmpty { "Unnamed device" }

/** Where this person is signed in, and signing out there. */
@Composable
internal fun DevicesPage() {
    val actions = LocalActions.current
    val here = LocalHere.current
    val online = LocalSession.current.link == Link.Online
    var devices by remember { mutableStateOf<List<SignedInOn>?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var tries by remember { mutableIntStateOf(0) }
    val sheets = remember { Sheets<SignedInOn>() }
    LaunchedEffect(tries, online) {
        val reply = actions.loomis.call(Setup.Devices)
        reply.read(ListSerializer(SignedInOn.serializer()))?.let { devices = it }
        problem = reply.error
    }
    SetupPage("Signed-in devices", ready = devices != null, problem = problem, onAgain = {
        problem = null
        tries++
    }) {
        val shown = devices ?: return@SetupPage
        item("about") { Quiet("Sign out where you no longer use Loomis, or on a device you lost.", Modifier.padding(bottom = 8.dp), 14.5f) }
        items(shown.sortedByDescending { it.here }, { it.id }) { one ->
            val used = moment(one.lastUsedMs, here)
            Column(moves().layoutOut(12.dp)) {
                SheetRow(one.name, if (one.here) "This phone" else if (used == "Now") "Active now" else "Last used ${if (used == "Yesterday") "yesterday" else used}", end = if (one.here) null else "Sign out", onClick = if (one.here) null else ({ sheets.show(one) }))
            }
        }
        if (shown.size == 1) item("only") { Quiet("You are signed in nowhere else.", Modifier.padding(top = 8.dp), 15f) }
    }
    val asked = sheets.open ?: return
    Confirm("Sign out of ${asked.name}?", "It has to sign in again. Changes on it that have not reached the server yet are sent after that.", "Sign out there", {
        actions.send(Setup.EndDevice(asked.id), "Signed out of ${asked.name}", failed = { tries++ }) { devices = devices?.filter { it.id != asked.id } }
    }, sheets::closed)
}
