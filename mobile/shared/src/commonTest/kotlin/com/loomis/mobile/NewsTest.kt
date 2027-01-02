package com.loomis.mobile

import com.loomis.mobile.core.Spot
import com.loomis.mobile.core.Target
import com.loomis.mobile.core.link
import com.loomis.mobile.core.news
import com.loomis.mobile.core.target
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class NewsTest {
    private val w = "01a2b41b-add4-76ee-967d-ebe6f12a4930"
    private val i = "01a2b41b-add5-71c2-b020-99ff7da220dc"
    private val c = "81a2b41b-add5-71c2-b020-99ff7da220dc"
    private val m = "01a2b41b-add5-71c2-b020-9a06ae315d9d"
    private val task = mapOf("id" to m, "workspace" to w, "by" to "Ada", "task" to "WEB-12", "issue" to i, "project" to c)
    private val chat = mapOf("id" to m, "workspace" to w, "by" to "Ada", "channel" to c, "message" to m)

    private val week = mapOf("id" to m, "workspace" to w, "by" to "Ada", "user" to c, "week" to "20808")

    /** Renews on 2027-01-09. */
    private val paid = mapOf("id" to m, "workspace" to w, "project" to c, "subscription" to i, "day" to "20827")

    private fun said(data: Map<String, String>, kind: String) = news(data + ("kind" to kind))?.text

    @Test
    fun everyKindHasItsWords() {
        assertEquals("Ada mentioned you in WEB-12", said(task, "mention"))
        assertEquals("Ada assigned you WEB-12", said(task, "assigned"))
        assertEquals("Ada mentioned you in a chat", said(chat, "mention"))
        assertEquals("New reply from Ada", said(chat, "reply"))
        assertEquals("Ada wrote to you and others in a chat", said(chat + ("shout" to "true"), "message"))
        assertEquals("New message from Ada", said(chat, "message"))
        assertEquals("Your reminder about a message from Ada", said(chat + ("reminder" to "true"), "message"))
        assertEquals("Your reminder about a message", said(chat - "by" + ("reminder" to "true"), "message"))
        assertEquals("Missed call from Ada", said(chat, "missed_call"))
        assertEquals("WEB-12 was assigned to you", said(task - "by", "assigned"))
        assertEquals("You were mentioned in WEB-12", said(task - "by", "mention"))
        assertEquals("New message", said(chat - "by", "message"))
        assertEquals("Ada commented on WEB-12", said(task, "comment"))
        assertEquals("Ada moved WEB-12", said(task, "moved"))
        assertEquals("Pull request merged for WEB-12", said(task - "by", "pull_merged"))
        assertEquals("Ada sent a week for approval", said(week, "week_submitted"))
        assertEquals("Ada sent back your week", said(week, "week_rejected"))
        assertEquals("Your week was approved", said(week - "by", "week_approved"))
    }

    @Test
    fun aRenewalIsNamedOnlyByWhatThePhoneKnows() {
        val due = paid + ("kind" to "renewal")
        val known = { id: String -> "Figma".takeIf { id == i } }
        assertEquals("Figma renews on Jan 9", news(due, known)?.text)
        assertEquals("Figma renews soon", news(due - "day", known)?.text)
        assertEquals("A subscription renews soon", news(due)?.text)
        assertEquals("A subscription renews soon", news(due + ("subscription" to c), known)?.text)
        // Names never travel with the push: one that comes is not believed.
        assertEquals("A subscription renews soon", news(due + ("name" to "Evil"))?.text)
    }

    @Test
    fun aRenewalOpensTheSubscriptionsOfItsProject() {
        assertEquals(Target(w, subscriptions = c), news(paid + ("kind" to "renewal"))?.about)
        assertEquals(Target(w, subscriptions = c), target(w, subscriptions = c))
        assertNull(target(w, subscriptions = "../etc"))
        assertNull(target(w, task = i, subscriptions = c))
        assertNull(news(paid - "project" + ("kind" to "renewal")))
    }

    @Test
    fun aTapOpensWhatItIsAbout() {
        val mention = news(task + ("kind" to "mention"))!!
        assertEquals(Target(w, task = i), mention.about)
        assertFalse(mention.chat)
        val reply = news(chat + mapOf("kind" to "reply", "thread" to i))!!
        assertEquals(Target(w, channel = c, thread = i), reply.about)
        assertTrue(reply.chat)
        assertEquals(Target(w, spot = Spot.Approvals), news(week + ("kind" to "week_submitted"))?.about)
        assertEquals(Target(w, spot = Spot.Timesheet, day = 20808), news(week + ("kind" to "week_approved"))?.about)
        assertEquals(Target(w, spot = Spot.Timesheet, day = 20808), target(w, spot = "timesheet", day = 20808))
    }

    @Test
    fun aLinkNamesOnePlaceInThisExactForm() {
        assertEquals(Target(w, channel = w), link("loomis://open/$w/channel-$w"))
        assertEquals(null, link("loomis://open/$w/channel-general"))
        assertEquals(Target(w, key = "WEB-12"), link("loomis://open/$w/WEB-12"))
        assertEquals(Target(w, key = "A2-1"), link("loomis://open/${w.uppercase()}/A2-1/"))
        Spot.entries.forEach { assertEquals(Target(w, spot = it), link("loomis://open/$w/${it.word}")) }
        val not = listOf(
            "loomis://open/$w", "loomis://open/$w/", "loomis://open/$w/settings", "loomis://open/$w/web-12", "loomis://open/$w/WEB-",
            "loomis://open/$w/WEB-99999999999", "loomis://open/acme/inbox", "loomis://open/$w/inbox?x=1", "loomis://open/$w/inbox/chat",
            "loomis://close/$w/inbox", "https://open/$w/inbox", " loomis://open/$w/inbox", "loomis://open/$w/inbox\n",
        )
        not.forEach { assertNull(link(it), it) }
    }

    @Test
    fun whatThisAppDoesNotKnowIsSkipped() {
        assertNull(said(task, "sprint_ended"))
        assertNull(news(task))
        assertNull(said(task - "issue", "assigned"))
        assertNull(said(chat - "workspace", "message"))
        // Another app can start this one with anything.
        assertNull(target(w, task = "no id"))
        assertNull(target(w))
        assertNull(target(w, spot = "settings"))
        assertNull(target(w, task = i, spot = "inbox"))
    }
}
