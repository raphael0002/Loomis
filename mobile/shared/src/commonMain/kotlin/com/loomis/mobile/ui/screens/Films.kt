package com.loomis.mobile.ui.screens

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.VectorConverter
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.round
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.loomis.mobile.core.OwnCall
import com.loomis.mobile.ui.model.Seat
import com.loomis.mobile.ui.model.Show
import com.loomis.mobile.ui.model.VoiceData
import com.loomis.mobile.ui.parts.Form
import com.loomis.mobile.ui.parts.IconAction
import com.loomis.mobile.ui.parts.Icons
import com.loomis.mobile.ui.parts.LocalActions
import com.loomis.mobile.ui.parts.LocalPhone
import com.loomis.mobile.ui.parts.LocalPrefs
import com.loomis.mobile.ui.parts.MainButton
import com.loomis.mobile.ui.parts.Quiet
import com.loomis.mobile.ui.parts.Reel
import com.loomis.mobile.ui.parts.Sheet
import com.loomis.mobile.ui.parts.SmallButton
import com.loomis.mobile.ui.parts.TextAction
import com.loomis.mobile.ui.parts.Tick
import com.loomis.mobile.ui.parts.first
import com.loomis.mobile.ui.parts.floats
import com.loomis.mobile.ui.parts.press
import com.loomis.mobile.ui.theme.BadgeRed
import com.loomis.mobile.ui.theme.Corners
import com.loomis.mobile.ui.theme.LocalHaptics
import com.loomis.mobile.ui.theme.LocalReducedMotion
import com.loomis.mobile.ui.theme.LoomisTheme
import com.loomis.mobile.ui.theme.Medium
import com.loomis.mobile.ui.theme.Strong
import com.loomis.mobile.ui.theme.type
import kotlin.math.abs
import kotlinx.coroutines.launch

/** What words and buttons on a picture stand on, so that they can be read on any. */
internal val OnFilm = Color(0xB3000000)

/** Turns the own camera off, or shows first what it sees unless the person wished to skip that. */
@Composable
internal fun cameraTurn(call: OwnCall): () -> Unit {
    val go = LocalGo.current
    val calling = LocalCalling.current
    val actions = LocalActions.current
    val phone = LocalPhone.current
    val haptics = LocalHaptics.current
    val prefs = LocalPrefs.current
    val me = LocalSession.current.me.id
    fun on() {
        calling.look()?.let { return actions.refuse(it) }
        if (!prefs.turnsCameraOn(me)) return go.open(Over.Camera)
        haptics.toggle(true)
        calling.start(Show.Camera, actions::refuse)
    }
    return {
        if (Show.Camera in call.shows) {
            calling.hide(Show.Camera)
            haptics.toggle(false)
        } else {
            phone.camera { yes -> if (yes) on() }
        }
    }
}

/** What the camera sees, before anyone else does. */
@Composable
internal fun CameraSheet(onClosed: () -> Unit) {
    val calling = LocalCalling.current
    val actions = LocalActions.current
    val haptics = LocalHaptics.current
    val prefs = LocalPrefs.current
    val me = LocalSession.current.me.id
    var always by rememberSaveable { mutableStateOf(false) }
    val films by calling.films.collectAsStateWithLifecycle()
    val own by calling.own.collectAsStateWithLifecycle()
    DisposableEffect(calling) {
        onDispose { if (calling.own.value?.looks == true) calling.hide(Show.Camera) }
    }
    Sheet("Your camera", onClosed) { close ->
        // The call ended, or the camera went to another app.
        val over = own?.let { !it.looks && Show.Camera !in it.shows } != false
        LaunchedEffect(over) { if (over) close() }
        Form({
            MainButton("Turn on the camera", {
                haptics.confirm()
                if (always) prefs.turnCameraOn(me, atOnce = true)
                calling.start(Show.Camera, actions::refuse)
                close()
            })
        }) {
            Box(Modifier.fillMaxWidth().height(320.dp).clip(Corners.Card).background(LoomisTheme.colors.soft)) {
                films[Reel(me, Show.Camera)]?.Picture(whole = false, Modifier.fillMaxSize())
                FilmAction(Icons.CameraTurn, "Use the other camera", Modifier.align(Alignment.BottomEnd).padding(6.dp)) {
                    haptics.tick()
                    calling.look(own?.front == false)?.let(actions::refuse)
                }
            }
            Quiet("Only you see this until you turn it on.", size = 14.5f)
            Row(
                Modifier.fillMaxWidth().press({
                    always = !always
                    haptics.toggle(always)
                }, Corners.Control, role = Role.Checkbox).semantics { toggleableState = ToggleableState(always) }.heightIn(min = 48.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                Tick(always)
                Text("Always turn on my camera without asking", Modifier.weight(1f), style = type(15f, Medium))
            }
        }
    }
}

/** A button on a picture. */
@Composable
internal fun FilmAction(icon: ImageVector, label: String, modifier: Modifier = Modifier, onClick: () -> Unit) =
    Box(modifier.press(onClick, CircleShape).semantics { contentDescription = label }.size(48.dp), Alignment.Center) {
        Box(Modifier.size(38.dp).background(OnFilm, CircleShape), Alignment.Center) { Icon(icon, null, Modifier.size(20.dp), tint = Color.White) }
    }

/** A name on a picture. */
@Composable
internal fun FilmName(text: String, modifier: Modifier = Modifier) = Text(
    text,
    modifier.background(OnFilm, CircleShape).padding(horizontal = 10.dp, vertical = 4.dp),
    Color.White,
    style = type(13.5f, Medium),
    maxLines = 1,
    overflow = TextOverflow.Ellipsis,
)

/** Someone's shared screen among the people: first the offer to watch it, then the screen, [tall] at most. */
@Composable
internal fun ScreenTile(seat: Seat, watched: Boolean, tall: Dp) {
    val calling = LocalCalling.current
    val haptics = LocalHaptics.current
    val name = seat.person.first
    when {
        seat.me -> ScreenRow("You share your screen", "Everyone in the call sees it", live = false, "Stop sharing") {
            haptics.toggle(false)
            calling.hide(Show.Screen)
        }
        !watched -> ScreenRow("$name shares a screen", "The call goes on while you watch", live = true, "Watch") {
            haptics.confirm()
            calling.watch(seat.person.id, true)
        }
        else -> Watched(seat, tall)
    }
}

@Composable
private fun ScreenRow(title: String, about: String, live: Boolean, act: String, onAct: () -> Unit) {
    val colors = LoomisTheme.colors
    Row(
        Modifier.fillMaxWidth().background(colors.soft, Corners.Card).heightIn(min = 72.dp).padding(horizontal = 14.dp, vertical = 10.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Icon(Icons.Screen, null, Modifier.size(24.dp), tint = colors.text2)
        Column(Modifier.weight(1f)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f, fill = false), style = type(15f, Medium), maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (live) Text("LIVE", Modifier.background(BadgeRed, CircleShape).padding(horizontal = 7.dp, vertical = 1.dp), Color.White, style = type(11f, Strong))
            }
            Quiet(about, size = 13f)
        }
        SmallButton(act, onAct)
    }
}

@Composable
private fun Watched(seat: Seat, tall: Dp) {
    val go = LocalGo.current
    val calling = LocalCalling.current
    val own by calling.own.collectAsStateWithLifecycle()
    val sounding by calling.sounding.collectAsStateWithLifecycle()
    val films by calling.films.collectAsStateWithLifecycle()
    val user = seat.person.id
    Box(Modifier.fillMaxWidth().height(tall).clip(Corners.Card).background(Color.Black).press({ go.watch(user) }, Corners.Card, label = "Show it on the whole phone")) {
        // The first picture covers it.
        OnItsWay()
        films[Reel(user, Show.Screen)]?.Picture(whole = true, Modifier.fillMaxSize())
        FilmName("${seat.person.first}’s screen", Modifier.align(Alignment.BottomStart).padding(10.dp))
        Row(Modifier.align(Alignment.TopEnd).padding(4.dp)) {
            if (user in sounding) {
                val off = own?.hushed?.contains(user) == true
                FilmAction(if (off) Icons.SoundOff else Icons.Sound, if (off) "Turn its sound on" else "Turn its sound off") { calling.hush(user, !off) }
            }
            FilmAction(Icons.Expand, "Show it on the whole phone") { go.watch(user) }
            FilmAction(Icons.Close, "Stop watching") { calling.watch(user, false) }
        }
    }
}

@Composable
internal fun BoxScope.OnItsWay() = Text("Getting the picture…", Modifier.align(Alignment.Center).clearAndSetSemantics { }, Color.White, style = type(14.5f, Medium))

/** Someone's shared screen on the whole phone, to be made larger with two fingers. */
@Composable
internal fun WatchPage(user: String) {
    val go = LocalGo.current
    val calling = LocalCalling.current
    val phone = LocalPhone.current
    val films by calling.films.collectAsStateWithLifecycle()
    val own by calling.own.collectAsStateWithLifecycle()
    val sounding by calling.sounding.collectAsStateWithLifecycle()
    val voices by LocalActions.current.loomis.openVoices.collectAsStateWithLifecycle()
    val watched = own?.watches?.contains(user) == true
    LaunchedEffect(watched) { if (!watched) go.leaveWatch() }
    DisposableEffect(phone) {
        phone.lightBars(true)
        onDispose { phone.lightBars(false) }
    }
    var names by rememberSaveable { mutableStateOf(true) }
    val name = voices[own?.channel]?.seats?.find { it.person.id == user }?.person?.first.orEmpty()
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        val film = films[Reel(user, Show.Screen)]
        Zoomed({ names = !names }, "$name’s screen") { modifier -> if (film == null) OnItsWay() else film.Picture(whole = true, modifier) }
        if (names) {
            Row(Modifier.fillMaxWidth().background(OnFilm).windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)).padding(horizontal = 8.dp).heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
                IconAction(Icons.Back, "Back to the call", go::leaveWatch, tint = Color.White)
                Text("$name’s screen", Modifier.weight(1f).padding(horizontal = 4.dp).semantics { heading() }, Color.White, style = type(17f, Strong), maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (user in sounding) {
                    val off = own?.hushed?.contains(user) == true
                    IconAction(if (off) Icons.SoundOff else Icons.Sound, if (off) "Turn its sound on" else "Turn its sound off", { calling.hush(user, !off) }, tint = Color.White)
                }
                TextAction("Stop watching", { calling.watch(user, false) }, color = Color.White, size = 15f)
            }
        }
    }
}

@Composable
internal fun Zoomed(onTap: () -> Unit, says: String, picture: @Composable BoxScope.(Modifier) -> Unit) {
    var zoom by remember { mutableFloatStateOf(1f) }
    var shift by remember { mutableStateOf(Offset.Zero) }
    BoxWithConstraints(
        Modifier.fillMaxSize().clipToBounds().semantics { contentDescription = says }
            .pointerInput(Unit) {
                fingers({ zoom > 1f }) { at, pan, by ->
                    val next = (zoom * by).coerceIn(1f, MOST)
                    // What is between the fingers stays there.
                    val from = at - Offset(size.width / 2f, size.height / 2f)
                    shift = within(from - (from - shift) * (next / zoom) + pan, next, size)
                    zoom = next
                }
            }
            .pointerInput(Unit) {
                detectTapGestures(
                    onDoubleTap = { at ->
                        val next = if (zoom > 1f) 1f else TWICE
                        val from = at - Offset(size.width / 2f, size.height / 2f)
                        shift = within(from * (1 - next), next, size)
                        zoom = next
                    },
                    onTap = { onTap() },
                )
            },
        Alignment.Center,
    ) {
        // The phone was turned.
        LaunchedEffect(constraints) { shift = within(shift, zoom, IntSize(constraints.maxWidth, constraints.maxHeight)) }
        // Drawn as fine as it was sent, so that small words can be read once they are larger.
        val fine = (SENT / constraints.maxWidth).coerceIn(1f, 2f)
        picture(
            Modifier.requiredSize(maxWidth * fine, maxHeight * fine).graphicsLayer {
                scaleX = zoom / fine
                scaleY = zoom / fine
                translationX = shift.x
                translationY = shift.y
            },
        )
    }
}

/** Follows two fingers, and one while the picture is [large]: else that one turns the pages it lies on. */
private suspend fun PointerInputScope.fingers(large: () -> Boolean, onMove: (at: Offset, pan: Offset, by: Float) -> Unit) = awaitEachGesture {
    awaitFirstDown(requireUnconsumed = false)
    var way = 0f
    do {
        val event = awaitPointerEvent()
        val ours = event.changes.count { it.pressed } > 1 || large()
        if (ours && event.changes.none { it.isConsumed }) {
            val pan = event.calculatePan()
            val by = event.calculateZoom()
            way += pan.getDistance() + abs(1 - by) * size.width / 2
            // Less than this is a tap.
            if (way > viewConfiguration.touchSlop) {
                onMove(event.calculateCentroid(useCurrent = false), pan, by)
                event.changes.forEach { if (it.positionChanged()) it.consume() }
            }
        }
    } while (event.changes.any { it.pressed })
}

private const val MOST = 6f
private const val TWICE = 2.5f
private const val SENT = 1920f

/** How far a picture of this [size] can be moved before its edge would come into view. */
internal fun within(shift: Offset, zoom: Float, size: IntSize): Offset {
    val x = size.width * (zoom - 1) / 2
    val y = size.height * (zoom - 1) / 2
    return Offset(shift.x.coerceIn(-x, x), shift.y.coerceIn(-y, y))
}

/** What the small card shows of others: a shared screen, who talks, or whom it showed [before]. */
internal fun lead(reels: Set<Reel>, me: String, talking: Map<String, Int>, before: Reel?): Reel? {
    val others = reels.filter { it.user != me }
    val cameras = others.filter { it.show == Show.Camera }
    return others.find { it.show == Show.Screen }
        ?: cameras.filter { it.user in talking }.maxByOrNull { talking.getValue(it.user) }
        ?: cameras.find { it == before }
        ?: cameras.firstOrNull()
}

/** Whose shared screen this person can still take in: not their own, and none they watch. */
internal fun offered(seats: List<Seat>, watches: Set<String>): Seat? =
    seats.find { !it.me && it.shows.screen && it.person.id !in watches }

/** The call over the other pages, as long as there is something to see or to watch. It can be put on either side. */
@Composable
internal fun SmallCall(call: OwnCall, modifier: Modifier = Modifier) {
    val calling = LocalCalling.current
    val films by calling.films.collectAsStateWithLifecycle()
    val talking by calling.talking.collectAsStateWithLifecycle()
    val me = LocalSession.current.me.id
    var before by remember { mutableStateOf<Reel?>(null) }
    val voices by LocalActions.current.loomis.openVoices.collectAsStateWithLifecycle()
    val voice = voices[call.channel] ?: return
    // A screen that is watched has its place before its first picture is there.
    val reel = lead(films.keys + call.watches.map { Reel(it, Show.Screen) }, me, talking, before)
    val offer = offered(voice.seats, call.watches).takeIf { reel?.show != Show.Screen }
    if (reel == null && offer == null) return
    LaunchedEffect(reel) { before = reel }
    val still = LocalReducedMotion.current
    val scope = rememberCoroutineScope()
    var right by rememberSaveable { mutableStateOf(true) }
    var down by rememberSaveable { mutableFloatStateOf(0.72f) }
    var card by remember { mutableStateOf(IntSize.Zero) }
    val finger = remember { Animatable(Offset.Zero, Offset.VectorConverter) }
    BoxWithConstraints(modifier.fillMaxSize().safeDrawingPadding().padding(12.dp)) {
        val room = Offset((constraints.maxWidth - card.width).coerceAtLeast(0).toFloat(), (constraints.maxHeight - card.height).coerceAtLeast(0).toFloat())
        fun rest() = Offset(if (right) room.x else 0f, room.y * down)
        SmallCard(
            call,
            voice,
            reel,
            offer,
            Modifier.offset { (rest() + finger.value).round() }.onSizeChanged { card = it }.pointerInput(room) {
                val settle = {
                    val now = rest() + finger.value
                    right = now.x > room.x / 2
                    down = if (room.y == 0f) 0f else (now.y / room.y).coerceIn(0f, 1f)
                    scope.launch {
                        finger.snapTo(now - rest())
                        finger.animateTo(Offset.Zero, tween(if (still) 0 else 200))
                    }
                    Unit
                }
                // Android can take the finger away in the middle of it.
                detectDragGestures(onDragEnd = settle, onDragCancel = settle) { change, by ->
                    change.consume()
                    scope.launch { finger.snapTo(finger.value + by) }
                }
            },
        )
    }
}

@Composable
private fun SmallCard(call: OwnCall, voice: VoiceData, reel: Reel?, offer: Seat?, modifier: Modifier) {
    val calling = LocalCalling.current
    val haptics = LocalHaptics.current
    val colors = LoomisTheme.colors
    Column(modifier.width(168.dp).floats(Corners.Card).clip(Corners.Card).background(colors.card).border(1.dp, colors.line, Corners.Card)) {
        if (reel != null) SmallFilm(reel, voice.seats.find { it.person.id == reel.user }?.person?.first.orEmpty())
        if (offer != null) {
            Column(Modifier.fillMaxWidth().padding(start = 12.dp, top = 12.dp, end = 12.dp, bottom = 4.dp), Arrangement.spacedBy(10.dp)) {
                Text("${offer.person.first} shares a screen", style = type(14f, Medium), maxLines = 2, overflow = TextOverflow.Ellipsis)
                SmallButton("Watch", {
                    haptics.confirm()
                    calling.watch(offer.person.id, true)
                }, Modifier.fillMaxWidth())
            }
        }
        Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), Arrangement.SpaceEvenly) {
            IconAction(if (call.muted) Icons.MicOff else Icons.Mic, if (call.muted) "Turn the microphone on" else "Mute", micTurn(call), size = 21.dp, tint = if (call.muted) colors.bad.text else colors.text)
            if (voice.mayShow) {
                val on = Show.Camera in call.shows
                IconAction(if (on) Icons.Camera else Icons.CameraOff, if (on) "Turn the camera off" else "Turn the camera on", cameraTurn(call), size = 21.dp)
            }
            Box(
                Modifier.press({
                    haptics.reject()
                    calling.leave()
                }, CircleShape).semantics { contentDescription = "Leave the call" }.size(48.dp),
                Alignment.Center,
            ) { HangUp(Modifier.size(21.dp), colors.bad.text) }
        }
    }
}

@Composable
private fun SmallFilm(reel: Reel, name: String) {
    val go = LocalGo.current
    val calling = LocalCalling.current
    val haptics = LocalHaptics.current
    val films by calling.films.collectAsStateWithLifecycle()
    val screen = reel.show == Show.Screen
    Box(Modifier.fillMaxWidth().aspectRatio(if (screen) 16f / 9 else 4f / 3).background(Color.Black).press(go::call, label = "Open the call")) {
        if (screen) OnItsWay()
        key(reel) { films[reel]?.Picture(whole = screen, Modifier.fillMaxSize()) }
        FilmName(if (screen) "$name’s screen" else name, Modifier.align(Alignment.BottomStart).padding(6.dp))
        if (screen) {
            FilmAction(Icons.Close, "Stop watching", Modifier.align(Alignment.TopEnd)) {
                haptics.toggle(false)
                calling.watch(reel.user, false)
            }
        }
    }
}
