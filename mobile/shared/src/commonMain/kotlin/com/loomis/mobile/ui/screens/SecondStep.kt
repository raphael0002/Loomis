package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Setup
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.SecondStep
import com.loomis.mobile.ui.model.SecondStepCodes
import com.loomis.mobile.ui.model.SecondStepSecret
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.KeepOffPictures
import com.loomis.mobile.ui.parts.Loading
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Message
import com.loomis.mobile.ui.parts.Plain
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.count
import com.loomis.mobile.ui.parts.rememberOnce
import com.loomis.mobile.ui.parts.secretCopy
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.type

private const val DIGITS = 6

internal enum class StepAsks { SetUp, Code, Manage }

/** What the sheet is there for: with [pass] to get in, otherwise to look after it. */
internal fun SecondStep.asks(pass: Boolean): StepAsks = if (!on) StepAsks.SetUp else if (pass) StepAsks.Code else StepAsks.Manage

/** The digits of a code, however it was typed or pasted. */
internal fun codeDigits(typed: String): String = typed.filter { it in '0'..'9' }.take(DIGITS)

/** Whether [typed] can be sent: six digits, or anything that may be a spare code. */
internal fun codeReady(typed: String, spare: Boolean): Boolean = if (spare) typed.isNotBlank() else typed.length == DIGITS

/** A key as people type it, four signs at a time. */
internal fun inFours(key: String): String = key.chunked(4).joinToString(" ")

internal fun spareWords(left: Int): String = if (left == 0) "No spare codes left" else "${count(left, "spare code")} left"

/** This person's own second step, asked for again after every change; null until the server says. */
@Composable
internal fun rememberSecondStep(): SecondStep? {
    val actions = LocalActions.current
    val online = LocalSession.current.link == Link.Online
    val step by produceState<SecondStep?>(null, actions.changes, online) {
        actions.loomis.call(Setup.SecondStep).read(SecondStep.serializer())?.let { value = it }
    }
    return step
}

/** Sets up a second step, types a code of it, or turns it off. The key and the codes are kept nowhere but here. */
@Composable
internal fun SecondStepSheet(pass: Boolean, onClosed: () -> Unit) {
    val loomis = LocalActions.current.loomis
    var step by remember { mutableStateOf<SecondStep?>(null) }
    var secret by remember { mutableStateOf<SecondStepSecret?>(null) }
    var codes by remember { mutableStateOf(emptyList<String>()) }
    var problem by remember { mutableStateOf<String?>(null) }
    var tries by remember { mutableIntStateOf(0) }
    var ending by remember { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    var kept by remember { mutableStateOf(false) }
    LaunchedEffect(tries) {
        val asked = loomis.call(Setup.SecondStep)
        val now = asked.read(SecondStep.serializer())
        val begun = if (now?.offered == true && !now.on) loomis.call(Setup.BeginSecondStep) else null
        secret = begun?.read(SecondStepSecret.serializer())
        problem = asked.error ?: begun?.error
        step = now
    }
    if (leaving) {
        return Confirm("Did you keep the spare codes?", "They are not shown again. Without them a lost phone can keep you out.", "Close anyway", { kept = true }, {
            if (kept) onClosed() else leaving = false
        }, no = "Show them again")
    }
    val now = step
    val asks = now?.asks(pass)
    val title = when {
        codes.isNotEmpty() -> "Keep your spare codes"
        ending -> "Turn off your second step?"
        asks == StepAsks.SetUp -> "Set up your second step"
        asks == StepAsks.Code -> "Enter your code"
        else -> "Your second step"
    }
    Sheet(title, { if (codes.isNotEmpty() && !kept) leaving = true else onClosed() }) { close ->
        val key = secret
        val trouble = problem
        when {
            codes.isNotEmpty() -> SpareCodes(codes) {
                kept = true
                close()
            }
            trouble != null -> Message(Icons.Offline, "Not loaded", trouble, action = "Try again") {
                problem = null
                step = null
                tries++
            }
            now == null -> Loading()
            !now.offered -> Message(Icons.Lock, "Not on this server", "It cannot keep a second step yet. Ask the person who runs it.")
            asks == StepAsks.SetUp -> if (key != null) SetUp(key) { if (it.isEmpty()) close() else codes = it }
            asks == StepAsks.Code -> CodeForm("Type the six digits your code app shows for Loomis.", "Continue", { Setup.PassSecondStep(it) }) { close() }
            ending -> CodeForm("Workspaces that ask for a second step stay closed to you on every device until you set it up again. Type a code to turn it off.", "Turn off", { Setup.EndSecondStep(it) }, "Your second step is off") { close() }
            else -> Manage(now.spare) { ending = true }
        }
    }
}

@Composable
private fun Said(text: String) = Text(text, color = LoomisTheme.colors.text2, style = type(15.5f, line = 1.5f))

@Composable
private fun ColumnScope.SetUp(key: SecondStepSecret, onCodes: (List<String>) -> Unit) {
    val colors = LoomisTheme.colors
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val apps = LocalUriHandler.current
    val copy = secretCopy()
    KeepOffPictures()
    val sending = rememberOnce()
    var typed by remember { mutableStateOf("") }
    fun turnOn() {
        if (!codeReady(typed, spare = false)) return
        sending.send(Setup.PassSecondStep(typed)) {
            haptics.confirm()
            onCodes(it.read(SecondStepCodes.serializer())?.spare.orEmpty())
        }
    }
    Form({ MainButton("Turn on", ::turnOn, enabled = codeReady(typed, spare = false) && !sending.busy) }) {
        Said("Workspaces that ask for it let you in with a code from an app, such as Google Authenticator. Add Loomis to that app, then type the code it shows.")
        WideButton("Open code app", {
            try {
                apps.openUri(key.link)
            } catch (_: IllegalArgumentException) {
                actions.refuse("No app on this phone takes the key. Get a code app, or type the key into one yourself.")
            }
        }, icon = Icons.Shield)
        Column(Modifier.fillMaxWidth().background(colors.track, Corners.Control).padding(start = 16.dp, end = 4.dp, bottom = 14.dp)) {
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                Quiet("Or type this key into it", Modifier.weight(1f))
                TextAction("Copy key", { copy(key.secret, "Key copied") })
            }
            Text(inFours(key.secret), Modifier.padding(end = 12.dp), style = type(17f, Medium, figures = true))
        }
        CodeField(typed, spare = false, ::turnOn) { typed = it }
    }
}

@Composable
private fun CodeField(typed: String, spare: Boolean, onDone: () -> Unit, modifier: Modifier = Modifier, onChange: (String) -> Unit) = Plain(
    typed,
    { onChange(if (spare) it else codeDigits(it)) },
    if (spare) "Spare code" else "Six-digit code",
    type(22f, Medium, figures = true),
    modifier.padding(vertical = 4.dp),
    // A keyboard learns nothing from a field for passwords.
    if (spare) KeyboardOptions(KeyboardCapitalization.Characters, autoCorrectEnabled = false, keyboardType = KeyboardType.Password) else KeyboardOptions(keyboardType = KeyboardType.Number),
    onDone,
)

/** Asks for a code of the app, or a spare one, and sends it. */
@Composable
private fun ColumnScope.CodeForm(about: String, act: String, call: (String) -> Call, done: String? = null, onDone: () -> Unit) {
    val haptics = LocalHaptics.current
    val sending = rememberOnce()
    val focus = remember { FocusRequester() }
    var spare by remember { mutableStateOf(false) }
    var typed by remember { mutableStateOf("") }
    fun send() {
        if (!codeReady(typed, spare)) return
        sending.send(call(typed.trim()), done) {
            haptics.confirm()
            onDone()
        }
    }
    LaunchedEffect(spare) { focus.requestFocus() }
    Form({ MainButton(act, ::send, enabled = codeReady(typed, spare) && !sending.busy) }) {
        Said(if (spare) "Type one of the spare codes you kept. Each works once." else about)
        CodeField(typed, spare, ::send, Modifier.focusRequester(focus)) { typed = it }
        TextAction(if (spare) "Use the code app" else "Use a spare code", {
            typed = ""
            spare = !spare
        })
    }
}

@Composable
private fun ColumnScope.SpareCodes(codes: List<String>, onKept: () -> Unit) {
    val copy = secretCopy()
    KeepOffPictures()
    Form({ MainButton("I have kept them", onKept) }) {
        Said("Your second step is on. Each of these codes lets you in once without your code app. They are shown only now, so keep them somewhere other than this phone.")
        Column(Modifier.fillMaxWidth().background(LoomisTheme.colors.track, Corners.Control).padding(16.dp), Arrangement.spacedBy(8.dp)) {
            codes.forEach { Text(it, style = type(16f, Medium, figures = true)) }
        }
        WideButton("Copy all", { copy(codes.joinToString("\n"), "Spare codes copied") }, icon = Icons.Copy)
    }
}

@Composable
private fun ColumnScope.Manage(spare: Int, onEnd: () -> Unit) = Form({ WideButton("Turn off", onEnd, outline = true) }) {
    Said("It is on. Workspaces that ask for it let you in with a code from your code app, or with a spare code.")
    Column {
        Text(spareWords(spare), style = type(16f, Medium))
        Quiet("For new ones, turn it off and set it up again.")
    }
}

/** Why the open workspace asks for another sign-in, and the way to it. */
@Composable
internal fun SignInAgainSheet(onClosed: () -> Unit) {
    val session = LocalSession.current
    val actions = LocalActions.current
    val why = session.workspaces.find { it.id == session.workspace }?.needs ?: "This workspace asks you to sign in again."
    val others = if (session.workspaces.size > 1) " Your other workspaces open again after that too." else ""
    Confirm(
        "Sign in again?",
        "$why You come back to ${session.workspaceName}, and changes that were not sent yet are kept.$others",
        "Sign in",
        { actions.send(Setup.SignInAgain) },
        onClosed,
        needs = true,
    )
}
