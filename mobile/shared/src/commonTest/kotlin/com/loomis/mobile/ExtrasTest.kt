package com.loomis.mobile

import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Extra
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.ui.model.FoundMessage
import com.loomis.mobile.ui.model.FoundMessages
import com.loomis.mobile.ui.model.Piece
import com.loomis.mobile.ui.model.Place
import com.loomis.mobile.ui.model.Poll
import com.loomis.mobile.ui.model.PollChoice
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.msAt
import com.loomis.mobile.ui.screens.Narrow
import com.loomis.mobile.ui.screens.Sieve
import com.loomis.mobile.ui.screens.LONGEST_VOICE_MS
import com.loomis.mobile.ui.screens.askedBy
import com.loomis.mobile.ui.screens.atText
import com.loomis.mobile.ui.screens.likelyMoments
import com.loomis.mobile.ui.screens.line
import com.loomis.mobile.ui.screens.namesOf
import com.loomis.mobile.ui.screens.note
import com.loomis.mobile.ui.screens.voiceClock
import com.loomis.mobile.ui.screens.withRoom
import com.loomis.mobile.ui.model.ChannelKind
import com.loomis.mobile.ui.model.Chat
import com.loomis.mobile.ui.model.Kin
import com.loomis.mobile.ui.model.Notify
import com.loomis.mobile.ui.parts.ownName
import com.loomis.mobile.ui.parts.withOwn
import com.loomis.mobile.ui.screens.Slash
import com.loomis.mobile.ui.screens.of
import com.loomis.mobile.ui.screens.outside
import com.loomis.mobile.ui.screens.slashes
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertNull

/** What came to the chats later. */
class ExtrasTest {
    /** Five and three quarter hours ahead, as in Nepal. */
    private val here = Here(20_000, 9, false) { it + 345 * 60_000 }

    private fun json(call: Extra) = LoomisJson.encodeToString(Call.serializer(), call)

    @Test
    fun aSieveIsTypedToo() {
        assertEquals(Sieve.From to "invoice ", askedBy("invoice from:"))
        assertEquals(Sieve.In to "", askedBy("IN: "))
        assertEquals(Sieve.Files to "a ", askedBy("a has:files"))
        assertEquals(Sieve.Before to "", askedBy("before:"))
        assertNull(askedBy("invoice from"))
        assertNull(askedBy(""))
    }

    @Test
    fun aDayBeginsAtMidnightOnThisClock() {
        val midnight = msAt(20_000, 0, here)
        assertEquals(0, here.local(midnight).mod(86_400_000L))
        assertEquals(20_000L, here.local(midnight).floorDiv(86_400_000L))
        assertEquals(midnight + 9 * 3_600_000L, msAt(20_000, 540, here))
    }

    @Test
    fun aDayIsRightAroundAChangeOfTheClock() {
        // One hour ahead until noon of day 100, then two.
        val turn = 100 * 86_400_000L + 12 * 3_600_000L
        val turning = Here(100, 9, true) { it + if (it < turn) 3_600_000L else 7_200_000L }
        assertEquals(100 * 86_400_000L, turning.local(msAt(100, 0, turning)))
        assertEquals(101 * 86_400_000L, turning.local(msAt(101, 0, turning)))
    }

    @Test
    fun aSearchSaysOnlyWhatNarrowsIt() {
        assertEquals("""{"t":"SearchMessages","text":"inv"}""", json(Narrow().asks("inv", here)))
        val all = Narrow("u", "c", true, 20_000).asks("inv", here, 50)
        assertEquals("""{"t":"SearchMessages","text":"inv","channel":"c","from":"u","files":true,"beforeMs":${msAt(20_000, 0, here)},"skip":50}""", json(all))
    }

    @Test
    fun aSearchSaysHowItWent() {
        assertEquals("Looking through every message…", null.note(asking = true))
        assertNull(null.note(asking = false))
        assertEquals("Type a little more to look through every message.", FoundMessages(idle = true).note(false))
        assertEquals("No connection. These are the messages on this phone.", FoundMessages(offline = true).note(false))
        assertEquals("Nothing found.", FoundMessages().note(false))
        assertNull(FoundMessages(listOf(FoundMessage(Place("c", "talk"), null, listOf(Piece("a")), 0))).note(false))
    }

    @Test
    fun aPollSaysHowItStands() {
        val poll = Poll(listOf(PollChoice("Rice", 1), PollChoice("Noodles")), voters = 1, endsMs = msAt(20_001, 540, here))
        assertEquals("1 person voted · Ends tomorrow at 9:00\u00A0am", poll.line(true, here))
        assertEquals("No votes yet · Choose as many as you like · Names are hidden", Poll(poll.choices, many = true, secret = true).line(true, here))
        assertEquals("3 people voted · Ended", Poll(poll.choices, many = true, voters = 3).line(false, here))
    }

    @Test
    fun whoChoseItStaysShort() {
        assertEquals("", namesOf(emptyList()))
        assertEquals("You", namesOf(listOf("You")))
        assertEquals("You and Ada", namesOf(listOf("You", "Ada")))
        assertEquals("You, Ada and Ben", namesOf(listOf("You", "Ada", "Ben")))
        assertEquals("You, Ada and 2 more", namesOf(listOf("You", "Ada", "Ben", "Cat")))
    }

    @Test
    fun thereIsAlwaysRoomForOneMoreAnswer() {
        assertEquals(listOf("", ""), listOf("", "").withRoom())
        assertEquals(listOf("a", ""), listOf("a", "").withRoom())
        assertEquals(listOf("a", "b", ""), listOf("a", "b").withRoom())
        assertEquals(listOf("a", "", "c", ""), listOf("a", "", "c", "", "").withRoom())
        assertEquals(10, List(10) { "x" }.withRoom().size)
    }

    @Test
    fun aVoteIsWrittenAsTheCoreReadsIt() {
        assertEquals("""{"t":"Vote","id":"m","option":2}""", json(Extra.Vote("m", 2)))
        assertEquals("""{"t":"PostPoll","channel":"c","question":"Q","options":["a","b"]}""", json(Extra.PostPoll("c", null, "Q", listOf("a", "b"))))
    }

    @Test
    fun laterIsOneOfAFewMoments() {
        // A Friday at noon.
        val now = msAt(20_000, 720, here)
        assertEquals(
            listOf("In 1 hour" to now + 3_600_000, "In 3 hours" to now + 10_800_000, "Tomorrow at 9:00\u00A0am" to msAt(20_001, 540, here), "Monday at 9:00\u00A0am" to msAt(20_003, 540, here)),
            likelyMoments(now, here),
        )
        val sunday = Here(20_002, 9, false, here.local)
        assertEquals(3, likelyMoments(msAt(20_002, 720, sunday), sunday).size, "tomorrow is Monday")
        assertEquals("tomorrow at 9:00\u00A0am", atText(msAt(20_001, 540, here), here))
    }

    @Test
    fun whatWaitsIsWrittenAsTheCoreReadsIt() {
        assertEquals("""{"t":"SendLater","channel":"c","text":"hi","mentions":[],"atMs":5}""", json(Extra.SendLater("c", null, "hi", emptyList(), 5)))
        assertEquals("""{"t":"MoveLater","id":"w","atMs":5}""", json(Extra.MoveLater("w", 5)))
        assertEquals("""{"t":"Remind","id":"m"}""", json(Extra.Remind("m")))
        assertEquals("""{"t":"Remind","id":"m","atMs":5}""", json(Extra.Remind("m", 5)))
    }

    @Test
    fun aSpokenMessageSaysItsLength() {
        assertEquals("0:07", voiceClock(7_900))
        assertEquals("5:00", voiceClock(LONGEST_VOICE_MS))
    }

    private fun chat(id: String) = Chat(id, ChannelKind.Public, id, "", people = 2, unread = 0, notify = Notify.All)

    @Test
    fun aChatStandsInItsGroupOnly() {
        val chats = listOf("a", "b", "c").map(::chat)
        val groups = listOf(Kin(null, "Favourites", listOf("c", "gone", "a")), Kin("g", "Work", emptyList()))
        assertEquals(listOf("c", "a"), groups[0].of(chats).map { it.id }, "in the order it was given")
        assertEquals(listOf("b"), chats.outside(groups).map { it.id })
        assertEquals("""{"t":"MoveToGroup","channel":"c"}""", json(Extra.MoveToGroup("c", null)))
    }

    @Test
    fun theWorkspacesOwnEmojiAreFoundInWords() {
        val own = mapOf("party_cat" to "p", "ab" to "q")
        assertEquals(listOf("go " to null, ":party_cat:" to "party_cat", "!" to null), "go :party_cat:!".withOwn(own))
        assertEquals(listOf(":no" to null, ":ab:" to "ab"), ":no:ab:".withOwn(own), "one colon ends a word and begins the next")
        assertEquals(listOf(":ab:" to "ab", ":ab:" to "ab"), ":ab::ab:".withOwn(own))
        assertEquals(listOf(":gone: at 10:30" to null), ":gone: at 10:30".withOwn(own))
        assertEquals(listOf(":ab:" to null), ":ab:".withOwn(emptyMap()))
        assertEquals(emptyList(), "".withOwn(own))
        assertEquals("ab", ownName(":ab:"))
        assertNull(ownName("\uD83D\uDE00"))
    }

    @Test
    fun aSlashIsACommandOnlyByItself() {
        assertEquals(Slash.entries.toList(), slashes("/"))
        assertEquals(listOf(Slash.Poll), slashes("/P"))
        assertEquals(listOf(Slash.Remind), slashes("/remind"))
        listOf("", "/x", "/task now", "1/2", "/usr/bin", " /task").forEach { assertEquals(emptyList(), slashes(it), it) }
    }
}
