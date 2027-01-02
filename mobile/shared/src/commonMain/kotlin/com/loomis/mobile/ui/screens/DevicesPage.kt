package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.SignedInOn
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Heading
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.PanelRow
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.RedButton
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.Tile
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.parted
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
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
    val again: () -> Unit = {
        problem = null
        tries++
    }
    var everywhere by remember { mutableStateOf(false) }
    val (own, others) = devices.orEmpty().partition { it.here }
    SetupPage("Your devices", ready = devices != null, problem = problem, onAgain = again) {
        item("here") { Panel("This phone") { own.forEach { Device(it, here, null) } } }
        if (others.isNotEmpty()) item("others") { Heading("Others", moves().padding(start = 4.dp, top = 24.dp, bottom = 8.dp)) }
        itemsIndexed(others, { _, one -> one.id }) { at, one -> PanelRow(at, others.size, moves()) { Device(one, here) { sheets.show(one) } } }
        item("end") {
            Column(moves().padding(top = 16.dp), Arrangement.spacedBy(12.dp)) {
                if (others.size > 1) RedButton("Sign out everywhere else") { everywhere = true }
                Quiet(if (others.isEmpty()) "You are signed in nowhere else." else "Sign out where you no longer use Loomis, or on a device you lost.", Modifier.padding(horizontal = 4.dp))
            }
        }
    }
    if (everywhere) Confirm("Sign out on all other devices?", "You stay signed in here. Changes on them that have not reached the server yet are sent once they sign in again.", "Sign out", {
        others.forEach { one -> actions.send(Setup.EndDevice(one.id), failed = { tries++ }) {
            devices = devices?.filter { it.id != one.id }
            if (devices.orEmpty().all { it.here }) actions.say("Signed out on all other devices")
        } }
    }, { everywhere = false })
    val asked = sheets.open ?: return
    Confirm("Sign out of ${asked.name}?", "It has to sign in again. Changes on it that have not reached the server yet are sent after that.", "Sign out there", {
        actions.send(Setup.EndDevice(asked.id), "Signed out of ${asked.name}", failed = { tries++ }) { devices = devices?.filter { it.id != asked.id } }
    }, sheets::closed)
}

/** A device, when it was used last, and the way to sign it out. */
@Composable
private fun Device(one: SignedInOn, here: Here, onEnd: (() -> Unit)?) {
    val used = moment(one.lastUsedMs, here)
    val said = if (one.here || used == "Now") "Active now" else "Last used ${if (used == "Yesterday") "yesterday" else used}"
    Row(
        Modifier.fillMaxWidth().semantics(mergeDescendants = onEnd == null) { }.parted().heightIn(min = 58.dp).padding(horizontal = 14.dp, vertical = 8.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Tile(if (one.here) Icons.Devices else Icons.Gadgets, if (one.here) LoomisTheme.colors.ok else LoomisTheme.colors.neutral)
        Column(Modifier.weight(1f)) {
            Text(one.name, style = type(15f, Medium))
            Quiet(said, size = 13f)
        }
        if (onEnd != null) SmallButton("Sign out", onEnd, Modifier.semantics { contentDescription = "Sign out of ${one.name}" }, main = false)
    }
}
