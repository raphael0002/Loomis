package com.loomis.mobile.ui.screens

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.max
import androidx.navigationevent.NavigationEventInfo
import androidx.navigationevent.compose.NavigationBackHandler
import androidx.navigationevent.compose.rememberNavigationEventState
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Loomis
import com.loomis.mobile.core.Session
import com.loomis.mobile.ui.model.Provider
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Named
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Title
import com.loomis.mobile.ui.parts.Trouble
import com.loomis.mobile.ui.parts.Waiting
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.pulses
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.moving
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer

private enum class Step { Ways, Address, Waiting }

/** An address as people say it. The core completes and checks what was typed. */
private fun serverName(address: String) = address.substringAfter("://").trimEnd('/')

/** The ways in at the hosted server, or at the team's own; then Google's sheet or a page of the browser. */
@Composable
internal fun SignInScreen(loomis: Loomis, session: Session.SignedOut) {
    val scope = rememberCoroutineScope()
    val haptics = LocalHaptics.current
    var server by rememberSaveable { mutableStateOf(session.server) }
    var typed by rememberSaveable { mutableStateOf("") }
    // No sign-in outlives the app, so one that was waited for is asked for again.
    val kept = Saver<Step, String>({ if (it == Step.Waiting) Step.Ways.name else it.name }, Step::valueOf)
    var step by rememberSaveable(stateSaver = kept) { mutableStateOf(Step.Ways) }
    var tries by remember { mutableIntStateOf(0) }
    var ways by remember { mutableStateOf<List<Provider>?>(null) }
    var unreached by remember { mutableStateOf<String?>(null) }
    var refusal by remember { mutableStateOf(session.reason) }

    LaunchedEffect(server, tries) {
        ways = null
        unreached = null
        val reply = loomis.call(Call.Providers(server))
        val found = reply.read(ListSerializer(Provider.serializer())).orEmpty()
        if (found.isEmpty()) unreached = reply.error ?: "This server has no way to sign in yet. Ask the person who runs it." else ways = found
    }

    val ownServer = serverName(server) != serverName(session.hosted)

    fun use(address: String) {
        refusal = null
        server = address
        tries++
        step = Step.Ways
    }

    fun signIn(provider: Provider) {
        step = Step.Waiting
        refusal = null
        scope.launch {
            val reply = loomis.call(Call.SignIn(server, provider))
            if (reply.error != null) {
                haptics.reject()
                refusal = reply.error
                step = Step.Ways
            } else {
                haptics.confirm()
            }
        }
    }

    fun cancel() {
        scope.launch { loomis.call(Call.CancelSignIn) }
        step = Step.Ways
    }

    NavigationBackHandler(rememberNavigationEventState(NavigationEventInfo.None), isBackEnabled = step != Step.Ways) {
        if (step == Step.Waiting) cancel() else step = Step.Ways
    }
    val colors = LoomisTheme.colors
    Box(Modifier.fillMaxSize().background(colors.ground).safeDrawingPadding().imePadding(), Alignment.Center) {
        Column(Modifier.widthIn(max = 480.dp).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 32.dp)) {
            Box(Modifier.size(64.dp).background(colors.main, Corners.Card), Alignment.Center) {
                Icon(Icons.Symbol, null, Modifier.size(46.dp).landing(colors.onMain), tint = colors.onMain)
            }
            Title(if (step == Step.Address) "Server" else "Welcome to Loomis", Modifier.padding(top = 24.dp, bottom = 6.dp))
            val out = moving.fastEffectsSpec<Float>()
            val into = moving.slowEffectsSpec<Float>()
            AnimatedContent(step, Modifier.fillMaxWidth(), { fadeIn(into) togetherWith fadeOut(out) }) { shown ->
                Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
                    when (shown) {
                        Step.Ways -> {
                            Lead(if (ownServer) "At ${serverName(server)}" else "Plan the work, talk about it and track the time in one place.")
                            refusal?.let { Trouble(it) }
                            val trouble = unreached
                            if (trouble != null) {
                                Trouble(trouble)
                                MainButton("Try again", { tries++ })
                            } else {
                                Ways(ways, ::signIn)
                            }
                            WideButton("Change server", {
                                if (ownServer) typed = server
                                step = Step.Address
                            }, icon = Icons.Server)
                            if (ownServer) TextAction("Use the hosted server", { use(session.hosted) }, Modifier.align(Alignment.CenterHorizontally))
                            Quiet("You need an invitation, or you can make a workspace after you sign in.", Modifier.padding(top = 6.dp), 13.5f)
                        }
                        Step.Address -> {
                            val focus = remember { FocusRequester() }
                            LaunchedEffect(Unit) { focus.requestFocus() }
                            val next = { if (typed.isNotBlank()) use(typed.trim()) }
                            Lead("Use Loomis on the server your team runs.")
                            Named(
                                "Address",
                                typed,
                                { typed = it },
                                "loomis.yourcompany.com",
                                Modifier.focusRequester(focus),
                                "The person who runs it knows it.",
                                KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Uri),
                                onDone = next,
                            )
                            MainButton("Save and connect", next, Modifier.padding(top = 8.dp), enabled = typed.isNotBlank())
                            TextAction("Back", { step = Step.Ways }, Modifier.align(Alignment.CenterHorizontally))
                        }
                        Step.Waiting -> {
                            Lead("Finish signing in on the page that opened. Loomis goes on by itself.")
                            Waiting(Modifier.align(Alignment.CenterHorizontally).padding(vertical = 28.dp))
                            TextAction("Cancel", ::cancel, Modifier.align(Alignment.CenterHorizontally))
                        }
                    }
                }
            }
        }
    }
}

/** The buttons, or their empty places while the server is asked, so nothing jumps when they come. */
@Composable
private fun Ways(ways: List<Provider>?, onPick: (Provider) -> Unit) {
    // The first is the one most people take.
    if (ways != null) return ways.forEachIndexed { at, way ->
        if (at == 0) MainButton("Continue with ${way.name}", { onPick(way) }) else WideButton("Continue with ${way.name}", { onPick(way) }, outline = true, icon = way.icon)
    }
    Column(Modifier.fillMaxWidth().semantics { contentDescription = "Loading the ways to sign in" }.pulses(), Arrangement.spacedBy(10.dp)) {
        repeat(2) { Box(Modifier.fillMaxWidth().height(52.dp).background(LoomisTheme.colors.track, Corners.Control)) }
    }
}

@Composable
private fun Lead(text: String) = Text(text, Modifier.padding(bottom = 14.dp), LoomisTheme.colors.text2, style = type(15.5f, line = 1.5f))

internal val Provider.icon: ImageVector
    get() = when (this) {
        Provider.Google -> Icons.Google
        Provider.Microsoft -> Icons.Microsoft
        Provider.GitHub -> Icons.GitHub
    }
