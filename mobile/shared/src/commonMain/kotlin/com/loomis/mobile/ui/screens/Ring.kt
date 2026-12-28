package com.loomis.mobile.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Calling
import com.loomis.mobile.core.Ringer
import com.loomis.mobile.core.Ringing
import com.loomis.mobile.core.Stage
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ClockText
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.Prefs
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.callClock
import com.loomis.mobile.ui.parts.elapsedSeconds
import com.loomis.mobile.ui.theme.BadgeRed
import com.loomis.mobile.ui.theme.Haptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.SwipeGreen
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/**
 * A call over the lock screen: who it is, and once it is taken, how to mute and leave it. Anyone who
 * holds the phone sees this, so nothing else of the workspace is on it.
 */
@Composable
fun RingScreen(ring: Ringing, calling: Calling, ringer: Ringer, answers: Boolean, prefs: Prefs, still: Boolean, onOpen: () -> Unit, onDone: () -> Unit) {
    LoomisTheme(prefs.look, still) {
        val colors = LoomisTheme.colors
        val feedback = LocalHapticFeedback.current
        val haptics = remember(feedback) { Haptics(feedback) { prefs.haptics } }
        val scope = rememberCoroutineScope()
        var taken by remember { mutableStateOf(false) }
        var refused by remember { mutableStateOf("") }
        val own by calling.own.collectAsStateWithLifecycle()
        val into = ringer.about(ring)?.let { about -> about.name.takeIf { it != about.by.name } } ?: ring.into
        val call = own?.takeIf { it.channel == ring.channel && it.stage != Stage.Over }
        fun take() {
            taken = true
            val answered = ringer.answer(ring)
            scope.launch {
                answered.join()
                calling.own.first { it == null || it.stage == Stage.Over }
                onDone()
            }
        }
        LaunchedEffect(ring) {
            if (answers) take()
            // Answered elsewhere, taken back, or over.
            ringer.rings.first { all -> all.none { it.place == ring.place } }
            if (!taken) onDone()
        }
        Column(Modifier.fillMaxSize().background(colors.ground).safeDrawingPadding().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState()), Arrangement.spacedBy(14.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
                Avatar(Person(ring.user, ring.by, 0), size = 120.dp, signed = false)
                Text(ring.by, Modifier.padding(top = 10.dp).semantics { heading() }, style = type(30f, Strong, -0.03f, 1.15f), textAlign = TextAlign.Center)
                val since = call?.sinceMs
                if (since != null) {
                    ClockText(elapsedSeconds(since), type(17f, Medium, figures = true), color = colors.quiet, words = ::callClock)
                } else {
                    Text(if (call != null || taken) "Joining…" else if (into == null) "is calling you on Loomis" else "invites you to $into", color = colors.quiet, style = type(17f), textAlign = TextAlign.Center)
                }
            }
            if (call == null && !taken) {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Answer("Decline", BadgeRed, 135f, Modifier.weight(1f)) {
                        haptics.reject()
                        ringer.declineNow(ring)
                    }
                    Answer("Accept", SwipeGreen, 0f, Modifier.weight(1f)) {
                        haptics.confirm()
                        take()
                    }
                }
            } else {
                Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
                    if (refused.isNotEmpty()) Text(refused, Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }, colors.warn.text, style = type(15f, Medium), textAlign = TextAlign.Center)
                    if (call != null) WideButton(if (call.muted) "Turn the microphone on" else "Mute", { refused = calling.mute(!call.muted).orEmpty() }, icon = if (call.muted) Icons.Mic else Icons.MicOff)
                    WideButton("Open Loomis", onOpen)
                    Answer("Leave", BadgeRed, 135f, Modifier.fillMaxWidth()) {
                        haptics.reject()
                        calling.leave()
                        onDone()
                    }
                }
            }
        }
    }
}
