package com.loomis.mobile

import com.loomis.mobile.core.Blip
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.CallChoices
import com.loomis.mobile.core.Calling
import com.loomis.mobile.core.Event
import com.loomis.mobile.core.EventLoomis
import com.loomis.mobile.core.Line
import com.loomis.mobile.core.Lonely
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.Output
import com.loomis.mobile.core.Reply
import com.loomis.mobile.core.RingBook
import com.loomis.mobile.core.RingPush
import com.loomis.mobile.core.Ringer
import com.loomis.mobile.core.Ringing
import com.loomis.mobile.core.Screen
import com.loomis.mobile.core.Session
import com.loomis.mobile.core.Sound
import com.loomis.mobile.core.Stage
import com.loomis.mobile.core.Tries
import com.loomis.mobile.core.Why
import com.loomis.mobile.ui.model.CallsData
import com.loomis.mobile.ui.model.Coming
import com.loomis.mobile.ui.model.Door
import com.loomis.mobile.ui.model.Invitee
import com.loomis.mobile.ui.model.Link
import com.loomis.mobile.ui.model.MovedTo
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.model.RingWent
import com.loomis.mobile.ui.model.Rings
import com.loomis.mobile.ui.model.RingsFrom
import com.loomis.mobile.ui.model.Seat
import com.loomis.mobile.ui.model.Show
import com.loomis.mobile.ui.model.Shows
import com.loomis.mobile.ui.model.Status
import com.loomis.mobile.ui.model.StatusTexts
import com.loomis.mobile.ui.model.VoiceData
import com.loomis.mobile.ui.parts.Film
import com.loomis.mobile.ui.parts.Reel
import kotlin.test.AfterTest
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.JsonPrimitive

private class Core : EventLoomis() {
    val sent = mutableListOf<Call>()
    var followed = emptyList<Screen>()
    var door: Door = Door.Open("wss://v.example", "a pass")
    val refusals = mutableMapOf<String, String>()
    var notRung = "[]"

    override fun tell(screens: List<Screen>) {
        followed = screens
    }
    override fun draws(glyph: String) = true
    override suspend fun call(call: Call): Reply {
        sent += call
        refusals[call::class.simpleName]?.let { return Reply(error = it) }
        return when (call) {
            is Call.JoinCall -> Reply(value = LoomisJson.encodeToJsonElement(Door.serializer(), door))
            is Call.OpenDirect -> Reply(value = JsonPrimitive("d"))
            is Call.Ring -> Reply(value = LoomisJson.parseToJsonElement(notRung))
            else -> Reply()
        }
    }
    fun send(event: Event) = accept(event)
}

private class Room : Line {
    override val talking = MutableStateFlow<Map<String, Int>>(emptyMap())
    override val weak = MutableStateFlow<Set<String>>(emptySet())
    override val connected = MutableStateFlow(true)
    val over = CompletableDeferred<Why>()
    var fails: Why? = null
    var speaks: Boolean? = null
    var loud: (String) -> Int = { -1 }
    var left = false
    override val films = MutableStateFlow<Map<Reel, Film>>(emptyMap())
    override val dropped = MutableSharedFlow<Show>()
    val shown = mutableSetOf<Show>()
    var sends = true
    var rests = false
    var watched = emptySet<String>()

    override fun look(front: Boolean) = true
    var begins: () -> Unit = {}
    override suspend fun show(show: Show): Boolean {
        begins()
        if (sends) shown += show
        return sends
    }
    override fun hide(show: Show) {
        shown -= show
    }
    override fun rest(on: Boolean) {
        rests = on
    }
    var hushed = emptySet<String>()
    override val sounding = MutableStateFlow<Set<String>>(emptySet())
    override fun watch(users: Set<String>, hushed: Set<String>) {
        watched = users
        this.hushed = hushed
    }
    override suspend fun join(door: Door.Open): Why? = fails
    override suspend fun ended(): Why = over.await()
    override fun speak(on: Boolean) {
        speaks = on
    }
    override fun loudness(of: (user: String) -> Int) {
        loud = of
    }
    var hushes = 0
    override fun hush() {
        hushes++
    }
    override suspend fun leave() {
        left = true
    }
}

class CallingTest {
    private val scope = CoroutineScope(Dispatchers.Unconfined)
    private val core = Core()
    private val rooms = mutableListOf<Room>()
    private var nextFails: Why? = null
    private val waits = mutableListOf<Long>()
    private var time = 0L

    /** Lets the look at who is there go on by one second. */
    private var second = CompletableDeferred<Unit>()
    private var mayUse = true
    private var phoneCall = false
    private val sound = object : Sound {
        override val outputs = MutableStateFlow(emptyList<Output>())
        override val output = MutableStateFlow<Output?>(null)
        override val allowed get() = mayUse
        override val busy get() = phoneCall
        override fun choose(output: Output) = Unit
        override fun back() = Unit
        override fun play(blip: Blip) {
            heard += blip
        }
        override suspend fun played() = plays.await()
    }
    private val heard = mutableListOf<Blip>()

    /** The last sound is still on its way out while this waits. */
    private var plays = CompletableDeferred(Unit)
    private val kept = mutableMapOf<String, String>()
    private val calling = Calling(
        core, scope, CallChoices(kept::get, kept::set), sound,
        line = { Room().also { it.fails = nextFails; rooms += it } },
        wait = { ms -> if (ms == 1_000L && rooms.lastOrNull()?.left == false) second.await() else waits += ms },
        clock = { time },
    )
    private val said = mutableListOf<String>().also { list -> scope.async { calling.news.collect { list += it.text } } }

    private val ada = Person("ada", "Ada Lovelace", 0)
    private val ben = Person("ben", "Ben Okri", 1)

    @AfterTest
    fun end() = scope.cancel()

    private fun session(link: Link = Link.Online, workspace: String = "w") = core.send(
        Event.SessionChanged(
            Session.SignedIn("s", workspace, "Acme", me = ada, statusTexts = LoomisJson.decodeFromString(StatusTexts.serializer(), """{"longest":80,"quick":[]}"""), workspaces = emptyList(), link = link, waiting = 0, unread = 0, chats = 0, approvals = 0, loaded = true),
        ),
    )

    private fun voice(vararg seats: Seat, channel: String = "c", maySpeak: Boolean = true, mayShow: Boolean = true, moved: MovedTo? = null, invite: List<Invitee> = emptyList()) =
        core.send(Event.Voice(VoiceData(channel, "standup", false, places = 25, seats = seats.toList(), maySpeak = maySpeak, mayShow = mayShow, invite = invite, moved = moved, aloneAsksMs = 300_000, aloneLeavesMs = 360_000)))

    private fun rings(vararg went: RingWent, said: String = "") =
        core.send(Event.Calls(CallsData(emptyList(), went.map { Rings("c", ben, 30_000, it, said) }, RingsFrom.All, emptyList())))

    private fun tick(to: Long) {
        time = to
        val now = second
        second = CompletableDeferred()
        now.complete(Unit)
    }

    private val me get() = Seat(ada, me = true)

    private fun joined() {
        session()
        calling.join("c", "standup", direct = false)
        voice(me, Seat(ben))
    }

    @Test
    fun joiningSaysSoAndLeavingTakesItBack() {
        joined()
        assertEquals(Stage.In, calling.own.value?.stage)
        assertEquals(true, rooms.single().speaks)
        assertEquals(100, rooms.single().loud("ben"))
        assertTrue(Call.InCall("c") in core.sent)
        assertEquals(listOf(Screen.Calls, Screen.Voice("c")), core.followed)
        calling.leave()
        assertNull(calling.own.value)
        assertTrue(rooms.single().left)
        assertEquals(Call.InCall(), core.sent.last())
        assertEquals(listOf<Screen>(Screen.Calls), core.followed)
    }

    @Test
    fun aCameraIsSeenOnceTheServerGaveAPlace() = runBlocking {
        joined()
        assertNull(calling.look())
        assertEquals(true, calling.own.value?.looks)
        assertEquals(emptySet(), rooms.single().shown, "only this person sees it")
        assertNull(calling.show(Show.Camera))
        assertEquals(setOf(Show.Camera), rooms.single().shown)
        assertEquals(Shows(camera = true) to false, calling.own.value?.let { it.shows to it.looks })
        calling.away(true)
        assertTrue(rooms.single().rests)
        assertEquals(setOf(Show.Camera), rooms.single().shown, "it rests, but stays on")
        calling.away(false)
        assertFalse(rooms.single().rests)
        calling.hide(Show.Camera)
        assertEquals(emptySet(), rooms.single().shown)
        assertEquals(listOf(true, false), core.sent.filterIsInstance<Call.Show>().map { it.on })
    }

    @Test
    fun whatIsRefusedIsNotShown() = runBlocking {
        joined()
        core.refusals["Show"] = "Two people share their screen already. One of them has to stop first."
        assertEquals(core.refusals["Show"], calling.show(Show.Screen))
        assertEquals(Shows(), calling.own.value?.shows)
        core.refusals.clear()
        rooms.single().sends = false
        assertEquals("Your screen could not be sent. Try again in a moment.", calling.show(Show.Screen))
        assertEquals(Shows(), calling.own.value?.shows)
        assertEquals(false, core.sent.filterIsInstance<Call.Show>().last().on, "the place is given back")
        voice(me, Seat(ben), mayShow = false)
        assertEquals("You can\u2019t turn on a camera in this call", calling.look())
    }

    @Test
    fun whatIsStoppedWhileItBeginsIsNotShown() = runBlocking {
        joined()
        rooms.single().begins = { calling.hide(Show.Screen) }
        assertNull(calling.show(Show.Screen))
        assertEquals(emptySet(), rooms.single().shown)
        assertEquals(Shows(), calling.own.value?.shows)
    }

    @Test
    fun whatTheServerTakesAwayEnds() = runBlocking {
        joined()
        calling.show(Show.Screen)
        voice(me.copy(shows = Shows(screen = true)), Seat(ben))
        time = 1_000
        voice(me, Seat(ben))
        assertEquals(setOf(Show.Screen), rooms.single().shown, "news from before it was given")
        voice(me.copy(shows = Shows(screen = true)), Seat(ben))
        time = 10_000
        voice(me, Seat(ben), mayShow = false)
        assertEquals(emptySet(), rooms.single().shown)
        assertEquals("You can\u2019t share your screen in this call any more", said.last())
    }

    @Test
    fun aLockedPhoneAndALostRoomShowNothing() = runBlocking {
        joined()
        calling.show(Show.Screen)
        calling.locked()
        assertEquals(emptySet(), rooms.single().shown)
        calling.away(true)
        assertEquals(emptyList(), said, "nobody looks at a locked phone")
        calling.away(false)
        assertEquals("The phone was locked, so the others no longer see your screen", said.last())
        calling.show(Show.Camera)
        rooms.single().over.complete(Why.Lost)
        assertEquals(2, rooms.size)
        assertEquals(Shows(), calling.own.value?.shows)
        assertEquals("The others no longer see your camera", said.last())
    }

    @Test
    fun aSharedScreenIsLeftWithoutLeavingTheCall() {
        joined()
        voice(me, Seat(ben, shows = Shows(screen = true)))
        calling.watch("ben", true)
        assertEquals(setOf("ben"), rooms.single().watched)
        calling.watch("ben", false)
        assertEquals(emptySet(), rooms.single().watched)
        assertEquals(Stage.In, calling.own.value?.stage)
        calling.watch("ben", true)
        voice(me, Seat(ben))
        assertEquals(emptySet(), calling.own.value?.watches, "it is over")
    }

    @Test
    fun theSoundOfASharedScreenIsTurnedOffHereOnly() {
        joined()
        voice(me, Seat(ben, shows = Shows(screen = true)))
        val room = rooms.single()
        room.sounding.value = setOf("ben")
        assertEquals(setOf("ben"), calling.sounding.value)
        calling.watch("ben", true)
        assertEquals(emptySet(), room.hushed)
        calling.hush("ben", true)
        assertEquals(setOf("ben"), room.hushed)
        assertEquals(setOf("ben"), room.watched, "the picture goes on")
        voice(me, Seat(ben))
        voice(me, Seat(ben, shows = Shows(screen = true)))
        calling.watch("ben", true)
        assertEquals(setOf("ben"), room.hushed, "it stays off")
        calling.hush("ben", false)
        assertEquals(emptySet(), room.hushed)
        calling.leave()
        assertEquals(emptySet(), calling.sounding.value)
    }

    @Test
    fun aDoorThatStaysClosedEndsIt() {
        session()
        listOf(Door.Full to Why.Full, Door.NoAccess to Why.NoAccess, Door.Off to Why.Off).forEach { (door, why) ->
            core.door = door
            calling.join("c", "standup", direct = false)
            assertEquals(Stage.Over to why, calling.own.value?.let { it.stage to it.why })
        }
        assertEquals(emptyList(), rooms)
        assertEquals(emptyList(), waits, "who never was in does not come back")
        calling.close()
        assertNull(calling.own.value)
    }

    @Test
    fun whoWasInComesBackAFewTimes() {
        joined()
        nextFails = Why.Unreachable
        rooms.last().over.complete(Why.Lost)
        assertEquals(listOf(0L, 1_000L, 2_000L, 4_000L, 8_000L), waits)
        assertEquals(Why.Unreachable, calling.own.value?.why)
        nextFails = null
        calling.join("c", "standup", direct = false)
        assertEquals(Stage.In, calling.own.value?.stage)
    }

    @Test
    fun aSteadyCallStartsCountingAgain() {
        val tries = Tries()
        assertNull(tries.after(Why.Unreachable, null))
        repeat(5) { assertNotNull(tries.after(Why.Lost, 5_000)) }
        assertNull(tries.after(Why.Lost, 5_000))
        assertEquals(0L, tries.after(Why.Lost, 60_000))
        assertNull(tries.after(Why.Elsewhere, 60_000))
    }

    @Test
    fun beingTakenOutWhileOfflineIsALostConnection() {
        joined()
        rooms.last().over.complete(Why.TakenOut)
        assertEquals(Why.TakenOut, calling.own.value?.why)
        calling.join("c", "standup", direct = false)
        core.send(Event.Gone(Screen.Voice("c")))
        rooms.last().over.complete(Why.TakenOut)
        assertEquals(Why.NoAccess, calling.own.value?.why)
    }

    @Test
    fun theMicrophoneStaysAsItWasLeft() {
        joined()
        assertNull(calling.mute(true))
        assertEquals(false, rooms.last().speaks)
        assertEquals(Call.InCall("c", muted = true), core.sent.last())
        calling.leave()
        joined()
        assertEquals(true, calling.own.value?.muted)
        // Someone who calls a person wants to be heard.
        calling.join("d", "Ben", direct = true)
        assertEquals(false, calling.own.value?.muted)
        calling.mute(true)
        calling.join("c", "standup", direct = false, speak = true)
        assertEquals(false, calling.own.value?.muted)
    }

    @Test
    fun soundAndMicrophoneGoTogether() {
        joined()
        calling.silence(true)
        assertEquals(true to true, calling.own.value?.let { it.muted to it.soundOff })
        assertEquals(0, rooms.last().loud("ben"))
        calling.mute(false)
        assertEquals(false to false, calling.own.value?.let { it.muted to it.soundOff })
        calling.setPercent("ben", 150)
        assertEquals(150, rooms.last().loud("ben"))
        calling.silence("ben", true)
        assertEquals(0, rooms.last().loud("ben"))
        assertEquals(100, rooms.last().loud("cleo"))
    }

    @Test
    fun withoutPermissionOneOnlyListens() {
        mayUse = false
        joined()
        assertEquals(true, calling.own.value?.muted)
        assertEquals(false, rooms.last().speaks)
        assertEquals("Loomis may not use the microphone", calling.mute(false))
        assertEquals(true, calling.own.value?.muted)
        mayUse = true
        calling.mute(false)
        assertEquals(true, rooms.last().speaks)
    }

    @Test
    fun aModeratorMutesAndGivesBack() {
        joined()
        voice(me.copy(mutedBy = "Ben"), Seat(ben))
        assertEquals(listOf("Ben muted you for everyone"), said)
        assertEquals(true, calling.own.value?.muted)
        assertEquals("Ben muted you for everyone", calling.mute(false))
        assertEquals(1, rooms.size)
        voice(me, Seat(ben))
        assertEquals(2, rooms.size, "speaking again takes another pass")
        assertEquals(true, calling.own.value?.muted, "but they turn it on themselves")
        voice(me, Seat(ben), maySpeak = false)
        assertEquals(3, rooms.size)
        assertEquals("You can listen to this call, but not speak in it", calling.mute(false))
        voice(me.copy(soundOffBy = "Ben"), Seat(ben), maySpeak = false)
        assertEquals(0, rooms.last().loud("ben"))
        assertEquals("Ben turned your sound off", calling.silence(false))
    }

    @Test
    fun whoIsTakenOutWhileMutedStaysOut() {
        joined()
        voice(me.copy(mutedBy = "Ben"), Seat(ben))
        val before = core.sent.size
        // Gone from the list, and with them that they were muted.
        voice(Seat(ben))
        voice(Seat(ben), maySpeak = false)
        voice(Seat(ben))
        assertEquals(1, rooms.size, "it was not given back")
        assertEquals(emptyList(), core.sent.drop(before), "and nobody hears that they are in it")
        rooms.last().over.complete(Why.TakenOut)
        assertEquals(Stage.Over, calling.own.value?.stage)
        assertEquals(1, rooms.size)
    }

    @Test
    fun someoneMovesThem() {
        joined()
        voice(me, Seat(ben), moved = MovedTo("e", "later", "Ben"))
        assertEquals(listOf("Ben moved you to later"), said)
        assertEquals("e" to Stage.In, calling.own.value?.let { it.channel to it.stage })
        assertEquals(Screen.Voice("e"), core.followed.last())
        assertTrue(Call.InCall("e") in core.sent)
    }

    @Test
    fun anOrdinaryPhoneCallPausesIt() {
        joined()
        calling.hold(true)
        assertEquals(false, rooms.last().speaks)
        assertEquals(0, rooms.last().loud("ben"))
        assertEquals(false, calling.own.value?.muted, "it comes back as it was")
        calling.hold(false)
        assertEquals(true, rooms.last().speaks)
    }

    @Test
    fun aCallThatBeginsDuringAPhoneCallWaits() {
        phoneCall = true
        joined()
        assertEquals(true, calling.own.value?.held)
        assertEquals(false, rooms.last().speaks)
        calling.hold(false)
        assertEquals(true, rooms.last().speaks)
    }

    @Test
    fun whoIsAloneIsAskedAndThenLeaves() {
        joined()
        tick(1_000)
        voice(me)
        tick(2_000)
        tick(302_000)
        assertEquals(true, calling.own.value?.alone)
        calling.stay()
        tick(303_000)
        assertEquals(false, calling.own.value?.alone)
        tick(663_000)
        assertNull(calling.own.value)
        assertEquals(listOf("You were alone in the call, so Loomis left it"), said)
        val lonely = Lonely(10, 20)
        assertEquals(Lonely.Is.Fine, lonely.count(0, 0))
        assertEquals(Lonely.Is.Asked, lonely.count(0, 10))
        assertEquals(Lonely.Is.Fine, lonely.count(1, 15))
        assertEquals(Lonely.Is.Fine, lonely.count(0, 21))
    }

    @Test
    fun beingAloneIsCountedForEachCall() {
        joined()
        tick(1_000)
        voice(me)
        tick(2_000)
        calling.leave()
        time = 500_000
        calling.join("d", "design", direct = false)
        voice(me, channel = "d")
        tick(501_000)
        assertEquals("d" to false, calling.own.value?.let { it.channel to it.alone })
    }

    @Test
    fun whoWasMovedCanComeBack() {
        joined()
        voice(me, Seat(ben), moved = MovedTo("d", "design", "Ben"))
        assertEquals("d", calling.own.value?.channel)
        calling.join("c", "standup", direct = false)
        assertEquals("c", calling.own.value?.channel, "what was said before is not read again")
        voice(me)
        assertEquals("c", calling.own.value?.channel)
    }

    @Test
    fun whoIsRungIsHeardOf() {
        joined()
        rings(RingWent.Rings)
        rings(RingWent.Declined, said = "In a meeting")
        rings(RingWent.Declined, said = "In a meeting")
        rings(RingWent.Rings)
        rings(RingWent.NoAnswer)
        assertEquals(listOf("Ben declined: In a meeting", "Ben did not answer"), said)
        rings(RingWent.Rings)
        calling.leave()
        assertTrue(Call.StopRing("c") in core.sent)
    }

    @Test
    fun callingSomeone() = runBlocking {
        session(Link.Offline)
        assertNull(calling.call("ben", "Ben Okri"))
        assertEquals("You’re offline. Nobody was called.", said.last())
        session()
        core.notRung = """[{"user":"ben","here":false,"why":"Ben could not be called."}]"""
        assertNull(calling.call("ben", "Ben Okri"))
        assertEquals("Ben could not be called.", said.last())
        assertNull(calling.own.value)
        core.notRung = """[{"user":"ben","here":true,"why":""}]"""
        assertEquals("d", calling.call("ben", "Ben Okri"))
        assertEquals("d" to true, calling.own.value?.let { it.channel to it.direct })
    }

    @Test
    fun someoneNewIsPutIntoTheChannelFirst() = runBlocking {
        joined()
        val new = Invitee(ben, Status(Presence.Online), joins = true)
        val invited = scope.async { calling.invite("c", new) }
        assertFalse(core.sent.any { it is Call.Ring })
        voice(me, invite = listOf(new.copy(joins = false)))
        assertTrue(invited.await())
        assertEquals(Call.Ring("c", listOf("ben")), core.sent.last())
    }

    @Test
    fun answeringTakesTheCall() = runBlocking {
        session()
        core.refusals["AnswerRing"] = "That call is over."
        assertFalse(calling.answer("c", "Ben", direct = true))
        assertEquals("That call is over.", said.last())
        assertNull(calling.own.value)
        core.refusals.clear()
        kept["microphone"] = "off"
        assertTrue(calling.answer("c", "standup", direct = false))
        assertEquals(true, calling.own.value?.muted, "into a channel as last left")
        assertTrue(calling.answer("d", "Ben", direct = true))
        assertEquals(false, calling.own.value?.muted, "to talk with someone")
    }

    @Test
    fun whatHappensIsHeard() {
        joined()
        voice(me, Seat(ben), Seat(Person("cleo", "Cleo", 2)))
        voice(me)
        calling.mute(true)
        calling.mute(true)
        calling.mute(false)
        rings(RingWent.Rings)
        (1..5).forEach { tick(it * 1_000L) }
        calling.leave()
        assertEquals(
            listOf(Blip.Join, Blip.SomeoneJoins, Blip.SomeoneLeaves, Blip.Mute, Blip.Unmute, Blip.Calling, Blip.Calling, Blip.Leave),
            heard,
        )
    }

    @Test
    fun thePhoneTakesItsSoundBackAfterTheSoundOfLeaving() {
        joined()
        plays = CompletableDeferred()
        calling.leave()
        assertEquals(Blip.Leave, heard.last())
        assertEquals(1, rooms.single().hushes, "nobody is heard and nothing said from now on")
        assertFalse(rooms.single().left, "the end of the room would cut the sound")
        val quiet = scope.async { calling.quiet() }
        assertFalse(quiet.isCompleted)
        plays.complete(Unit)
        assertTrue(rooms.single().left)
        assertTrue(quiet.isCompleted)
        assertEquals(1, heard.count { it == Blip.Leave })
    }

    @Test
    fun anEarlierRoomIsWaitedForButNotTheOneInUse() {
        joined()
        plays = CompletableDeferred()
        calling.join("d", "design", direct = false)
        val quiet = scope.async { calling.quiet() }
        assertFalse(quiet.isCompleted)
        plays.complete(Unit)
        assertTrue(quiet.isCompleted)
        assertEquals(listOf(true, false), rooms.map { it.left })
    }

    private val push = Ringing("w", "c", "ben", "Ben Okri", until = 30_000)

    @Test
    fun aRingFromPushIsAnswered() {
        val ringer = Ringer(core, calling, scope, RingBook(), clock = { time })
        ringer.heard(RingPush.Rings(push))
        assertEquals(listOf(push), ringer.rings.value)
        ringer.answer(push)
        assertEquals(emptyList(), ringer.rings.value, "silent at once")
        session()
        assertNull(calling.own.value, "the app has only just started")
        coming("Ben Okri")
        assertEquals("c" to true, calling.own.value?.let { it.channel to it.direct })
        assertTrue(Call.AnswerRing("c", accept = true) in core.sent)
        voice(me, Seat(ben))
        assertEquals("standup" to false, calling.own.value?.let { it.name to it.direct })
        ringer.heard(RingPush.Rings(push.copy(channel = "d")))
        assertTrue(ringer.rings.value.single().soft, "in a call")
    }

    private fun coming(name: String, aheadMs: Long? = null) =
        core.send(Event.Calls(CallsData(listOf(Coming("c", name, ben, push.until, false)), emptyList(), RingsFrom.All, emptyList(), aheadMs)))

    @Test
    fun anInviteFromPushIntoAChannelIsNoDirectCall() {
        kept["microphone"] = "off"
        val ringer = Ringer(core, calling, scope, RingBook(), clock = { time })
        ringer.heard(RingPush.Rings(push))
        ringer.answer(push)
        session()
        coming("standup")
        assertEquals("standup" to false, calling.own.value?.let { it.name to it.direct })
        assertEquals(true, calling.own.value?.muted, "as last left")
    }

    @Test
    fun aWrongClockOnThePhoneChangesNothing() {
        session()
        val ringer = Ringer(core, calling, scope, RingBook(), clock = { time })
        coming("Ben Okri", aheadMs = -60_000)
        ringer.answer(ringer.rings.value.single())
        calling.leave()
        ringer.heard(RingPush.Rings(push.copy(until = push.until - 60_000)))
        assertEquals(emptyList(), ringer.rings.value, "the same ring by push, answered already")
        ringer.heard(RingPush.Rings(push.copy(channel = "d", until = -35_000)))
        assertEquals(listOf(25_000L), ringer.rings.value.map { it.until })
        ringer.heard(RingPush.Stops("d", "ben", -35_000))
        assertEquals(emptyList(), ringer.rings.value)
    }

    @Test
    fun aNotificationOutlivesTheApp() {
        val ringer = Ringer(core, calling, scope, RingBook(), clock = { time })
        ringer.again(push)
        assertEquals(listOf(push), ringer.rings.value)
        time = push.until
        val later = Ringer(core, calling, scope, RingBook(), clock = { time })
        later.again(push)
        assertEquals(emptyList(), later.rings.value)
    }

    @Test
    fun aRingIsDeclinedInItsOwnWorkspace() = runBlocking {
        val ringer = Ringer(core, calling, scope, RingBook(), clock = { time })
        session()
        ringer.heard(RingPush.Rings(push))
        ringer.decline(push, "Later")
        assertEquals(Call.AnswerRing("c", accept = false, "Later"), core.sent.last())
        ringer.decline(push.copy(workspace = "x"))
        assertEquals(Call.DeclineElsewhere("x", "c"), core.sent.last())
        assertEquals(emptyList(), ringer.rings.value)
    }

    @Test
    fun anotherWorkspaceEndsIt() {
        joined()
        session(workspace = "x")
        assertNull(calling.own.value)
        assertTrue(rooms.single().left)
        assertEquals(listOf<Screen>(Screen.Calls), core.followed)
    }
}
