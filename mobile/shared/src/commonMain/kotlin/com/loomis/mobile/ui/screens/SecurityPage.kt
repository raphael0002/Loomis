package com.loomis.mobile.ui.screens

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.Offer
import com.loomis.mobile.ui.model.Provider
import com.loomis.mobile.ui.model.SecondStep
import com.loomis.mobile.ui.model.SecurityData
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Option
import com.loomis.mobile.ui.parts.Panel
import com.loomis.mobile.ui.parts.Picker
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SheetRow
import com.loomis.mobile.ui.parts.Sheets
import com.loomis.mobile.ui.parts.Watch
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.Written
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.launch

internal sealed interface SecurityOver {
    data class Off(val way: Provider) : SecurityOver
    data object Idle : SecurityOver
    data object Again : SecurityOver
    data object Everybody : SecurityOver
    data object Domains : SecurityOver

    /** Before the workspace asks for a second step, whoever turns that on has passed their own. */
    data object OwnFirst : SecurityOver
    data object AskStep : SecurityOver
    data object StopStep : SecurityOver
}

private val Provider.about: String
    get() = when (this) {
        Provider.Google -> "For Google and Google Workspace accounts"
        Provider.Microsoft -> "For Entra ID accounts"
        Provider.GitHub -> "For GitHub accounts"
    }

private fun daysWords(days: Int?): String = if (days == null) "Never" else "After ${count(days, "day")}"

internal fun domainWords(domains: List<String>): String = when (domains.size) {
    0 -> "All"
    1 -> domains[0]
    else -> "${domains.size} domains"
}

/** What pressing the switch asks first, or null while it cannot be pressed: [own] is not known yet, or the server has none. */
internal fun stepSwitch(on: Boolean, own: SecondStep?): SecurityOver? = when {
    on -> SecurityOver.StopStep
    own?.offered != true -> null
    own.on && own.passed -> SecurityOver.AskStep
    else -> SecurityOver.OwnFirst
}

/** Who may sign in to the workspace, how, and for how long. */
@Composable
internal fun SecurityPage() {
    Watch(Screen.Security)
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val data by actions.loomis.security.collectAsStateWithLifecycle()
    val own = rememberSecondStep()
    val sheets = remember { Sheets<SecurityOver>() }
    val gap = Modifier.padding(top = 24.dp)
    SetupPage("Security", ready = data != null, offered = Offer.Security in LocalSession.current.offers) {
        val shown = data ?: return@SetupPage
        item("ways") {
            Panel("Ways to sign in", note = "The way you signed in yourself stays on: turned off, it would lock you out.") {
                    shown.ways.forEach { way ->
                        val name = way.provider.name
                        SheetRow(name, if (way.last) "Keep at least one way to sign in" else way.provider.about, turned = way.on, mark = { Icon(way.provider.icon, null) }, onClick = if (way.last) null else ({
                            if (way.on) sheets.show(SecurityOver.Off(way.provider)) else {
                                haptics.toggle(true)
                                actions.send(Setup.SetSignIn(way.provider, true), "$name sign-in is on")
                            }
                        }))
                    }
            }
        }
        // A server from before these rules would hang up at them, and at every change that waits behind them.
        if (own?.known == true) item("who") {
            Panel("Who gets in", gap) {
                SheetRow("Email addresses", "Everyone’s, or only those of your company", end = domainWords(shown.domains)) { sheets.show(SecurityOver.Domains) }
                val asks = stepSwitch(shown.secondStep, own)
                val about = if (!own.offered) "This server does not have it yet" else "A code from an app besides the sign-in"
                SheetRow("Second step", about, turned = shown.secondStep, onClick = asks?.let { { sheets.show(it) } })
            }
        }
        item("idle") {
            Panel("Sessions", gap) {
                SheetRow("Sign out when idle", "Applies to everyone, on every device", end = daysWords(shown.idleDays)) { sheets.show(SecurityOver.Idle) }
                if (own?.known == true) SheetRow("Sign in again after", "Counted from the sign-in, used or not", end = daysWords(shown.sessionDays)) { sheets.show(SecurityOver.Again) }
                if (own?.known == true) SheetRow("Sign everybody out", color = LoomisTheme.colors.bad.text) { sheets.show(SecurityOver.Everybody) }
            }
        }
    }
    data?.let { SecuritySheets(it, sheets) }
}

@Composable
private fun SecuritySheets(data: SecurityData, sheets: Sheets<SecurityOver>) {
    val actions = LocalActions.current
    val go = LocalGo.current
    fun days(choices: List<Int>): List<Option<Int?>> = (choices + null).map { Option(it, daysWords(it)) {} }
    when (val sheet = sheets.open) {
        null -> {}
        is SecurityOver.Off -> Confirm("Turn off ${sheet.way.name} sign-in?", "People who only sign in this way can’t get in until it is on again.", "Turn off", {
            actions.send(Setup.SetSignIn(sheet.way, false), "${sheet.way.name} sign-in is off")
        }, sheets::closed)
        SecurityOver.Idle -> Picker("Sign people out when idle?", days(data.idleChoices), setOf(data.idleDays), { days ->
            if (days != data.idleDays) actions.send(Setup.SetIdle(days), if (days == null) "People stay signed in until they sign out" else "People are signed out after ${count(days, "day")} without use")
        }, sheets::closed)
        SecurityOver.Again -> Picker("When do people sign in again?", days(data.sessionChoices), setOf(data.sessionDays), { days ->
            if (days != data.sessionDays) actions.send(Setup.SetSessionDays(days), if (days == null) "A sign-in lasts now" else "People sign in again after ${count(days, "day")}")
        }, sheets::closed)
        SecurityOver.Everybody -> Confirm("Sign everybody out?", "Everybody has to sign in again for this workspace, you too. API keys stop working for good.", "Sign everybody out", {
            actions.send(Setup.SignEverybodyOut, "Everybody has to sign in again")
        }, sheets::closed)
        SecurityOver.Domains -> DomainsSheet(data.domains, sheets::closed)
        SecurityOver.OwnFirst -> Confirm("Your own second step first", "Otherwise you would lock yourself out. Once you have typed a code of your own, you can ask everybody for one.", "Go on", {
            go.open(Over.SecondStep(pass = true))
        }, sheets::closed, needs = true)
        SecurityOver.AskStep -> Confirm(
            "Ask everybody for a second step?",
            "Everybody needs a code app to get in. Apps older than this version cannot get in at all, and API keys made without a second step stop working for good.",
            "Ask everybody",
            { actions.send(Setup.AskSecondStep(true), "Everybody needs a second step now") },
            sheets::closed,
        )
        SecurityOver.StopStep -> Confirm("Stop asking for a second step?", "People get in with their sign-in alone.", "Stop asking", {
            actions.send(Setup.AskSecondStep(false), "The second step is off")
        }, sheets::closed)
    }
}

/** Which addresses get in. What is wrong with one is said under the field. */
@Composable
private fun DomainsSheet(now: List<String>, onClosed: () -> Unit) {
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val scope = rememberCoroutineScope()
    val focus = remember { FocusRequester() }
    val before = remember { now.joinToString(", ") }
    var words by rememberSaveable { mutableStateOf(before) }
    var wrong by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var saved by remember { mutableStateOf(false) }
    Written({ !saved && words.trim() != before }, onClosed) { closed ->
        Sheet("Which addresses get in?", closed) { close ->
            fun save(text: String) {
                if (busy) return
                if (text == before) return close()
                busy = true
                scope.launch {
                    val reply = actions.loomis.call(Setup.SetDomains(text))
                    busy = false
                    wrong = reply.error
                    if (reply.error != null) return@launch haptics.reject()
                    haptics.confirm()
                    saved = true
                    actions.say(if (text.isEmpty()) "Every address gets in" else "Only these addresses get in", reply.undo)
                    close()
                }
            }
            LaunchedEffect(Unit) { if (now.isEmpty()) focus.requestFocus() }
            Form({ MainButton("Save", { save(words.trim()) }, enabled = !busy) }) {
                Plain(
                    words,
                    {
                        words = it
                        wrong = null
                    },
                    "acme.com, acme.org",
                    type(22f),
                    Modifier.fillMaxWidth().focusRequester(focus),
                    KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
                    { save(words.trim()) },
                    "Domains",
                )
                wrong?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, LoomisTheme.colors.bad.text, style = type(14f, Medium)) }
                Quiet("Only people with an address at these domains get in. Split them with commas or spaces. With none, every address gets in.")
                if (now.isNotEmpty()) WideButton("Let in every address", { save("") }, outline = true)
            }
        }
    }
}
