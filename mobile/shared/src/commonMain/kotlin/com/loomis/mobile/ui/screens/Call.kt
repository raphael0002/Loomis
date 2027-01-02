package com.loomis.mobile.ui.screens

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Calling
import com.loomis.mobile.core.OutputKind
import com.loomis.mobile.core.OwnCall
import com.loomis.mobile.core.Ringer
import com.loomis.mobile.core.Ringing
import com.loomis.mobile.core.Stage
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.RingWent
import com.loomis.mobile.ui.model.Rings
import com.loomis.mobile.ui.model.Seat
import com.loomis.mobile.ui.model.Show
import com.loomis.mobile.ui.model.VoiceData
import com.loomis.mobile.ui.parts.Avatar
import com.loomis.mobile.ui.parts.ClockText
import com.loomis.mobile.ui.parts.Film
import com.loomis.mobile.ui.parts.GridSign
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.OneLine
import com.loomis.mobile.ui.parts.Phone
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Reel
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SignGrid
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.WideButton
import com.loomis.mobile.ui.parts.callClock
import com.loomis.mobile.ui.parts.elapsedSeconds
import com.loomis.mobile.ui.parts.endOf
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.floats
import com.loomis.mobile.ui.parts.nowMs
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.parts.pulses
import com.loomis.mobile.ui.parts.round
import com.loomis.mobile.ui.theme.BadgeRed
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.EndedGray
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Night
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.SwipeGreen
import com.loomis.mobile.ui.theme.type
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal val LocalCalling = staticCompositionLocalOf<Calling> { error("no Calling") }

/** Asks for the microphone where that is still open, and goes on whatever the answer is: one can also only listen. */
internal fun Phone.speak(calling: Calling, then: () -> Unit) = if (calling.sound.allowed) then() else microphone { then() }

/** What stands under the name of a call. */
@Composable
private fun OwnCall.state(): String = when {
    held -> "Paused by a phone call"
    stage == Stage.Joining -> "Joining…"
    stage == Stage.Reconnecting -> "Reconnecting…"
    stage == Stage.Over -> "The call ended"
    else -> "In the call"
}

/** What somebody hears of a seat instead of seeing its signs. */
private fun Seat.label(silenced: Boolean, weak: Boolean): String = listOfNotNull(
    if (me) "${person.name}, you" else person.name,
    soundOffBy?.let { "sound off by $it" } ?: "sound off".takeIf { soundOff },
    mutedBy?.let { "muted by $it" } ?: "muted".takeIf { muted },
    "muted for you".takeIf { silenced },
    "bad connection".takeIf { weak },
    "camera on".takeIf { shows.camera },
    "shares a screen".takeIf { shows.screen },
).joinToString()

/** The call this phone is in. */
@Composable
internal fun CallPage() {
    val go = LocalGo.current
    val calling = LocalCalling.current
    val loomis = LocalActions.current.loomis
    val own by calling.own.collectAsStateWithLifecycle()
    // Shown until the page has gone.
    var shown by remember { mutableStateOf(own) }
    LaunchedEffect(own) { if (own != null) shown = own else go.leaveCall() }
    val call = shown ?: return
    val voices by loomis.openVoices.collectAsStateWithLifecycle()
    val calls by loomis.calls.collectAsStateWithLifecycle()
    val voice = voices[call.channel]
    val rung = calls?.going.orEmpty().filter { ring -> ring.channel == call.channel && voice?.seats?.none { it.person.id == ring.person.id } != false }
    val phone = LocalPhone.current
    DisposableEffect(phone) {
        phone.lightBars(true)
        onDispose { phone.lightBars(false) }
    }
    Night { Column(Modifier.fillMaxSize().background(LoomisTheme.colors.ground).statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp).heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
            IconAction(Icons.Down, "Back to Loomis", go::leaveCall, size = 26.dp)
            Column(Modifier.weight(1f).padding(horizontal = 4.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(call.name, Modifier.semantics { heading() }, style = type(16.5f, Strong, -0.015f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (call.stage == Stage.In && !call.held && call.sinceMs != null) {
                    ClockText(elapsedSeconds(call.sinceMs), type(13.5f, Medium, figures = true), color = LoomisTheme.colors.quiet, words = ::callClock)
                } else {
                    Quiet(call.state(), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, 13.5f)
                }
            }
            IconAction(Icons.Chat, "Open the chat", { go.chat(call.channel) })
        }
        if (call.stage == Stage.Over) return@Column Ended(call)
        if (!voice?.about.isNullOrEmpty()) Quiet(voice.about, Modifier.padding(start = 20.dp, end = 20.dp, bottom = 8.dp), 14f)
        Asides(call, voice)
        Room(call, voice, rung, Modifier.weight(1f))
        Talking(call, voice)
        Controls(call, voice)
    } }
}

/** "Rohan is talking". */
internal fun talkingText(who: List<String>): String = when (who.size) {
    0 -> ""
    1 -> "${who[0]} is talking"
    else -> "${who.dropLast(1).joinToString()} and ${who.last()} are talking"
}

/** Who is heard right now. Its line stays, so that nothing jumps when somebody stops. */
@Composable
private fun Talking(call: OwnCall, voice: VoiceData?) {
    val talking by LocalCalling.current.talking.collectAsStateWithLifecycle()
    val who = voice?.seats.orEmpty().filter { !it.me && !it.muted && (talking[it.person.id] ?: 0) > 0 }.map { it.person.first }
    // A screen reader hears them already.
    Text(
        talkingText(if (call.stage == Stage.In) who else emptyList()),
        Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 6.dp).clearAndSetSemantics { },
        LoomisTheme.colors.quiet,
        style = type(13.5f),
        textAlign = TextAlign.Center,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
    )
}

/** Why it is over, and the way back in where there is one. */
@Composable
private fun ColumnScope.Ended(call: OwnCall) {
    val calling = LocalCalling.current
    val phone = LocalPhone.current
    Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 32.dp), Arrangement.spacedBy(18.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        HangUp(Modifier.size(34.dp), LoomisTheme.colors.quiet)
        Text(call.why?.text.orEmpty(), Modifier.semantics { liveRegion = LiveRegionMode.Polite }, style = type(17f, Medium, line = 1.45f), textAlign = TextAlign.Center)
    }
    Column(Modifier.padding(start = 20.dp, end = 20.dp, bottom = 20.dp), Arrangement.spacedBy(10.dp)) {
        if (call.why?.passes == true) MainButton("Join again", { phone.speak(calling) { calling.join(call.channel, call.name, call.direct) } })
        WideButton("Close", calling::close)
    }
}

@Composable
internal fun HangUp(modifier: Modifier, tint: Color) = Icon(Icons.Phone, null, modifier.rotate(135f), tint = tint)

/** What needs the person, one line each. */
@Composable
private fun Asides(call: OwnCall, voice: VoiceData?) {
    val calling = LocalCalling.current
    val phone = LocalPhone.current
    // The permission is read again when the answer changed the call.
    var asked by remember { mutableStateOf(0) }
    val refused = remember(call, asked) { !calling.sound.allowed }
    if (call.held) Aside("A phone call goes on. Nobody hears you here until it is over.", "Return", calling.sound::back)
    if (call.alone) Aside("Still there? Nobody else is in the call.", "Stay", calling::stay)
    if (voice?.maySpeak == false) {
        Aside("You can only listen here.")
    } else if (refused) {
        Aside("Loomis may not use the microphone, so nobody hears you.", "Allow") {
            phone.microphone(insist = true) { yes ->
                asked++
                if (yes) calling.mute(false)
            }
        }
    }
}

@Composable
private fun Aside(text: String, act: String? = null, onAct: () -> Unit = {}) {
    val warn = LoomisTheme.colors.warn
    Row(
        Modifier.padding(start = 14.dp, end = 14.dp, bottom = 8.dp).fillMaxWidth().background(warn.fill, Corners.Control).heightIn(min = 52.dp).padding(start = 16.dp, end = if (act == null) 16.dp else 4.dp)
            .semantics { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text, Modifier.weight(1f).padding(vertical = 8.dp), warn.text, style = type(14f, Medium))
        if (act != null) TextAction(act, onAct, color = warn.text, size = 15f)
    }
}

/** Shared screens first, then everybody in one or two columns, or one person large after a double tap. */
@Composable
private fun Room(call: OwnCall, voice: VoiceData?, rung: List<Rings>, modifier: Modifier) {
    val seats = voice?.seats.orEmpty()
    var large by remember { mutableStateOf<String?>(null) }
    val one = seats.find { it.person.id == large }
    // This phone knows of its own screen before the server says so.
    val screens = seats.filter { if (it.me) call.shows.screen else it.shows.screen }
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val full = maxHeight
        val screen = minOf((maxWidth - 24.dp) * 9 / 16, full * 0.6f)
        val line = 82.dp * LocalDensity.current.fontScale.coerceAtLeast(1f)
        val room = full - screens.fold(0.dp) { sum, seat -> sum + GAP + if (seat.person.id in call.watches) screen else line }
        val count = if (one != null) 1 else seats.size + rung.size
        val columns = if (maxWidth > 600.dp) minOf(count, 4) else if (count <= 2) 1 else 2
        val rows = if (count == 0) 1 else (count + columns - 1) / columns
        val least = 132.dp * LocalDensity.current.fontScale.coerceIn(1f, 1.5f)
        // What is left over beside a last row that is not full.
        val wide = if (columns == 0) maxWidth else (maxWidth - 24.dp - GAP * (columns - 1)) / columns
        val tall = ((room - GAP * (rows + 1)) / rows).coerceIn(least, maxOf(least, if (one != null) room - GAP * 2 else wide * 1.35f))
        val tiles: List<@Composable RowScope.() -> Unit> = if (one != null) {
            listOf { SeatTile(one, tall, wide, true) { large = null } }
        } else {
            seats.map<Seat, @Composable RowScope.() -> Unit> { seat -> { key(seat.person.id) { SeatTile(seat, tall, wide, false) { large = seat.person.id } } } } +
                rung.map<Rings, @Composable RowScope.() -> Unit> { ring -> { key(ring.person.id) { RungTile(ring, tall, wide, voice?.direct == true) } } }
        }
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).heightIn(min = full).padding(horizontal = 12.dp, vertical = GAP),
            Arrangement.spacedBy(GAP, Alignment.CenterVertically),
        ) {
            screens.forEach { seat -> key(seat.person.id) { ScreenTile(seat, seat.person.id in call.watches, screen) } }
            tiles.chunked(columns.coerceAtLeast(1)).forEach { row ->
                Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(GAP, Alignment.CenterHorizontally)) { row.forEach { it() } }
            }
        }
    }
}

private val GAP = 10.dp

/** Someone in the call, on their own colour. */
@Composable
private fun SeatTile(seat: Seat, tall: Dp, wide: Dp, large: Boolean, onLarge: () -> Unit) {
    val go = LocalGo.current
    val calling = LocalCalling.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    val talking by calling.talking.collectAsStateWithLifecycle()
    val weak by calling.weak.collectAsStateWithLifecycle()
    val own by calling.own.collectAsStateWithLifecycle()
    val user = seat.person.id
    val level = if (seat.muted) 0 else talking[user] ?: 0
    val still = LocalReducedMotion.current
    val ring by animateDpAsState(if (level == 0) 0.dp else (2 + level).dp, tween(if (still) 0 else 150))
    val edge by animateColorAsState(if (level == 0) colors.ok.mark.copy(alpha = 0f) else colors.ok.mark, tween(150))
    // Read again with every change to the call, as it is no state of its own.
    val silenced = remember(own, user) { calling.choices.silenced(user) }
    val label = seat.label(silenced, user in weak)
    val size = if (large) "Show everybody" else "Show large"
    val resize = {
        haptics.tick()
        onLarge()
    }
    val open = { if (!seat.me) go.open(Over.Someone(user, own?.channel)) }
    val films by calling.films.collectAsStateWithLifecycle()
    // What only this person sees is not among the others yet.
    val film = films[Reel(user, Show.Camera)]?.takeIf { !seat.me || own?.shows?.camera == true }
    val turn = {
        haptics.tick()
        calling.look(own?.front == false)?.let(actions::refuse)
        Unit
    }
    Tile(
        tall, wide,
        Modifier.border(ring, edge, Corners.Bar)
            .combinedClickable(onClickLabel = if (seat.me) null else "What you can do", onDoubleClick = resize, onLongClick = open, onClick = open)
            .clearAndSetSemantics {
                contentDescription = label
                customActions = listOfNotNull(
                    CustomAccessibilityAction(size) { resize(); true },
                    CustomAccessibilityAction("Use the other camera") { turn(); true }.takeIf { seat.me && film != null },
                )
            },
        film,
        large,
    ) {
        if (seat.me && film != null) FilmAction(Icons.CameraTurn, "Use the other camera", Modifier.align(Alignment.End).padding(end = 4.dp), turn) else Spacer(Modifier.height(SIGNS))
        if (film == null) Avatar(seat.person, size = picture(tall), signed = false)
        Row(
            Modifier.align(Alignment.Start).padding(horizontal = 10.dp).background(Color.Black.copy(alpha = 0.5f), round(9)).padding(horizontal = 8.dp, vertical = 4.dp),
            Arrangement.spacedBy(5.dp),
            Alignment.CenterVertically,
        ) {
            if (seat.muted) TileSign(Icons.MicOff, colors.bad.text)
            if (seat.soundOff || silenced) TileSign(Icons.SoundOff, colors.bad.text)
            if (user in weak) TileSign(Icons.Warning, colors.warn.text)
            Text(if (seat.me) "You" else seat.person.first, Modifier.weight(1f, fill = false), Color.White, style = type(13f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
    }
}

private val SIGNS = 30.dp

@Composable
private fun TileSign(icon: ImageVector, tint: Color) = Icon(icon, null, Modifier.size(15.dp), tint = tint)

private fun picture(tall: Dp): Dp = (tall * 0.4f).coerceIn(48.dp, 124.dp)

@Composable
private fun Tile(tall: Dp, wide: Dp, modifier: Modifier, film: Film? = null, whole: Boolean = false, content: @Composable ColumnScope.() -> Unit) =
    Box(Modifier.width(wide).clip(Corners.Bar).background(if (film != null && whole) Color.Black else LoomisTheme.colors.card).then(modifier)) {
        film?.Picture(whole, Modifier.matchParentSize())
        Column(Modifier.fillMaxWidth().heightIn(min = tall).padding(vertical = 10.dp), Arrangement.SpaceBetween, Alignment.CenterHorizontally, content)
    }

/** How it goes with someone who was rung: "Ringing…", "Declined: In a meeting". */
@Composable
internal fun Rings.state(): String = when (went) {
    RingWent.Rings -> if (inCall) "In another call" else "Ringing…"
    RingWent.Accepted -> "Joining…"
    RingWent.Declined -> if (said.isEmpty()) "Declined" else "Declined: $said"
    RingWent.Quiet -> if (quietUntil == null) "Do not disturb" else "Do not disturb until ${endOf(quietUntil, LocalHere.current)}"
    RingWent.NoAnswer -> "No answer"
}

/** Someone who was asked to come. */
@Composable
private fun RungTile(ring: Rings, tall: Dp, wide: Dp, direct: Boolean) {
    val go = LocalGo.current
    val calling = LocalCalling.current
    val actions = LocalActions.current
    val scope = rememberCoroutineScope()
    val waits = ring.went == RingWent.Rings || ring.went == RingWent.Accepted
    // Rung too often, they are left alone for a while.
    var late by remember(ring.againMs) { mutableStateOf(ring.againMs == null || ring.againMs <= nowMs()) }
    LaunchedEffect(ring.againMs) {
        if (ring.againMs != null) delay(ring.againMs - nowMs())
        late = true
    }
    Tile(tall, wide, Modifier) {
        Spacer(Modifier.height(4.dp))
        Avatar(ring.person, if (waits) Modifier.pulses(ring.went == RingWent.Rings) else Modifier.alpha(0.6f), picture(tall), signed = false)
        Column(Modifier.padding(horizontal = 10.dp).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite }, horizontalAlignment = Alignment.CenterHorizontally) {
            Text(ring.person.first, style = type(15f, Medium), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(ring.state(), color = LoomisTheme.colors.quiet, style = type(13f), textAlign = TextAlign.Center)
        }
        when {
            ring.went == RingWent.Rings -> TextAction("Stop", { actions.send(Call.StopRing(ring.channel, ring.person.id)) })
            ring.went == RingWent.Accepted -> Unit
            else -> {
                FlowRow(horizontalArrangement = Arrangement.Center) {
                    if (late) TextAction("Ring again", { scope.launch { calling.ring(ring.channel, ring.person.id) } })
                    if (direct) TextAction("Message", { go.chat(ring.channel) }) else TextAction("Close", { actions.send(Call.CloseRing(ring.channel, ring.person.id)) }, color = LoomisTheme.colors.quiet)
                }
            }
        }
    }
}

/** Turns the own microphone on or off, and asks for it where that is still open. */
@Composable
internal fun micTurn(call: OwnCall): () -> Unit {
    val calling = LocalCalling.current
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val haptics = LocalHaptics.current
    val turn = { calling.mute(!call.muted)?.let(actions::refuse) ?: haptics.toggle(call.muted) }
    return { if (call.muted) phone.speak(calling, turn) else turn() }
}

/** Where the thumb is: microphone, camera, sound, the rest, and leave. */
@Composable
private fun Controls(call: OwnCall, voice: VoiceData?) {
    val go = LocalGo.current
    val calling = LocalCalling.current
    val haptics = LocalHaptics.current
    val output by calling.sound.output.collectAsStateWithLifecycle()
    var more by rememberSaveable { mutableStateOf(false) }
    val off = call.muted || voice?.maySpeak == false
    val deaf = call.soundOff || voice?.me?.soundOffBy != null
    val (sound, where) = when {
        deaf -> Icons.SoundOff to "Sound off"
        output?.kind == OutputKind.Earpiece -> Icons.Phone to "Earpiece"
        output?.kind == OutputKind.Bluetooth || output?.kind == OutputKind.Headset -> Icons.Headphones to "Headset"
        else -> Icons.Sound to "Speaker"
    }
    Row(Modifier.fillMaxWidth().padding(start = 10.dp, end = 10.dp, top = 6.dp, bottom = 18.dp), Arrangement.spacedBy(4.dp, Alignment.CenterHorizontally)) {
        Control(if (off) Icons.MicOff else Icons.Mic, if (off) "Muted" else "Mute", if (off) "Turn the microphone on" else "Mute", lit = off, onClick = micTurn(call))
        if (voice?.mayShow == true) {
            val seen = Show.Camera in call.shows
            Control(if (seen) Icons.Camera else Icons.CameraOff, "Camera", if (seen) "Turn the camera off" else "Turn the camera on", lit = seen, onClick = cameraTurn(call))
        }
        Control(sound, where, "Sound: $where. Change", lit = deaf) { go.open(Over.Outputs) }
        Control(Icons.More, "More", "More for this call", lit = Show.Screen in call.shows) { more = true }
        Control(Icons.Phone, "Leave", "Leave the call", fill = BadgeRed, turn = 135f) {
            haptics.reject()
            calling.leave()
        }
    }
    if (more) MoreSheet(call, voice) { more = false }
}

/** What is not needed all the time in a call. */
@Composable
private fun MoreSheet(call: OwnCall, voice: VoiceData?, onClosed: () -> Unit) {
    val go = LocalGo.current
    val calling = LocalCalling.current
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val haptics = LocalHaptics.current
    Sheet("Call options", onClosed) { close ->
        val sign = { icon: ImageVector, name: String, lit: Boolean, act: () -> Unit -> GridSign(icon, name, lit = lit) { close(); act() } }
        val shares = Show.Screen in call.shows
        val share = sign(Icons.Screen, if (shares) "Stop sharing" else "Share screen", shares) {
            if (shares) {
                haptics.toggle(false)
                calling.hide(Show.Screen)
            } else {
                phone.screen { yes -> if (yes) calling.start(Show.Screen, actions::refuse) }
            }
        }
        val turn = sign(Icons.CameraTurn, "Flip camera", false) { calling.look(!call.front)?.let(actions::refuse) }
        SignGrid(
            listOfNotNull(
                share.takeIf { voice?.mayShow == true },
                turn.takeIf { Show.Camera in call.shows },
                sign(Icons.Chat, "Chat", false) { go.chat(call.channel) },
                sign(Icons.Invite, "Invite", false) { go.open(Over.Invite(call.channel)) }.takeIf { voice?.invite?.isNotEmpty() == true },
            ),
            Modifier.padding(horizontal = 16.dp).padding(bottom = 12.dp),
        )
    }
}

@Composable
private fun RowScope.Control(
    icon: ImageVector,
    text: String,
    says: String,
    lit: Boolean = false,
    fill: Color = if (lit) Color.White else Color.White.copy(alpha = 0.13f),
    turn: Float = 0f,
    onClick: () -> Unit,
) = Column(
    Modifier.weight(1f, fill = false).widthIn(min = 64.dp, max = 96.dp).press(onClick, Corners.Card).semantics { contentDescription = says },
    Arrangement.spacedBy(7.dp),
    Alignment.CenterHorizontally,
) {
    Box(Modifier.size(56.dp).background(fill, Corners.Column), Alignment.Center) { Icon(icon, null, Modifier.size(24.dp).rotate(turn), tint = if (lit) LoomisTheme.colors.ground else Color.White) }
    OneLine(text, Modifier.clearAndSetSemantics { }, type(12.5f, Medium).copy(textAlign = TextAlign.Center), Color.White)
}

/** The call, over every other page. */
@Composable
internal fun CallBar(call: OwnCall?) {
    val go = LocalGo.current
    val calling = LocalCalling.current
    val phone = LocalPhone.current
    // Shown until it has slid away.
    var last by remember { mutableStateOf(call) }
    if (call != null) last = call
    if (call != null) {
        DisposableEffect(phone) {
            phone.lightBars(true)
            onDispose { phone.lightBars(false) }
        }
    }
    val still = LocalReducedMotion.current
    AnimatedVisibility(
        call != null,
        enter = if (still) fadeIn(tween(150)) else expandVertically(tween(200)) + fadeIn(tween(200)),
        exit = if (still) fadeOut(tween(150)) else shrinkVertically(tween(180)) + fadeOut(tween(180)),
    ) {
        val shown = last ?: return@AnimatedVisibility
        Row(Modifier.fillMaxWidth().background(if (shown.stage == Stage.Over) EndedGray else SwipeGreen).statusBarsPadding(), verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier.weight(1f).press(go::call, label = "Open the call").heightIn(min = 48.dp).padding(start = 20.dp, end = 8.dp),
                Arrangement.spacedBy(10.dp),
                Alignment.CenterVertically,
            ) {
                Icon(Icons.Phone, null, Modifier.size(17.dp).then(if (shown.stage == Stage.In) Modifier else Modifier.pulses(shown.stage != Stage.Over)), tint = Color.White)
                Text(shown.name, Modifier.weight(1f, fill = false), Color.White, style = type(14.5f, Strong), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (shown.stage == Stage.In && !shown.held && shown.sinceMs != null) {
                    ClockText(elapsedSeconds(shown.sinceMs), type(14.5f, Medium, figures = true), color = Color.White, words = ::callClock)
                } else {
                    Text(shown.state(), color = Color.White, style = type(14f), maxLines = 1)
                }
            }
            if (shown.stage == Stage.Over) {
                TextAction("Close", calling::close, color = Color.White)
            } else {
                IconAction(if (shown.muted) Icons.MicOff else Icons.Mic, if (shown.muted) "Turn the microphone on" else "Mute", micTurn(shown), Modifier.padding(end = 6.dp), 21.dp, Color.White)
            }
        }
    }
}

/** Who calls, over the page that is open. */
@Composable
internal fun IncomingCards(ringer: Ringer, modifier: Modifier) {
    val rings by ringer.rings.collectAsStateWithLifecycle()
    val calls by LocalActions.current.loomis.calls.collectAsStateWithLifecycle()
    Column(modifier.padding(horizontal = 12.dp).widthIn(max = 480.dp), Arrangement.spacedBy(10.dp)) {
        rings.take(CARDS).forEach { ring -> key(ring.place) { Incoming(ring, ringer, calls?.answers.orEmpty()) } }
    }
}

private const val CARDS = 3

@Composable
private fun Incoming(ring: Ringing, ringer: Ringer, answers: List<String>) {
    val session = LocalSession.current
    val haptics = LocalHaptics.current
    val loomis = LocalActions.current.loomis
    val voices by loomis.chats.collectAsStateWithLifecycle()
    val colors = LoomisTheme.colors
    val about = ringer.about(ring)
    val into = about?.name?.takeIf { it != about.by.name } ?: ring.into
    val people = voices?.chats?.find { it.id == ring.channel }?.inCall?.size ?: 0
    val place = when {
        ring.soft -> "Accepting leaves your other call"
        ring.workspace != session.workspace -> session.workspaces.find { it.id == ring.workspace }?.name ?: "In another workspace"
        into == null -> "Direct call"
        people == 0 -> "Nobody else is there yet"
        people == 1 -> "1 person is there"
        else -> "$people people are there"
    }
    var short by remember { mutableStateOf(false) }
    val more = answers.isNotEmpty() && ring.workspace == session.workspace
    Column(
        Modifier.fillMaxWidth().floats(Corners.Card).background(colors.card, Corners.Card).border(1.dp, colors.line, Corners.Card)
            .padding(start = 16.dp, end = 16.dp, top = 16.dp, bottom = if (more && !short) 4.dp else 16.dp),
        Arrangement.spacedBy(4.dp),
    ) {
        Row(Modifier.padding(bottom = 10.dp).semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Assertive }, Arrangement.spacedBy(13.dp), Alignment.CenterVertically) {
            Avatar(about?.by ?: Person(ring.user, ring.by, 0), size = 48.dp, signed = false)
            Column(Modifier.weight(1f)) {
                Text(ring.by, style = type(17f, Strong, -0.015f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(if (into == null) "is calling you" else "invites you to $into", style = type(14.5f), maxLines = 2, overflow = TextOverflow.Ellipsis)
                Quiet(place, size = 13f)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Answer("Decline", BadgeRed, 135f, Modifier.weight(1f)) {
                haptics.reject()
                ringer.declineNow(ring)
            }
            Answer("Accept", SwipeGreen, 0f, Modifier.weight(1f)) {
                haptics.confirm()
                ringer.answer(ring)
            }
        }
        if (more) {
            if (!short) {
                TextAction("Decline with a short answer", { short = true }, Modifier.align(Alignment.CenterHorizontally), colors.text2)
            } else {
                Column(Modifier.padding(top = 10.dp), Arrangement.spacedBy(8.dp)) {
                    answers.forEach { said ->
                        WideButton(said, {
                            haptics.reject()
                            ringer.declineNow(ring, said)
                        })
                    }
                }
            }
        }
    }
}

/** Green or red, and never by that alone. */
@Composable
internal fun Answer(text: String, fill: Color, turn: Float, modifier: Modifier = Modifier, onClick: () -> Unit) = Row(
    modifier.press(onClick, CircleShape).background(fill, CircleShape).heightIn(min = 52.dp).padding(horizontal = 12.dp),
    Arrangement.spacedBy(9.dp, Alignment.CenterHorizontally),
    Alignment.CenterVertically,
) {
    Icon(Icons.Phone, null, Modifier.size(19.dp).rotate(turn), tint = Color.White)
    OneLine(text, style = type(16f, Strong), color = Color.White)
}
