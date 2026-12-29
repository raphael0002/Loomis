package com.loomis.mobile.ui.screens

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.input.rememberTextFieldState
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.AuditKind
import com.loomis.mobile.ui.model.AuditLog
import com.loomis.mobile.ui.model.Audited
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.Offer
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ChipButton
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.SoftField
import com.loomis.mobile.ui.parts.Trouble
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.dayOf
import com.loomis.mobile.ui.parts.layoutOut
import com.loomis.mobile.ui.parts.moves
import com.loomis.mobile.ui.parts.pastDay
import com.loomis.mobile.ui.parts.timeOf
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.serializer

private val FILTERS = listOf(
    null to "Everything",
    AuditKind.Private to "Private data",
    AuditKind.Role to "Roles",
    AuditKind.Member to "Members",
    AuditKind.Security to "Security",
)

/** The log is asked for once the typing stops this long. */
private const val TYPED_MS = 250L

/** What was changed about roles, members and sign-in, by whom and when, the newest first. */
@Composable
internal fun AuditPage() {
    val actions = LocalActions.current
    val loomis = actions.loomis
    val scope = rememberCoroutineScope()
    val online = LocalSession.current.link == Link.Online
    val query = rememberTextFieldState()
    val words = query.text.trim().toString()
    var kind by rememberSaveable { mutableStateOf<AuditKind?>(null) }
    var log by remember { mutableStateOf<AuditLog?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var tries by remember { mutableIntStateOf(0) }
    var loading by remember { mutableStateOf(false) }
    LaunchedEffect(kind, words, tries) {
        if (log != null) delay(TYPED_MS)
        loading = false
        val reply = loomis.call(Setup.Audit(kind, words))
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
            val reply = loomis.call(Setup.Audit(kind, words, now.entries.last().id))
            // Another search answered meanwhile.
            if (log !== now) return@launch
            loading = false
            reply.error?.let(actions::refuse)
            reply.read(AuditLog.serializer())?.let { log = AuditLog(now.entries + it.entries, it.more) }
        }
    }
    val again: () -> Unit = {
        problem = null
        tries++
    }
    SetupPage("Audit log", ready = log != null, offered = Offer.Audit in LocalSession.current.offers, problem = problem, onAgain = again) {
        val shown = log ?: return@SetupPage
        item("search") {
            Column(Modifier.padding(bottom = 10.dp), Arrangement.spacedBy(10.dp)) {
                SoftField(query, "Search the log", Modifier.fillMaxWidth(), one = true)
                Row(Modifier.layoutOut(20.dp).horizontalScroll(rememberScrollState()).padding(horizontal = 20.dp), Arrangement.spacedBy(8.dp)) {
                    FILTERS.forEach { (one, name) -> ChipButton(name, one == kind, { kind = one }) }
                }
            }
        }
        problem?.let { item("problem") { Trouble(it, Modifier.padding(vertical = 8.dp)) } }
        items(shown.entries, { it.id }) { Entry(it, moves()) }
        if (shown.entries.isEmpty()) {
            item("none") {
                val all = kind == null && words.isEmpty()
                Quiet(if (all) "Nothing here yet. Changes to roles, members and sign-in appear in this list." else "Nothing found. Try another word or filter.", Modifier.padding(top = 8.dp), 15f)
            }
        } else {
            item("end") {
                Column(Modifier.padding(top = 14.dp), Arrangement.spacedBy(12.dp)) {
                    if (shown.more) WideButton(if (loading) "Loading…" else "Show older entries", { older(shown) }, outline = true)
                    Quiet("Entries can’t be edited or deleted. They are kept for 2 years.", size = 13.5f)
                }
            }
        }
    }
}

@Composable
private fun Entry(entry: Audited, modifier: Modifier) {
    val here = LocalHere.current
    val who = entry.by?.name ?: if (entry.left) "Former member" else "Not signed in"
    val at = "${pastDay(dayOf(entry.atMs, here), here.today)}, ${timeOf(entry.atMs, here)}"
    Row(modifier.fillMaxWidth().semantics(mergeDescendants = true) { }.padding(vertical = 10.dp), Arrangement.spacedBy(13.dp)) {
        Avatar(entry.by, size = 36.dp, signed = false)
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text(entry.what, style = type(15.5f, Medium, line = 1.35f))
            Quiet(listOf(who, at, entry.device).filter { it.isNotEmpty() }.joinToString(", "), size = 13f)
        }
    }
}
