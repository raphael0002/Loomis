package com.loomis.mobile.ui.screens

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Extra
import com.loomis.mobile.core.Loomis
import com.loomis.mobile.core.Stage
import com.loomis.mobile.ui.model.File
import com.loomis.mobile.ui.model.KeptVoice
import com.loomis.mobile.ui.model.KeptVoices
import com.loomis.mobile.ui.model.VoiceMade
import com.loomis.mobile.ui.parts.Confirm
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.LocalPrefs
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Speech
import com.loomis.mobile.ui.parts.callClock
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.mono
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.builtins.serializer

/** How often the microphone tells how loud it is, and for how many times that shows. */
private const val TICK_MS = 100
private const val LIVE_BARS = 40

/** The longest a spoken message can be (crates/domain/src/spoken.rs). */
internal const val LONGEST_VOICE_MS = 5 * 60_000

/** In percent. */
private val Speeds = listOf(100, 150, 200)

/** How long a spoken message is, for a screen: "0:07". */
internal fun voiceClock(ms: Int): String = callClock(ms / 1000L)

/** The one spoken message that plays, and the ones being made: each chat keeps its own until it is sent. Those of [before] wait again, and [keep] is told whenever others do. */
@Stable
internal class Voices(
    private val speech: Speech,
    private val loomis: Loomis,
    private val scope: CoroutineScope,
    before: List<KeptVoice> = emptyList(),
    private val keep: (List<KeptVoice>) -> Unit = {},
    private val refuse: (String) -> Unit,
) {
    var playing by mutableStateOf<String?>(null)
        private set
    var speed by mutableIntStateOf(Speeds.first())
        private set
    private val left = mutableStateMapOf<String, Int>()
    private val tapes = mutableMapOf<Pair<String, String?>, Tape>().apply { before.forEach { put(it.channel to it.thread, tape(it.made)) } }
    private var path = ""
    private var plays = 0

    init {
        speech.onTaken = ::quiet
    }

    /** Where someone listens, or stopped. */
    fun at(id: String): Int = left[id] ?: 0

    fun play(id: String, path: String) {
        stop()
        this.path = path
        playing = id
        val turn = ++plays
        speech.play(path, at(id), speed / 100f) { whole ->
            if (turn != plays) return@play
            playing = null
            left.remove(id)
            if (!whole) refuse("Loomis cannot play this voice message.")
        }
    }

    fun stop() {
        val id = playing ?: return
        left[id] = speech.atMs
        plays++
        playing = null
        speech.hush()
    }

    fun seek(id: String, ms: Int) {
        val goesOn = playing == id
        stop()
        left[id] = ms
        if (goesOn) play(id, path)
    }

    /** Reads where it is. */
    fun look() {
        playing?.let { left[it] = speech.atMs }
    }

    fun faster() {
        speed = Speeds[(Speeds.indexOf(speed) + 1) % Speeds.size]
        if (playing != null) speech.speed(speed / 100f)
    }

    /** Nothing plays and nothing records: a recording waits to be sent. */
    fun quiet() {
        stop()
        tapes.values.forEach { it.finish() }
    }

    fun tape(channel: String, thread: String?): Tape = tapes.getOrPut(channel to thread) { tape(null) }

    private fun tape(made: VoiceMade?): Tape = Tape(made, speech, loomis, scope, refuse, ::quiet) {
        keep(tapes.mapNotNull { (place, tape) -> tape.made?.let { KeptVoice(place.first, place.second, it) } })
    }
}

/** A spoken message while it is made. */
@Stable
internal class Tape(
    made: VoiceMade?,
    private val speech: Speech,
    private val loomis: Loomis,
    private val scope: CoroutineScope,
    private val refuse: (String) -> Unit,
    private val hush: () -> Unit,
    private val changed: () -> Unit,
) {
    var records by mutableStateOf(false)
        private set
    var made by mutableStateOf(made)
        private set

    /** It becomes a file, or goes out. */
    var busy by mutableStateOf(false)
        private set
    private var ticks by mutableIntStateOf(0)

    /** How loud it was last, the newest at the end. */
    var loud by mutableStateOf(emptyList<Float>())
        private set
    val on: Boolean get() = records || busy || made != null
    val ms: Int get() = made?.ms ?: (ticks * TICK_MS)

    fun start(): Boolean {
        if (on) return false
        hush()
        ticks = 0
        loud = emptyList()
        records = speech.record { level ->
            if (!records) return@record
            ticks++
            loud = (loud + level).takeLast(LIVE_BARS)
            if (ms >= LONGEST_VOICE_MS) finish()
        }
        if (!records) refuse("Something else on this phone uses the microphone.")
        return records
    }

    /** Ends the recording, which then waits to be heard; or goes on to [then]. */
    fun finish(then: (VoiceMade) -> Unit = {}) {
        if (!records) return
        records = false
        busy = true
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            val raw = speech.recorded()
            val reply = raw?.let { loomis.call(Extra.FinishVoice(it)) }
            busy = false
            made = reply?.read(VoiceMade.serializer())
            changed()
            made?.let(then) ?: refuse(reply?.error ?: "There is no room on this phone for a voice message.")
        }
    }

    /** Sends it about the message [replyTo], whose author hears nothing when [quiet]. */
    fun send(channel: String, thread: String?, replyTo: String? = null, quiet: Boolean = false, sent: () -> Unit) {
        if (records) return finish { send(channel, thread, replyTo, quiet, sent) }
        val voice = made ?: return
        if (busy) return
        busy = true
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            val error = loomis.call(Extra.SendVoice(channel, thread, voice.path, replyTo, quiet)).error
            busy = false
            if (error != null) return@launch refuse(error)
            made = null
            changed()
            sent()
        }
    }

    fun drop() {
        made?.let {
            speech.forget(it.path)
            made = null
            changed()
        }
        if (!records) return
        records = false
        busy = true
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            speech.recorded()?.let(speech::forget)
            busy = false
        }
    }
}

internal val LocalVoices = staticCompositionLocalOf<Voices> { error("no Voices") }

/** What plays and records in this workspace. It stops when the app is left or a call begins. */
@Composable
internal fun rememberVoices(me: String): Voices {
    val phone = LocalPhone.current
    val actions = LocalActions.current
    val prefs = LocalPrefs.current
    val scope = rememberCoroutineScope()
    val voices = remember(phone, actions, me) {
        val before = prefs.voices
        // Whoever was signed in here before does not leave their voice to the next one.
        if (before.user != me) {
            before.voices.forEach { phone.speech.forget(it.made.path) }
            prefs.voices = KeptVoices(me)
        }
        Voices(phone.speech, actions.loomis, scope, prefs.voices.voices, { prefs.voices = KeptVoices(me, it) }, actions::refuse)
    }
    val own by LocalCalling.current.own.collectAsStateWithLifecycle()
    val calls = own.let { it != null && it.stage != Stage.Over }
    LaunchedEffect(calls) { if (calls) voices.quiet() }
    LifecycleStartEffect(voices) { onStopOrDispose { voices.quiet() } }
    return voices
}

/** A spoken message in a chat. */
@Composable
internal fun VoiceTile(file: File, own: Boolean, onHold: () -> Unit) {
    val voice = file.voice ?: return
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) { Heard(file.id, voice.ms, voice.bars, null, if (own) Color.White else LoomisTheme.colors.text, onHold) }
}

/** The way to hear a spoken message: play, where one is in it, and how fast. Its file is at [path], or asked for first. */
@Composable
private fun RowScope.Heard(id: String, ms: Int, bars: List<Int>, path: String?, ink: Color = LoomisTheme.colors.text, onHold: (() -> Unit)? = null) {
    val colors = LoomisTheme.colors
    val voices = LocalVoices.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val plays = voices.playing == id
    val at = voices.at(id).coerceAtMost(ms)
    var asking by remember(id) { mutableStateOf(false) }
    LaunchedEffect(plays) {
        while (plays) {
            voices.look()
            delay(50)
        }
    }
    val play = {
        haptics.tick()
        when {
            plays -> voices.stop()
            path != null -> voices.play(id, path)
            !asking -> {
                asking = true
                actions.send(Extra.HearVoice(id), failed = { asking = false }) { reply ->
                    asking = false
                    reply.read(String.serializer())?.let { voices.play(id, it) }
                }
            }
        }
    }
    val hold = onHold?.let {
        {
            haptics.dragStart()
            it()
        }
    }
    Box(
        Modifier.press(play, CircleShape, holdLabel = "What you can do", onHold = hold).semantics { contentDescription = if (plays) "Pause" else "Play voice message, ${voiceClock(ms)}" }.size(48.dp),
        Alignment.Center,
    ) {
        Box(Modifier.background(ink, CircleShape).size(38.dp), Alignment.Center) { Icon(if (plays) Icons.Pause else Icons.Play, null, Modifier.size(17.dp), tint = if (ink == colors.text) colors.ground else colors.ownBubble) }
    }
    Wave(bars, at.toFloat() / ms.coerceAtLeast(1), ink, Modifier.weight(1f).padding(start = 4.dp), hold) { voices.seek(id, (it * ms).toInt()) }
    if (plays || at > 0) {
        val speed = if (voices.speed % 100 == 0) "${voices.speed / 100}x" else "${voices.speed / 100f}x"
        Box(
            Modifier.press({ haptics.tick(); voices.faster() }, CircleShape).semantics { contentDescription = "Speed $speed" }.heightIn(min = 48.dp).widthIn(min = 48.dp),
            Alignment.Center,
        ) { Text(speed, Modifier.clearAndSetSemantics { }, ink, style = type(13.5f, Strong, figures = true)) }
    }
    Text(voiceClock(if (plays || at > 0) at else ms), Modifier.padding(horizontal = 8.dp).clearAndSetSemantics { }, ink, fontFamily = mono, style = type(12.5f, figures = true))
}

/** How loud each part is; up to [share] it was heard. A press goes there. */
@Composable
private fun Wave(bars: List<Int>, share: Float, ink: Color, modifier: Modifier, onHold: (() -> Unit)?, onSeek: (Float) -> Unit) {
    val seek by rememberUpdatedState(onSeek)
    val hold by rememberUpdatedState(onHold)
    Canvas(
        modifier.height(48.dp).semantics {
            contentDescription = "Voice message"
            progressBarRangeInfo = ProgressBarRangeInfo(share.coerceIn(0f, 1f), 0f..1f)
            setProgress { seek(it.coerceIn(0f, 1f)); true }
        }.pointerInput(Unit) { detectTapGestures(onLongPress = { hold?.invoke() }) { seek((it.x / size.width).coerceIn(0f, 1f)) } },
    ) { bars(bars.size, { bars[it] / 100f }) { if (it < share * bars.size) ink else ink.copy(alpha = 0.35f) } }
}

/** [count] bars side by side, each as tall as [tall] says of it, from 0 to 1. */
private fun DrawScope.bars(count: Int, tall: (Int) -> Float, ink: (Int) -> Color) {
    val step = size.width / count
    val wide = step * 0.6f
    repeat(count) { at ->
        val high = maxOf(wide, size.height * 0.62f * tall(at))
        drawRoundRect(ink(at), Offset(step * at, (size.height - high) / 2), Size(wide, high), CornerRadius(wide / 2))
    }
}

/** In place of the field while a spoken message is made: how it goes, a way to hear it first, and one to throw it away. */
@Composable
internal fun RowScope.TapeBar(tape: Tape, hold: Hold) {
    val colors = LoomisTheme.colors
    val voices = LocalVoices.current
    val haptics = LocalHaptics.current
    val made = tape.made
    DisposableEffect(hold) { onDispose { hold.asks = false } }
    if (hold.on) {
        Quiet(if (hold.away) "Let go to remove it" else "Let go to send, slide left to remove", Modifier.weight(1f).padding(start = 14.dp).heightIn(min = 48.dp).semantics { liveRegion = LiveRegionMode.Polite }, 14.5f)
        Quiet(voiceClock(tape.ms), Modifier.padding(horizontal = 10.dp), 14.5f)
        return
    }
    IconAction(Icons.Bin, "Remove voice message", { hold.asks = true }, size = 22.dp)
    Row(Modifier.weight(1f).background(colors.track, Corners.Card).heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
        if (made != null) {
            Heard(made.path, made.ms, made.bars, made.path)
        } else {
            Quiet(voiceClock(tape.ms), Modifier.padding(start = 16.dp, end = 10.dp).semantics { contentDescription = "Recording" }, 14.5f)
            Canvas(Modifier.weight(1f).height(48.dp)) {
                val from = LIVE_BARS - tape.loud.size
                bars(LIVE_BARS, { if (it < from) 0f else tape.loud[it - from] }) { if (it < from) colors.faint else colors.accent }
            }
            IconAction(Icons.Stop, "Stop and listen first", { haptics.tick(); tape.finish() }, size = 22.dp)
        }
    }
    if (hold.asks) {
        Confirm("Remove this voice message?", "${voiceClock(tape.ms)} that you recorded are lost.", "Remove", {
            haptics.reject()
            voices.stop()
            tape.drop()
        }, { hold.asks = false })
    }
}

/** Records while it is held, or from one press to the next, which sends. */
@Composable
internal fun TapeButton(tape: Tape, hold: Hold, onSend: (sent: () -> Unit) -> Unit) {
    val colors = LoomisTheme.colors
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val calling = LocalCalling.current
    val phone = LocalPhone.current
    val voices = LocalVoices.current
    val start = {
        if (calling.runs) {
            actions.refuse("You are in a call. Record a voice message after it.")
        } else {
            phone.microphone(insist = true) { yes -> if (yes && tape.start()) haptics.confirm() }
        }
    }
    val send = {
        voices.stop()
        onSend { haptics.confirm() }
    }
    val letGo by rememberUpdatedState {
        val away = hold.away
        hold.end()
        if (away) {
            tape.finish()
            hold.asks = true
        } else {
            send()
        }
    }
    DisposableEffect(hold) { onDispose { hold.end() } }
    val reach = 96.dp
    Box(
        Modifier.press({ if (tape.on) send() else start() }, CircleShape, enabled = !tape.busy, holdLabel = "Record while you hold", onHold = {
            if (!tape.on) {
                // A screen reader holds without a finger, which could not be let go.
                if (hold.finger) hold.begin()
                start()
            }
        }).semantics { contentDescription = if (tape.on) "Send voice message" else "Record a voice message" }.pointerInput(hold) {
            awaitEachGesture {
                val from = awaitFirstDown(requireUnconsumed = false, PointerEventPass.Initial).position
                hold.finger = true
                do {
                    val event = awaitPointerEvent(PointerEventPass.Final)
                    hold.slide(from.x - event.changes.first().position.x > reach.toPx())
                } while (event.changes.any { it.pressed })
                hold.finger = false
                if (hold.on) letGo()
            }
        }.size(48.dp).padding(2.dp).background(if (tape.on) colors.ownBubble else Color.Transparent, round(16)),
        Alignment.Center,
    ) { Icon(if (tape.on) Icons.Send else Icons.Mic, null, Modifier.size(if (tape.on) 21.dp else 23.dp), tint = if (tape.on) Color.White else colors.text2) }
}

/** A finger that stays on the microphone, and whether it slid [away] from it. */
@Stable
internal class Hold {
    var on by mutableStateOf(false)
        private set
    var away by mutableStateOf(false)
        private set

    /** Whether to throw the recording away is being asked. */
    var asks by mutableStateOf(false)

    /** It is down. */
    var finger = false

    fun begin() {
        on = true
        away = false
    }

    fun slide(far: Boolean) {
        away = on && far
    }

    fun end() {
        on = false
        away = false
    }
}
