package com.loomis.mobile.core

import com.loomis.mobile.ui.model.Called
import com.loomis.mobile.ui.model.CallsData
import com.loomis.mobile.ui.model.Door
import com.loomis.mobile.ui.model.Invitee
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.NotRung
import com.loomis.mobile.ui.model.RingWent
import com.loomis.mobile.ui.model.Show
import com.loomis.mobile.ui.model.Shows
import com.loomis.mobile.ui.model.VoiceData
import com.loomis.mobile.ui.parts.Film
import com.loomis.mobile.ui.parts.Reel
import com.loomis.mobile.ui.parts.first
import kotlin.time.Clock
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.builtins.serializer

enum class Stage { Joining, In, Reconnecting, Over }

/** The call this phone is in, or was in until something ended it. */
data class OwnCall(
    val channel: String,
    /** The other person's in a direct one. */
    val name: String,
    val direct: Boolean,
    val stage: Stage = Stage.Joining,
    /** Once it is [Stage.Over]. */
    val why: Why? = null,
    /** Since when this phone is in it. */
    val sinceMs: Long? = null,
    val muted: Boolean = false,
    val soundOff: Boolean = false,
    /** An ordinary phone call goes on: nothing is said or heard here until that is over. */
    val held: Boolean = false,
    /** Nobody else was there for so long that Loomis asks whether they still are. */
    val alone: Boolean = false,
    /** What the others see of this person, or are about to. */
    val shows: Shows = Shows(),
    /** The camera runs, and only this person sees it. */
    val looks: Boolean = false,
    /** It is the camera on this person's side. */
    val front: Boolean = true,
    /** Whose shared screens this phone shows. */
    val watches: Set<String> = emptySet(),
    /** Those whose shared sound is off on this phone. It stays off when they share again in this call. */
    val hushed: Set<String> = emptySet(),
)

private val Show.word: String get() = if (this == Show.Screen) "screen" else "camera"

private val Show.verb: String get() = if (this == Show.Screen) "share your screen" else "use your camera"

private val Shows.words: String get() = Show.entries.filter { it in this }.joinToString(" and ") { it.word }

/** Something to say in passing. The call's own page [shows] some of it anyway. */
class CallNews(val text: String, val shows: Boolean = false)

/** Which tries to come back are worth it: only for who was in already, a few in a row, each after a longer pause. */
internal class Tries {
    private var made = 0
    private var was = false

    /** How long to wait before the next one, or null to give up. [heldMs] is how long the last visit lasted, if there was one. */
    fun after(why: Why, heldMs: Long?): Long? {
        if (heldMs != null) was = true
        if (heldMs != null && heldMs >= STEADY_MS) made = 0
        if (!was || !why.passes || made == PAUSES_MS.size) return null
        return PAUSES_MS[made++]
    }

    private companion object {
        const val STEADY_MS = 60_000L
        val PAUSES_MS = listOf(0L, 1_000L, 2_000L, 4_000L, 8_000L)
    }
}

/** Counts how long nobody else has been there. */
internal class Lonely(private val asksMs: Long, private val leavesMs: Long) {
    enum class Is { Fine, Asked, Gone }

    private var since: Long? = null

    fun count(others: Int, now: Long): Is {
        if (others > 0) since = null else if (since == null) since = now
        val long = since?.let { now - it } ?: return Is.Fine
        return if (long >= leavesMs) Is.Gone else if (long >= asksMs) Is.Asked else Is.Fine
    }

    fun stay() {
        since = null
    }
}

/**
 * The call this phone is in, from joining to leaving, whatever happens to the network or the person's
 * rights meanwhile. It lives as long as the app does; the screens only show it.
 */
class Calling(
    private val loomis: Loomis,
    private val scope: CoroutineScope,
    val choices: CallChoices,
    val sound: Sound,
    private val line: () -> Line,
    private val wait: suspend (Long) -> Unit = { delay(it) },
    private val clock: () -> Long = { Clock.System.now().toEpochMilliseconds() },
) {
    private val call = MutableStateFlow<OwnCall?>(null)
    val own: StateFlow<OwnCall?> = call.asStateFlow()

    private val loud = MutableStateFlow<Map<String, Int>>(emptyMap())
    val talking: StateFlow<Map<String, Int>> = loud.asStateFlow()

    private val thin = MutableStateFlow<Set<String>>(emptySet())
    val weak: StateFlow<Set<String>> = thin.asStateFlow()

    private val reels = MutableStateFlow<Map<Reel, Film>>(emptyMap())
    val films: StateFlow<Map<Reel, Film>> = reels.asStateFlow()

    private val sounds = MutableStateFlow<Set<String>>(emptySet())

    /** Whose shared screen comes with sound. */
    val sounding: StateFlow<Set<String>> = sounds.asStateFlow()

    private val unheard = Channel<CallNews>(16, BufferOverflow.DROP_OLDEST)
    val news: Flow<CallNews> = unheard.receiveAsFlow()

    /** How many calls were taken, made or joined; each new one is shown. */
    private val begun = MutableStateFlow(0)
    val taken: StateFlow<Int> = begun.asStateFlow()

    private var visit: Job? = null

    /** The visit before, and the rooms that are still being left. */
    private var gone: Job? = null
    private var parting: Job? = null
    private var room: Line? = null
    private var lonely: Lonely? = null
    private var away = false

    /** What happened behind a locked phone, to be said once somebody looks again. */
    private var unsaid: String? = null

    /** Asks for places and gives them back in the order they were pressed. */
    private val places = Mutex()

    /** When the server last gave a place: news from before that is not about it. */
    private val placed = mutableMapOf<Show, Long>()

    /** The call on screen or in the ear goes on, so nothing else may cover it. */
    val runs: Boolean get() = call.value.let { it != null && it.stage != Stage.Over }

    init {
        scope.launch {
            var before: String? = null
            loomis.session.filterNotNull().map { session -> (session as? Session.SignedIn)?.let { it.workspace + it.me.id } }.distinctUntilChanged().collect { now ->
                // Another workspace or person: the call was the last one's.
                if (before != null) drop()
                before = now
                follow()
            }
        }
        scope.launch {
            var before: CallsData? = null
            loomis.calls.collect { now ->
                if (now != null) before?.let { outcomes(it, now) }
                before = now
            }
        }
    }

    private fun follow() = loomis.follow(listOfNotNull(Screen.Calls, call.value?.let { Screen.Voice(it.channel) }))

    /** Tells something in passing. */
    fun say(text: String, shows: Boolean = false) {
        unheard.trySend(CallNews(text, shows))
    }

    private fun outcomes(before: CallsData, now: CallsData) {
        now.going.forEach { ring ->
            val was = before.going.find { it.channel == ring.channel && it.person.id == ring.person.id }?.went
            if (was != RingWent.Rings) return@forEach
            val who = ring.person.first
            when (ring.went) {
                RingWent.Declined -> say(if (ring.said.isEmpty()) "$who declined" else "$who declined: ${ring.said}", shows = true)
                RingWent.NoAnswer -> say("$who did not answer", shows = true)
                RingWent.Rings, RingWent.Accepted, RingWent.Quiet -> Unit
            }
        }
    }

    // --- in and out

    /** Joins a call and leaves the one before. Without [speak] the microphone is as it was left last time. */
    fun join(channel: String, name: String, direct: Boolean, speak: Boolean? = null) {
        if (runs && call.value?.channel == channel) return
        end()
        val off = if (speak != null) !speak else !direct && choices.microphoneOff
        lonely = null
        call.value = OwnCall(channel, name, direct, muted = off || !sound.allowed, held = sound.busy)
        begun.value++
        follow()
        visit = scope.launch { stay(channel) }
    }

    fun leave() {
        if (call.value == null) return
        if (runs) sound.play(Blip.Leave)
        end()
        call.value = null
        follow()
        tell(Call.InCall())
    }

    /** Puts away why a call ended. */
    fun close() {
        if (call.value?.stage == Stage.Over) leave()
    }

    private fun end() {
        val before = call.value ?: return
        cancel()
        if (ringing(before.channel) > 0) tell(Call.StopRing(before.channel))
    }

    private fun cancel() {
        gone = visit ?: return
        visit?.cancel()
        visit = null
    }

    /**
     * Returns once nothing of an earlier visit speaks, records or plays. Only then may the phone take its
     * sound back: Android moves whatever still plays to another speaker and loudness, in the middle of it.
     */
    suspend fun quiet() {
        gone?.join()
        parting?.join()
        sound.played()
    }

    /** The server knows already, or nobody is signed in who could tell it. */
    private fun drop() {
        cancel()
        call.value = null
    }

    /** At once and in order, as long as the app itself lives. */
    private fun tell(what: Call) {
        scope.launch(start = CoroutineStart.UNDISPATCHED) { loomis.call(what) }
    }

    /** What ended one visit. */
    private sealed interface End {
        class Failed(val why: Why, val heldMs: Long?) : End
        class Moved(val channel: String, val name: String, val by: String) : End

        /** They may speak or hear again, or no longer: that takes another pass. */
        data object Changed : End
        data object Alone : End
    }

    private suspend fun stay(first: String) {
        var channel = first
        var tries = Tries()
        var patience = FIRST_MS
        while (true) {
            when (val end = visit(channel, patience)) {
                End.Alone -> {
                    say("You were alone in the call, so Loomis left it")
                    return leave()
                }
                End.Changed -> call.update { it?.copy(stage = Stage.Reconnecting) }
                is End.Moved -> {
                    say("${end.by} moved you to ${end.name}")
                    sound.play(Blip.Moved)
                    channel = end.channel
                    tries = Tries()
                    lonely = null
                    call.update { it?.copy(channel = end.channel, name = end.name, direct = false, stage = Stage.Joining, sinceMs = null, alone = false) }
                    follow()
                }
                is End.Failed -> {
                    // Nobody hears them now, so nobody should see them there.
                    tell(Call.InCall())
                    val pause = tries.after(end.why, end.heldMs)
                    if (pause == null) {
                        sound.play(if (end.why == Why.TakenOut || end.why == Why.NoAccess) Blip.Moved else Blip.Lost)
                        if (ringing(channel) > 0) tell(Call.StopRing(channel))
                        call.update { it?.copy(stage = Stage.Over, why = end.why, alone = false) }
                        return
                    }
                    call.update { it?.copy(stage = Stage.Reconnecting) }
                    patience = AGAIN_MS
                    wait(pause)
                }
            }
        }
    }

    private suspend fun online(patience: Long): Boolean =
        withTimeoutOrNull(patience) { loomis.session.first { it is Session.SignedIn && it.link == Link.Online } } != null

    private suspend fun visit(channel: String, patience: Long): End {
        if (!online(patience)) return End.Failed(Why.Offline, null)
        val door = when (val door = loomis.call(Call.JoinCall(channel)).read(Door.serializer())) {
            is Door.Open -> door
            Door.NoAccess -> return End.Failed(Why.NoAccess, null)
            Door.Full -> return End.Failed(Why.Full, null)
            Door.Off -> return End.Failed(Why.Off, null)
            Door.Offline, null -> return End.Failed(Why.Offline, null)
        }
        val room = line()
        try {
            room.join(door)?.let { return End.Failed(it, null) }
            this.room = room
            val began = clock()
            if (call.value?.sinceMs == null) sound.play(Blip.Join)
            call.update { it?.copy(stage = Stage.In, why = null, sinceMs = it.sinceMs ?: began) }
            settle(told = true)
            return coroutineScope {
                val end = CompletableDeferred<End>()
                launch { end.complete(End.Failed(reason(room.ended(), channel), clock() - began)) }
                launch {
                    room.connected.collect { up ->
                        if (!up) sound.play(Blip.Lost)
                        call.update { it?.copy(stage = if (up) Stage.In else Stage.Reconnecting) }
                    }
                }
                launch { room.talking.collect { loud.value = it } }
                launch { room.weak.collect { thin.value = it } }
                launch { room.films.collect { reels.value = it } }
                launch { room.sounding.collect { sounds.value = it } }
                launch { room.dropped.collect { ended(it) } }
                launch { rights(channel, end) }
                launch { company(channel, end) }
                end.await().also { coroutineContext.cancelChildren() }
            }
        } finally {
            this.room = null
            loud.value = emptyMap()
            thin.value = emptySet()
            reels.value = emptyMap()
            sounds.value = emptySet()
            part(room)
            // Nobody is shown to a room again without a new yes.
            val shown = call.value?.shows
            call.update { it?.copy(shows = Shows(), looks = false, watches = emptySet()) }
            if (shown != null && shown != Shows()) say("The others no longer see your ${shown.words}")
        }
    }

    /** Silent at once. The room itself waits for the sound of leaving, which its end could cut. */
    private fun part(room: Line) {
        room.hush()
        val before = parting
        parting = scope.launch(start = CoroutineStart.UNDISPATCHED) {
            sound.played()
            room.leave()
            before?.join()
        }
    }

    private fun reason(why: Why, channel: String): Why = when {
        why != Why.TakenOut -> why
        // The server takes out who it lost sight of, too.
        (loomis.session.value as? Session.SignedIn)?.link != Link.Online -> Why.Lost
        channel !in loomis.openVoices.value -> Why.NoAccess
        else -> why
    }

    /** What others decide about this person while they are in the call. */
    private suspend fun rights(channel: String, end: CompletableDeferred<End>) {
        var before: VoiceData? = null
        loomis.openVoices.map { it[channel] }.distinctUntilChanged().filterNotNull().collect { now ->
            now.moved?.let { return@collect end.complete(End.Moved(it.channel, it.name, it.by)).let { } }
            val was = before
            before = now
            // Someone who took the call by push knows the names only now.
            call.update { it?.copy(name = now.name, direct = now.direct) }
            if (was != null && now.seats.size <= MANY) {
                val (old, new) = listOf(was, now).map { voice -> voice.seats.filter { !it.me }.map { it.person.id }.toSet() }
                if ((new - old).isNotEmpty()) sound.play(Blip.SomeoneJoins) else if ((old - new).isNotEmpty()) sound.play(Blip.SomeoneLeaves)
            }
            Show.entries.forEach { show -> if (was != null && taken(show, was, now)) hide(show).also { say("You can\u2019t ${show.verb} in this call any more", shows = true) } }
            call.update { own -> own?.copy(watches = own.watches.intersect(now.seats.filter { it.shows.screen }.map { it.person.id }.toSet())) }
            take()
            now.me?.mutedBy?.takeIf { was?.me?.mutedBy == null }?.let { by ->
                say("$by muted you for everyone")
                sound.play(Blip.Moved)
                call.update { it?.copy(muted = true) }
            }
            now.me?.soundOffBy?.takeIf { was?.me?.soundOffBy == null }?.let { by ->
                say("$by turned your sound off")
                sound.play(Blip.Moved)
            }
            // Whoever is taken out is no longer held in it either, but nothing was given back.
            val here = now.me ?: return@collect
            if (was != null) {
                val given = was.me?.mutedBy != null && here.mutedBy == null || was.me?.soundOffBy != null && here.soundOffBy == null
                if (given || was.maySpeak != now.maySpeak) return@collect end.complete(End.Changed).let { }
            }
            if (was?.me?.mutedBy != here.mutedBy || was?.me?.soundOffBy != here.soundOffBy) settle(told = true)
        }
    }

    /** Leaves for someone who forgot that they are in a call. */
    private suspend fun company(channel: String, end: CompletableDeferred<End>) {
        var second = 0
        while (true) {
            wait(LOOK_MS)
            val voice = loomis.openVoices.value[channel] ?: continue
            if (voice.others == 0 && ringing(channel) > 0 && second++ % TONE_S == 0) sound.play(Blip.Calling)
            val lonely = lonely ?: Lonely(voice.aloneAsksMs, voice.aloneLeavesMs).also { lonely = it }
            val state = lonely.count(voice.others + ringing(channel), clock())
            if (state == Lonely.Is.Gone) {
                this.lonely = null
                end.complete(End.Alone)
                return
            }
            call.update { it?.copy(alone = state == Lonely.Is.Asked) }
        }
    }

    /** They are still there. */
    fun stay() {
        lonely?.stay()
        call.update { it?.copy(alone = false) }
    }

    /** How many are rung into a call and may still come. */
    private fun ringing(channel: String): Int = loomis.calls.value?.going.orEmpty().count {
        it.channel == channel && (it.went == RingWent.Rings || it.went == RingWent.Accepted) && it.untilMs > clock()
    }

    // --- microphone and sound

    /** Makes the room as [own] says, and tells the others when that changed for them. */
    private fun settle(told: Boolean) {
        val now = call.value ?: return
        val voice = loomis.openVoices.value[now.channel]
        val me = voice?.me
        val speaks = !now.muted && !now.held && voice?.maySpeak != false && me?.mutedBy == null && sound.allowed
        val deaf = now.soundOff || now.held || me?.soundOffBy != null
        room?.speak(speaks)
        room?.rest(now.held || away)
        room?.loudness { user -> if (deaf || choices.silenced(user)) 0 else choices.percent(user) }
        if (told && room != null) tell(Call.InCall(now.channel, now.muted, now.soundOff))
    }

    /** Turns the microphone off or on. Returns why that is not possible. */
    fun mute(on: Boolean): String? {
        val now = call.value ?: return null
        if (!on) {
            val voice = loomis.openVoices.value[now.channel]
            if (voice?.maySpeak == false) return "You can listen to this call, but not speak in it"
            voice?.me?.mutedBy?.let { return "$it muted you for everyone" }
            if (!sound.allowed) return "Loomis may not use the microphone"
        }
        if (now.muted != on) sound.play(if (on) Blip.Mute else Blip.Unmute)
        // Who speaks wants to hear the answer.
        call.value = now.copy(muted = on, soundOff = now.soundOff && on)
        if (!now.direct) choices.microphoneOff = on
        settle(told = true)
        return null
    }

    /** Turns everything they hear off or on, and the microphone off with it. Returns why that is not possible. */
    fun silence(on: Boolean): String? {
        val now = call.value ?: return null
        if (!on) loomis.openVoices.value[now.channel]?.me?.soundOffBy?.let { return "$it turned your sound off" }
        if (now.soundOff != on) sound.play(if (on) Blip.SoundOff else Blip.SoundOn)
        call.value = now.copy(soundOff = on, muted = now.muted || on)
        settle(told = true)
        return null
    }

    /** An ordinary phone call began or ended. */
    fun hold(on: Boolean) {
        if (call.value?.held == on) return
        call.update { it?.copy(held = on) }
        settle(told = false)
    }

    /** How loud someone is on this phone. */
    fun setPercent(user: String, percent: Int) {
        choices.setPercent(user, percent)
        settle(told = false)
    }

    fun silence(user: String, on: Boolean) {
        choices.silence(user, on)
        settle(told = false)
    }

    // --- cameras and screens

    /** Shows this person what the camera sees, before anyone else does. Returns why that is not possible. */
    fun look(front: Boolean = true): String? {
        val now = call.value ?: return null
        val room = room ?: return NOT_IN
        if (loomis.openVoices.value[now.channel]?.mayShow != true) return "You can\u2019t turn on a camera in this call"
        if (!room.look(front)) return "Loomis cannot use the camera. Close other apps that use it."
        call.value = now.copy(looks = Show.Camera !in now.shows, front = front)
        return null
    }

    /** As [show], for as long as it takes, wherever the person goes meanwhile. */
    fun start(show: Show, refused: (String) -> Unit) {
        scope.launch { show(show)?.let(refused) }
    }

    /** Lets the others see it, once the server gave a place. Returns why that is not possible. */
    suspend fun show(show: Show): String? {
        val now = call.value ?: return null
        val room = room ?: return NOT_IN
        call.value = now.copy(shows = now.shows.with(show, true), looks = now.looks && show != Show.Camera)
        places.withLock { loomis.call(Call.Show(now.channel, show, true)).error }?.let { why ->
            if (this.room === room) unshow(show)
            return why
        }
        placed[show] = clock()
        // Turned off again, or the call was left, while the server thought about it.
        if (this.room !== room || call.value?.shows?.contains(show) != true) return null
        if (room.show(show)) {
            // Or while it began.
            if (call.value?.shows?.contains(show) != true) room.hide(show)
            return null
        }
        hide(show)
        return "Your ${show.word} could not be sent. Try again in a moment."
    }

    fun hide(show: Show) {
        val now = call.value ?: return
        val shown = show in now.shows
        unshow(show)
        if (shown) scope.launch { places.withLock { loomis.call(Call.Show(now.channel, show, false)) } }
    }

    private fun unshow(show: Show) {
        room?.hide(show)
        call.update { it?.copy(shows = it.shows.with(show, false), looks = it.looks && show != Show.Camera) }
    }

    /** The phone itself ended it, as from its own bar. */
    private fun ended(show: Show) {
        if (call.value?.shows?.contains(show) != true) return
        hide(show)
        say("The others no longer see your ${show.word}")
    }

    /** The server took it away. What it says right after it gave a place may still be about the time before. */
    private fun taken(show: Show, was: VoiceData, now: VoiceData): Boolean {
        if (call.value?.shows?.contains(show) != true) return false
        val lost = was.mayShow && !now.mayShow || was.me?.shows?.contains(show) == true && now.me?.shows?.contains(show) == false
        return lost && clock() - (placed[show] ?: return false) > SETTLES_MS
    }

    /** Takes in someone's shared screen, or no longer. The call goes on either way. */
    fun watch(user: String, on: Boolean) {
        val now = call.value ?: return
        call.value = now.copy(watches = if (on) now.watches + user else now.watches - user)
        take()
    }

    /** Turns the sound of someone's shared screen off or on, here only. */
    fun hush(user: String, on: Boolean) {
        val now = call.value ?: return
        call.value = now.copy(hushed = if (on) now.hushed + user else now.hushed - user)
        take()
    }

    private fun take() = call.value?.let { room?.watch(it.watches, it.hushed) }

    /** Loomis is not in front: nobody looks into the camera, so it rests. */
    fun away(on: Boolean) {
        away = on
        settle(told = false)
        if (!on) unsaid?.let(::say)
        if (!on) unsaid = null
    }

    /** Whoever locks the phone wants nobody to see it. */
    fun locked() {
        if (call.value?.shows?.screen != true) return
        hide(Show.Screen)
        unsaid = "The phone was locked, so the others no longer see your screen"
    }

    // --- ringing

    /** Calls one person. Returns the channel once they are being rung, or null when nobody was. */
    suspend fun call(user: String, name: String): String? {
        if ((loomis.session.value as? Session.SignedIn)?.link != Link.Online) return refused("You\u2019re offline. Nobody was called.")
        val opened = loomis.call(Call.OpenDirect(user))
        val channel = opened.read(String.serializer()) ?: return refused(opened.error)
        if (!ring(channel, user)) return null
        join(channel, name, direct = true)
        return channel
    }

    private fun refused(why: String?): String? {
        say(why ?: "That did not work. Try again in a moment.")
        return null
    }

    /** Rings someone into a call. False when they cannot be, which is said. */
    suspend fun ring(channel: String, user: String): Boolean {
        val reply = loomis.call(Call.Ring(channel, listOf(user)))
        if (reply.error != null) return refused(reply.error) != null
        val not = reply.read(ListSerializer(NotRung.serializer())).orEmpty().find { it.user == user }
        // Someone who is in this very call is there already.
        return not == null || not.here || refused(not.why) != null
    }

    /** Calls several people into a private channel made for that. Nobody joins alone: false when no one was rung. */
    suspend fun callPeople(name: String, users: List<String>): Boolean {
        if ((loomis.session.value as? Session.SignedIn)?.link != Link.Online) return refused("You\u2019re offline. Nobody was called.") != null
        val reply = loomis.call(Call.CallPeople(name, users))
        val called = reply.read(Called.serializer()) ?: return refused(reply.error) != null
        val lost = called.refused.filter { !it.here }
        lost.firstOrNull()?.let { say(it.why) }
        if (lost.size == users.size) return false
        val named = loomis.chats.value?.chats?.find { it.id == called.channel }?.name
        join(called.channel, named ?: name.ifEmpty { "Call" }, direct = false)
        return true
    }

    /** Rings someone into a call, once they are in its channel. */
    suspend fun invite(channel: String, one: Invitee): Boolean {
        if (one.joins) {
            val reply = loomis.call(Call.SetChannelMember(channel, one.person.id, true))
            if (reply.error != null) return refused(reply.error) != null
            val there = withTimeoutOrNull(ADDED_MS) {
                loomis.openVoices.first { all -> all[channel]?.invite?.any { it.person.id == one.person.id && !it.joins } == true }
            }
            if (there == null) return refused("They could not be added, so nobody was called.") != null
        }
        return ring(channel, one.person.id)
    }

    /** Takes a call that rings, also right after the app was started for it. */
    suspend fun answer(channel: String, name: String, direct: Boolean): Boolean {
        online(FIRST_MS)
        val reply = loomis.call(Call.AnswerRing(channel, accept = true))
        if (reply.error != null) return refused(reply.error) != null
        join(channel, name, direct)
        return true
    }

    suspend fun decline(channel: String, said: String = "") {
        online(FIRST_MS)
        val reply = loomis.call(Call.AnswerRing(channel, accept = false, said))
        if (reply.error != null && said.isNotEmpty()) say("Your answer was not sent. Write it in the conversation.")
    }

    private companion object {
        /** How long to wait for the server at first, and when coming back. */
        const val FIRST_MS = 10_000L
        const val AGAIN_MS = 90_000L
        const val ADDED_MS = 10_000L
        const val LOOK_MS = 1_000L
        const val SETTLES_MS = 3_000L
        const val NOT_IN = "You are not in the call yet"

        /** The caller hears it ring this often, in seconds. */
        const val TONE_S = 4

        /** In a call with more people than this, nobody is heard coming or leaving. */
        const val MANY = 8
    }
}
