package com.loomis.mobile

import com.loomis.mobile.ui.screens.Sent
import com.loomis.mobile.ui.screens.drawn
import com.loomis.mobile.ui.screens.placeAt
import com.loomis.mobile.ui.screens.waits
import com.loomis.mobile.ui.screens.with
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Block
import com.loomis.mobile.ui.model.CallLine
import com.loomis.mobile.ui.model.CallWent
import com.loomis.mobile.ui.model.ChannelKind
import com.loomis.mobile.ui.model.Chat
import com.loomis.mobile.ui.model.ChatData
import com.loomis.mobile.ui.model.Column
import com.loomis.mobile.ui.model.Comment
import com.loomis.mobile.ui.model.DueGroup
import com.loomis.mobile.ui.model.Message
import com.loomis.mobile.ui.model.Notify
import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.Progress
import com.loomis.mobile.ui.model.ProjectRef
import com.loomis.mobile.ui.model.Shout
import com.loomis.mobile.ui.model.Span
import com.loomis.mobile.ui.model.State
import com.loomis.mobile.ui.model.Status
import com.loomis.mobile.ui.model.StatusCategory
import com.loomis.mobile.ui.model.Task
import com.loomis.mobile.ui.parts.Draft
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.among
import com.loomis.mobile.ui.parts.atMinute
import com.loomis.mobile.ui.parts.callClock
import com.loomis.mobile.ui.parts.civil
import com.loomis.mobile.ui.parts.clockTime
import com.loomis.mobile.ui.parts.daysBetween
import com.loomis.mobile.ui.parts.dueAt
import com.loomis.mobile.ui.parts.endOf
import com.loomis.mobile.ui.parts.fileSize
import com.loomis.mobile.ui.parts.hm
import com.loomis.mobile.ui.parts.line
import com.loomis.mobile.ui.parts.marked
import com.loomis.mobile.ui.parts.moment
import com.loomis.mobile.ui.parts.nextTime
import com.loomis.mobile.ui.parts.pastDay
import com.loomis.mobile.ui.parts.savedMinutes
import com.loomis.mobile.ui.parts.shortDay
import com.loomis.mobile.ui.parts.weekSpan
import com.loomis.mobile.ui.parts.weekdayName
import com.loomis.mobile.ui.screens.Follow
import com.loomis.mobile.ui.screens.Part
import com.loomis.mobile.ui.screens.TaskDraft
import com.loomis.mobile.ui.screens.Way
import com.loomis.mobile.ui.screens.begins
import com.loomis.mobile.ui.screens.channelText
import com.loomis.mobile.ui.screens.keyText
import com.loomis.mobile.ui.screens.label
import com.loomis.mobile.ui.screens.lasted
import com.loomis.mobile.ui.screens.leads
import com.loomis.mobile.ui.screens.mentioned
import com.loomis.mobile.ui.screens.opening
import com.loomis.mobile.ui.screens.placeOf
import com.loomis.mobile.ui.screens.placed
import com.loomis.mobile.ui.screens.present
import com.loomis.mobile.ui.screens.said
import com.loomis.mobile.ui.screens.shoutIn
import com.loomis.mobile.ui.parts.slopes
import com.loomis.mobile.ui.screens.tagAt
import com.loomis.mobile.ui.screens.threaded
import com.loomis.mobile.ui.screens.tomorrowMs
import com.loomis.mobile.ui.screens.wayTo
import com.loomis.mobile.ui.screens.within
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** What the screens work out by themselves. */
class WordsTest {
    private val rohan = Person("r", "Rohan Shrestha", 1)
    private val web = ProjectRef("web", "WEB", "Website", "#6366F1")
    private val columns = listOf("Todo" to 3, "Doing" to 2, "Done" to 0).map { (name, tasks) ->
        val state = State(name, name, StatusCategory.InProgress)
        Column(state, List(tasks) { task("$name$it", state) })
    }

    private fun task(id: String, state: State) = Task(
        id = id, key = "WEB-1", title = id, project = web, state = state, priority = Priority.None, labels = emptyList(),
        dueGroup = DueGroup.Undated, subtasks = Progress(), canEdit = true, canTrack = true, timing = false,
    )

    private fun message(author: Person?, at: Long) = Message(
        id = "$at", author = author, mine = false, text = "Hi", createdMs = at, edited = false, deleted = false, decided = false,
        sending = false, files = emptyList(), reactions = emptyList(), replies = 0, canEdit = false, canDelete = false,
    )

    @Test
    fun aCardLandsWhereItWasDropped() {
        val card = columns[0].tasks.first()
        fun ids(all: List<Column>, at: Int) = all[at].tasks.map { it.id }

        val moved = placed(columns, card, "Doing", 1)
        assertEquals(listOf("Todo1", "Todo2"), ids(moved, 0))
        assertEquals(listOf("Doing0", "Todo0", "Doing1"), ids(moved, 1))
        assertEquals(columns[1].state, moved[1].tasks[1].state)

        assertEquals(ids(columns, 0), ids(placed(columns, card, "Todo", 0), 0))
        assertEquals("Todo0", ids(placed(columns, card, "Todo", 99), 0).last())
        assertEquals(listOf("Todo0"), ids(placed(columns, card, "Done", 0), 2))
        assertEquals(columns, placed(columns, card, "a status removed meanwhile", 0))
    }

    @Test
    fun daysReadAsPeopleSayThem() {
        assertEquals(Triple(1970, 1, 1), civil(0))
        assertEquals(Triple(2024, 2, 29), civil(19_782))
        assertEquals(Triple(1969, 12, 31), civil(-1))
        assertEquals("Saturday", weekdayName(20_813))
        assertEquals("Dec 26", shortDay(20_813, 20_813))
        assertEquals("Jan 7", shortDay(20_825, 20_813))
        assertEquals("Dec 26, 2027", shortDay(21_178, 20_813))
        assertEquals("Dec 26 – Jan 7", daysBetween(20_813, 20_825, 20_813))
        assertEquals("Dec 26", daysBetween(20_813, 20_813, 20_813))
        assertEquals("Dec 21 – 27", weekSpan(20_808, 20_813))
        assertEquals("Dec 28 – Jan 3", weekSpan(20_815, 20_813))
    }

    @Test
    fun aMomentIsToldInLocalTime() {
        val now = 20_813 * 86_400_000L
        val here = Here(20_813, 5, fullDay = false) { it + 20_700_000 }
        assertEquals("Now", moment(now - 59_000, here, now))
        assertEquals("5:44\u00A0am", moment(now - 60_000, here, now))
        assertEquals("5:44", moment(now - 60_000, Here(20_813, 5, true, here.local), now))
        assertEquals("Yesterday", moment(now - 6 * 3_600_000, here, now))
        assertEquals("5:44\u00A0am", moment(now - 60_000, Here(20_812, 5, false, here.local), now), "the workspace is a day behind")
        assertEquals("Dec 24", moment(now - 2 * 86_400_000, here, now))
        assertEquals("12:15\u00A0pm", moment(now + 23_400_000, here, now + 30_000_000))
    }

    @Test
    fun lengthsAndSizesLineUp() {
        assertEquals("0h 05m", hm(5))
        assertEquals("1 KB", fileSize(12))
        assertEquals("412 KB", fileSize(412 * 1024))
        assertEquals("1.8 MB", fileSize(1_887_437))
    }

    @Test
    fun markdownLosesItsSigns() {
        fun plain(text: String) = marked(text, null, Color.Gray, Color.Blue).text
        assertEquals("Drops the state cookie\n\nSteps\n1. Sign out", plain("Drops the `state` cookie\n\n**Steps**\n1. Sign out"))
        assertEquals("Plan\n•  one\n☑  two", plain("## Plan\n- one\n- [x] two"))
        assertEquals("see docs, 2 * 3 * 4 and snake_case_name", plain("see [docs](https://a.b), 2 * 3 * 4 and snake_case_name"))
    }

    @Test
    fun aDraftOutlivesItsSheet() {
        val written = TaskDraft("Call Ada", project = "web", fields = Draft("todo", Priority.High, "ada", setOf("bug"), 9))
        assertEquals(TaskDraft(project = "mob", fields = Draft(assignee = "me", due = 5)), written.copy(title = " ").opened("mob", "me", 5))
        assertEquals(written, written.opened(null, "me", 5))
        assertEquals(written, written.opened("web", "me", 5))
        assertEquals(written.copy(project = "mob", fields = Draft(priority = Priority.High, assignee = "ada", due = 9)), written.opened("mob", "me", 5))
        assertEquals(written, LoomisJson.decodeFromString(TaskDraft.serializer(), LoomisJson.encodeToString(TaskDraft.serializer(), written)))
    }

    @Test
    fun aStoppedTimerSaysWhatTheServerKeeps() {
        assertEquals(null, savedMinutes(0, 59_999))
        assertEquals(1, savedMinutes(0, 89_999))
        assertEquals(2, savedMinutes(0, 90_000))
        assertEquals(72, savedMinutes(0, 72 * 60_000L))
    }

    @Test
    fun namesOfThingsHoldOnlyWhatTheyMay() {
        assertEquals("WEB2", keyText("web-2 "))
        assertEquals(10, keyText("abcdefghijklm").length)
        assertEquals("client-acme", channelText("Client Acme!"))
    }

    @Test
    fun messagesOfOnePersonStandTogether() {
        val first = message(rohan, 0)
        assertTrue(begins(first, null))
        assertFalse(begins(message(rohan, 60_000), first))
        assertTrue(begins(message(null, 60_000), first))
        assertTrue(begins(message(rohan, 31 * 60_000), first))
        assertFalse(begins(message(rohan, 7 * 60_000), first))
        assertTrue(begins(message(rohan, 7 * 60_000 + 1), first))
        assertTrue(begins(message(rohan, 60_000), first.copy(event = "Rohan pinned a message")))
    }

    @Test
    fun aMessageIsFoundWhereTheListDrawsIt() {
        val chat = Chat("c", ChannelKind.Public, "general", "", people = 3, unread = 0, notify = Notify.All)
        val data = ChatData(chat, messages = listOf(message(rohan, 1), message(rohan, 2), message(rohan, 3)), loaded = true, older = false, typing = emptyList(), people = emptyList(), canPost = true)
        assertEquals(0, data.placeOf("3"))
        assertEquals(2, data.placeOf("1"))
        assertEquals(3, data.copy(typing = listOf("Mina")).placeOf("1"))
        assertNull(data.placeOf("9"))
        // Above the answers stand the line that counts them and the message they answer.
        assertEquals(4, data.copy(root = message(rohan, 0)).placeOf("0"))
        assertEquals(5, data.copy(root = message(rohan, 0), older = true).placeOf("0"))
    }

    @Test
    fun aTextTellsEveryoneOnlyWhenItSaysSo() {
        assertEquals(Shout.Everyone, shoutIn("@everyone the build is out"))
        assertEquals(Shout.Here, shoutIn("lunch? (@here)"))
        assertEquals(Shout.Everyone, shoutIn("@here and @everyone"))
        assertNull(shoutIn("write to a@here.com"))
        assertNull(shoutIn("@hereafter"))
        assertNull(shoutIn("everyone"))
    }

    @Test
    fun aLinkThatSaysSomethingElseAsksFirst() {
        assertFalse(Follow.Address("https://loomis.app/", "https://loomis.app").asks)
        assertFalse(Follow.Address("mailto:a@b.c", "a@b.c").asks)
        assertTrue(Follow.Address("https://evil.example", "https://loomis.app").asks)
        assertTrue(Follow.Address("https://evil.example", "the plan").asks)
    }

    @Test
    fun aLinkIsComparedWithAllOfItsWords() {
        val bad = "https://evil.example"
        val spans = listOf(
            Span("See "),
            Span(bad, bold = true, link = bad),
            Span(" is https://loomis.app", link = bad),
            Span("https://loomis.app", link = "https://loomis.app"),
            Span("."),
        )
        assertEquals("$bad is https://loomis.app", spans.label(1))
        assertEquals(spans.label(1), spans.label(2))
        assertEquals("https://loomis.app", spans.label(3))
        val leads = listOf(Block.Text(spans)).leads()
        assertEquals(listOf("$bad is https://loomis.app", "https://loomis.app"), leads.map { it.first })
        assertEquals(listOf(true, false), leads.map { (it.second as Follow.Address).asks })
    }

    @Test
    fun whatIsHiddenIsNotNamedAmongTheLinks() {
        val hidden = Span("https://loomis.app", hidden = true, link = "https://loomis.app")
        val items = Block.Items(null, listOf(listOf(Span("LOO-1", task = "t")), listOf(hidden)))
        assertEquals(listOf<Pair<String, Follow>>("LOO-1" to Follow.Task("t")), listOf(items).leads())
    }

    @Test
    fun aChatThatIsOpenIsNotOpenedAgain() {
        val chat = Screen.Chat("c")
        assertEquals(Way.Page, wayTo(chat, null, null))
        assertEquals(Way.Stay, wayTo(chat, null, chat))
        assertEquals(Way.Jump, wayTo(chat, "m", chat))
        assertEquals(Way.Page, wayTo(chat, "m", Screen.Chat("c", "thread")))
        assertEquals(Way.Page, wayTo(Screen.Chat("other"), "m", chat))
    }

    @Test
    fun quietEndsAtEightTheNextMorning() {
        val nepal = { ms: Long -> ms + 20_700_000 }
        val here = Here(20_813, 5, fullDay = false, nepal)
        // Late in the evening, and just after midnight.
        listOf(23L, 0L).forEach { hour ->
            val now = 20_813 * 86_400_000L + hour * 3_600_000 - 20_700_000
            assertEquals("tomorrow, 8:00\u00A0am", endOf(tomorrowMs(now, nepal), here, now))
        }
        val now = 20_813 * 86_400_000L
        assertEquals("6:45\u00A0am", endOf(now + 3_600_000, here, now))
        assertEquals("Dec 28, 5:45\u00A0am", endOf(now + 2 * 86_400_000, here, now))
    }

    @Test
    fun aStatusSaysUntilWhenAndSinceWhen() {
        // Seven in the morning in UTC, on day 20 813.
        val now = 20_813 * 86_400_000L + 7 * 3_600_000
        val here = Here(20_813, 7, fullDay = true) { it }
        fun said(status: Status) = status.line(here, now)
        assertEquals("Online", said(Status(Presence.Online)))
        assertEquals("In a call", said(Status(Presence.InCall)))
        assertEquals("Away · Lunch", said(Status(Presence.Away, text = "Lunch")))
        assertEquals("Do not disturb until 15:00", said(Status(Presence.DoNotDisturb, untilMs = now + 8 * 3_600_000)))
        assertEquals("Do not disturb until tomorrow, 8:00", said(Status(Presence.DoNotDisturb, untilMs = now + 25 * 3_600_000)))
        assertEquals("Offline", said(Status(Presence.Offline)))
        assertEquals("Last seen just now", said(Status(Presence.Offline, lastSeenMs = now - 30_000)))
        assertEquals("Last seen at 5:00", said(Status(Presence.Offline, lastSeenMs = now - 2 * 3_600_000)))
        assertEquals("Last seen yesterday", said(Status(Presence.Offline, lastSeenMs = now - 20 * 3_600_000)))
    }

    @Test
    fun aTimeAlreadyPastIsTomorrows() {
        val now = 20_813 * 86_400_000L + 7 * 3_600_000 + 1234
        val here = Here(20_813, 7, fullDay = true) { it }
        assertEquals(20_813 * 86_400_000L + 15 * 3_600_000, nextTime(15 * 60, here, now))
        assertEquals(20_814 * 86_400_000L + 6 * 3_600_000, nextTime(6 * 60, here, now))
        assertEquals(20_814 * 86_400_000L, atMinute(0, 1, here, now))
    }

    @Test
    fun aSignBeforeTheCursorAsksForNames() {
        assertEquals("@", tagAt("@"))
        assertEquals("@ro", tagAt("Hi @ro"))
        assertEquals("#WEB-1", tagAt("see #WEB-1"))
        assertNull(tagAt("a@b"))
        assertNull(tagAt("@ro "))
        assertEquals(":roc", tagAt("Out now :roc"))
        assertNull(tagAt("so :r"))
        assertNull(tagAt("at 10:30"))
        assertNull(tagAt("https://loomis"))
    }

    @Test
    fun aMentionOpensWithWhatItAsks() {
        assertEquals("Can you review it before Monday?" to "It blocks the beta build.", opening("@Asha can you review it before Monday? It blocks the beta build."))
        assertEquals("v2.1 is out" to "", opening("v2.1 is out").let { (first, more) -> first.replaceFirstChar { it.lowercase() } to more })
    }

    @Test
    fun aTextNamesWhoItMeans() {
        val other = Person("s", "Rohan Karki", 2)
        val mina = Person("m", "Mina Tamang", 3)
        val all = listOf(rohan, other, mina)
        assertEquals(listOf("s", "m"), mentioned("@Rohan and @mina, look", all, listOf("s")))
        assertEquals(emptyList(), mentioned("@Rohan look", all, emptyList()))
        assertEquals(listOf("s", "r", "r"), mentioned("@Rohan, @Rohan and @Rohan", all, listOf("s", "r")))
        assertEquals(emptyList(), mentioned("Mina look", all, listOf("m")))
    }

    @Test
    fun aFirstNameIsEnoughUntilTwoShareIt() {
        val mina = Person("m", "Mina Tamang", 3)
        val all = listOf(rohan, Person("s", "Rohan Karki", 2), mina)
        assertEquals("Rohan Shrestha", rohan.among(all))
        assertEquals("Mina", mina.among(all))
    }

    @Test
    fun repliesStandUnderWhatTheyAnswer() {
        fun comment(id: String, parent: String?) = Comment(id, null, parent, id, 0, edited = false, deleted = false, emptyList())
        val all = listOf(comment("a", null), comment("b", null), comment("c", "a"), comment("d", "gone"))
        assertEquals(listOf("a", "c", "b", "d"), threaded(all).map { it.id })
    }

    @Test
    fun theLineNeverSwingsPastItsPoints() {
        assertEquals(listOf(1f, 1f, 1f), slopes(listOf(Offset(0f, 0f), Offset(1f, 1f), Offset(2f, 2f))))
        val hill = slopes(listOf(Offset(0f, 0f), Offset(1f, 4f), Offset(2f, 4f), Offset(3f, 1f)))
        assertEquals(0f, hill[1])
        assertEquals(0f, hill[2])
        assertEquals(listOf(0f), slopes(listOf(Offset(0f, 3f))))
    }

    @Test
    fun aDueTimeFollowsItsDay() {
        val here = Here(20_813, 5, fullDay = false) { it }
        assertEquals("Today, 5:00\u00A0pm", dueAt(20_813, 1_020, here))
        assertEquals("Tomorrow, 12:05\u00A0am", dueAt(20_814, 5, here))
        assertEquals("Tomorrow", dueAt(20_814, null, here))
        assertEquals("17:30", clockTime(1_050, fullDay = true))
        assertEquals("12:00\u00A0pm", clockTime(720, fullDay = false))
    }

    @Test
    fun aCallSaysHowItWent() {
        val rohan = Person("r", "Rohan Shrestha", 0)
        val all = listOf(rohan, Person("m", "Mina Tamang", 1), Person("a", "Asha Gurung", 2), Person("k", "Kiran Basnet", 3))
        val runs = CallLine(CallWent.Runs, 0, people = all.take(1))
        assertEquals("Rohan started a call", runs.said(rohan, false, 1))
        assertEquals("You started a call · 3 people", runs.said(rohan, true, 3))
        val over = CallLine(CallWent.Over, 0, metMs = 60_000, endedMs = 25 * 60_000, people = all)
        assertEquals("Call · 24 minutes · Rohan, Mina, Asha and 1 more", over.said(rohan, false, 0))
        assertEquals("Call · 24 minutes", over.said(rohan, false, 0, named = false))
        assertEquals("Nobody is in it", emptyList<Person>().present())
        assertEquals("Rohan, Mina, Asha and 1 more", all.present())
        assertEquals(listOf("0:05", "2:03", "12:00", "1:05:09"), listOf(5L, 123, 720, 3_909).map(::callClock))
        assertEquals(listOf("Today", "Yesterday"), listOf(20_813, 20_812).map { pastDay(it, 20_813) })
        val missed = CallLine(CallWent.Missed, 0, people = all.take(1))
        assertEquals("Missed call from Rohan", missed.said(rohan, false, 0))
        assertEquals("Nobody answered your call", missed.said(rohan, true, 0))
        assertEquals("Missed call from Former member", missed.said(null, false, 0))
        assertEquals(listOf("less than a minute", "1 minute", "1 h", "2 h 5 min"), listOf(-1L, 60_000, 3_600_000, 7_500_000).map(::lasted))
    }

    @Test
    fun theListHasThePartsOfTheDesktop() {
        fun chat(name: String, kind: ChannelKind, voice: Boolean = false) = Chat(name, kind, name, "", people = 2, unread = 0, notify = Notify.All, voice = voice)
        val all = listOf(
            chat("Rohan", ChannelKind.Direct), chat("website", ChannelKind.Public), chat("standup", ChannelKind.Private, voice = true),
            chat("Asha", ChannelKind.Direct), chat("Client", ChannelKind.Client),
        )
        assertEquals(listOf("Client", "website"), all.within(Part.Channels).map { it.name })
        assertEquals(listOf("standup"), all.within(Part.Voice).map { it.name })
        assertEquals(listOf("Rohan", "Asha"), all.within(Part.Direct).map { it.name }, "who wrote last comes first")
    }

    private fun List<Column>.names() = map { column -> column.tasks.map { it.id } }

    @Test
    fun aSecondCardGoesOnFromWhereTheFirstWentTo() {
        val first = Sent(columns[0].tasks[0], "Doing", 0)
        val second = Sent(columns[0].tasks[1], "Doing", 1)
        assertEquals(listOf(listOf("Todo2"), listOf("Todo0", "Todo1", "Doing0", "Doing1"), emptyList()), columns.with(listOf(first, second)).names())
        assertEquals(listOf(listOf("Todo0", "Todo2"), listOf("Doing0", "Todo1", "Doing1"), emptyList()), columns.with(listOf(second)).names(), "only the one that failed goes back")
    }

    @Test
    fun aCardStaysOnItsWayUntilTheServersColumnsHaveIt() {
        val moves = Sent(columns[0].tasks[0], "Doing", 0)
        val orders = Sent(columns[1].tasks[0], "Doing", 1)
        val sent = listOf(moves, orders)
        assertEquals(sent, columns.waits(sent), "columns that came for another reason")
        assertEquals(listOf(orders), columns.with(listOf(moves)).waits(sent))
        orders.answered = true
        assertEquals(listOf(moves), columns.waits(sent))
    }

    @Test
    fun aCardDroppedBelowTheLastOneDrawnIsNotHidden() {
        val middles = listOf(10f, 20f, 30f, null, null)
        assertEquals(0, placeAt(middles, 5f))
        assertEquals(2, placeAt(middles, 25f))
        assertEquals(3, placeAt(middles, 99f))
        assertEquals(2, placeAt(listOf(null, null), 99f), "a folded column draws none: to its end")
        assertEquals(0, placeAt(emptyList(), 99f))
        assertEquals(16, drawn(15, held = 15, landing = false))
        assertEquals(16, drawn(15, held = 15, landing = true), "it stays in sight where it landed")
        assertEquals(15, drawn(15, held = 3, landing = true))
        assertEquals(15, drawn(15, held = null, landing = false))
    }
}
