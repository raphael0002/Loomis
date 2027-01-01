package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.link
import com.loomis.mobile.ui.model.Addressed
import com.loomis.mobile.ui.model.InviteLink
import com.loomis.mobile.ui.model.Inviting
import com.loomis.mobile.ui.model.LinkChange
import com.loomis.mobile.ui.model.RoleOffer
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Group
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.Waiting
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.dayOf
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.soft
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay
import kotlinx.serialization.builtins.serializer

/** The separators between addresses; after one, the address before it is finished. */
private const val BETWEEN = " ,;\n>"

/** Asks people to join by email: one address, or a pasted list. */
@Composable
internal fun InvitePeopleSheet(onClosed: () -> Unit) {
    Watch(Screen.People)
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val data by actions.loomis.everyone.collectAsStateWithLifecycle()
    val offer = data?.inviting ?: return Sheet("Invite people", onClosed) { }
    var text by rememberSaveable { mutableStateOf("") }
    var chosen by rememberSaveable { mutableStateOf(offer.usual) }
    var projects by rememberSaveable { mutableStateOf(emptyList<String>()) }
    var found by remember { mutableStateOf<Addressed?>(null) }
    var sent by remember { mutableStateOf(false) }
    val sending = rememberOnce()
    val role = offer.roles.find { it.id == chosen } ?: offer.roles.first()
    LaunchedEffect(text) {
        // The word that is still being written is not wrong yet.
        val done = text.take(text.indexOfLast { it in BETWEEN } + 1)
        delay(WRITTEN_MS)
        found = if (done.isBlank()) null else actions.loomis.call(Call.CheckAddresses(done)).read(Addressed.serializer())
    }
    Written({ !sent && text.isNotBlank() }, onClosed) { closed ->
        Sheet("Invite people", closed) { close ->
            fun send() = sending.send(Call.CheckAddresses(text)) { reply ->
                val all = reply.read(Addressed.serializer()) ?: return@send
                found = all
                // It is said below the field.
                if (all.wrong.isNotEmpty()) return@send haptics.reject()
                sending.send(Call.Invite(all.emails, role.id, projects), if (all.emails.size == 1) "Invited ${all.emails.single()}" else "Invited ${all.emails.size} people") {
                    haptics.confirm()
                    sent = true
                    close()
                }
            }
            val size = found?.emails?.size ?: 0
            val wrong = found?.wrong.orEmpty().isNotEmpty()
            Form({ MainButton(if (size > 1 && !wrong) "Send $size invitations" else "Send invitation", ::send, enabled = !sending.busy && !wrong && text.isNotBlank()) }) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Quiet("Email addresses")
                    Plain(
                        text,
                        { text = it },
                        "name@company.com, or paste a list",
                        type(16f),
                        Modifier.soft().fillMaxWidth(),
                        KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Email),
                    )
                    found?.let { Addresses(it) }
                }
                Group("Role") { offer.roles.forEach { ChipButton(it.name, it.id == role.id, { chosen = it.id }) } }
                if (role.about.isNotEmpty()) Quiet(role.about, size = 13f)
                Into(offer, role, projects) {
                    projects = if (it in projects) projects - it else projects + it
                }
                Quiet("Invitations expire after 7 days.", size = 13f)
            }
        }
    }
}

private const val WRITTEN_MS = 350L

/** What is wrong with the addresses, and which are not of the company. */
@Composable
private fun Addresses(found: Addressed) {
    val colors = LoomisTheme.colors
    found.wrong.forEach { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, colors.bad.text, style = type(14f)) }
    val outside = found.outside
    if (outside.isNotEmpty()) {
        Text(
            if (outside.size == 1) "${outside.single()} is not an address of your company." else "${outside.size} of them are not addresses of your company.",
            color = colors.warn.text,
            style = type(14f),
        )
    }
}

/** The projects they start in. */
@Composable
private fun Into(offer: Inviting, role: RoleOffer, chosen: List<String>, onPick: (String) -> Unit) {
    if (role.everywhere) return Quiet("The ${role.name} role sees every project.", size = 13f)
    if (offer.projects.isEmpty()) return
    Group("Projects") { offer.projects.forEach { ChipButton(it.name, it.id in chosen, { onPick(it.id) }, color = LoomisTheme.colors.chosen(it.color)) } }
    Quiet(if (role.guest) "Choose at least one." else "You can change this later.", size = 13f)
}

/** One link that lets in everyone with an address at the company. */
@Composable
internal fun InviteLinkSheet(onClosed: () -> Unit) {
    Watch(Screen.People)
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val phone = LocalPhone.current
    val people by actions.loomis.everyone.collectAsStateWithLifecycle()
    val gets = people?.inviting?.byLink?.let { " They get the $it role." }.orEmpty()
    val here = LocalHere.current
    var link by remember { mutableStateOf<InviteLink?>(null) }
    var failed by remember { mutableStateOf<String?>(null) }
    var asking by remember { mutableStateOf<LinkChange?>(null) }
    val sending = rememberOnce()
    LaunchedEffect(Unit) {
        val reply = actions.loomis.call(Call.InviteLink)
        failed = reply.error
        link = reply.read(InviteLink.serializer())
    }
    fun change(to: LinkChange) = sending.send(Call.ChangeInviteLink(to), to.said) {
        haptics.confirm()
        link = it.read(InviteLink.serializer())
    }
    asking?.let { to ->
        val reset = to == LinkChange.Reset
        return Confirm(
            if (reset) "Replace the invite link?" else "Turn off the invite link?",
            "Nobody can join with the link you shared before. People who joined stay.",
            if (reset) "Replace link" else "Turn off",
            { change(to) },
            { asking = null },
        )
    }
    Sheet("Invite link", onClosed) { close ->
        val now = link
        val domain = now?.domain
        val url = now?.url
        Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 22.dp), Arrangement.spacedBy(12.dp)) {
            when {
                failed != null -> Quiet(failed.orEmpty(), size = 15f)
                now == null -> Waiting()
                domain == null -> Quiet("It lets in everyone with an address at your company. The owner’s address is at a public mail service, so there is no company to go by.", size = 15f)
                url == null -> {
                    Quiet("Anyone with an @$domain email can join with this link.$gets It is off now.", size = 15f)
                    MainButton("Turn on", { change(LinkChange.On) }, enabled = !sending.busy)
                }
                else -> {
                    Quiet("Anyone with an @$domain email can join with this link.$gets", size = 15f)
                    Text(url, Modifier.soft().fillMaxWidth(), style = type(14.5f))
                    now.expiresMs?.let { Quiet("Expires ${shortDay(dayOf(it, here), here.today)}. Replacing it stops the old link straight away.", size = 13f) }
                    MainButton("Copy link", {
                        phone.copy(url)
                        actions.say("Invite link copied")
                        close()
                    })
                    WideButton("Replace link", { asking = LinkChange.Reset }, outline = true)
                    WideButton("Turn off", { asking = LinkChange.Off }, outline = true)
                }
            }
        }
    }
}

private val LinkChange.said: String
    get() = when (this) {
        LinkChange.On -> "The invite link is on"
        LinkChange.Off -> "The invite link is off"
        LinkChange.Reset -> "The old link no longer works"
    }
