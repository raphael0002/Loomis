package com.loomis.mobile

import com.loomis.mobile.core.RingBook
import com.loomis.mobile.core.RingPush
import com.loomis.mobile.core.Ringing
import com.loomis.mobile.core.ringPush
import com.loomis.mobile.ui.model.Coming
import com.loomis.mobile.ui.model.Person
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue

class RingBookTest {
    private val w = "01a2b3cb-f0ff-76ce-852c-b55b73587d07"
    private val c = "01a2b3cb-f0ff-76ce-852c-b55b73587d08"
    private val u = "01a2b3cb-f0ff-76ce-852c-b55b73587d09"
    private val v = "01a2b3cb-f0ff-76ce-852c-b55b73587d0a"
    private val now = 1_000_000L
    private val push = mapOf("kind" to "ring", "workspace" to w, "channel" to c, "user" to u, "until" to "${now + 30_000}", "by" to "Aisha")
    private val ring = Ringing(w, c, u, "Aisha", until = now + 30_000)

    @Test
    fun pushIsReadOnlyWithProperIds() {
        assertEquals(RingPush.Rings(ring), ringPush(push))
        assertEquals(RingPush.Stops(c, u, now + 30_000), ringPush(push - "by" + ("kind" to "ring_stop")))
        assertEquals("Someone", (ringPush(push - "by") as RingPush.Rings).ring.by)
        listOf("workspace", "channel", "user", "until").forEach { key ->
            assertNull(ringPush(push - key), key)
            assertNull(ringPush(push + (key to "x")), key)
        }
        assertNull(ringPush(push + ("kind" to "message")))
    }

    @Test
    fun aRingEndsByItself() {
        val book = RingBook()
        assertTrue(book.ring(ring, now))
        assertFalse(book.ring(ring, now), "told twice it is one")
        assertEquals(listOf(ring), book.now(now + 29_999))
        assertEquals(emptyList(), book.now(now + 30_000))
        assertFalse(book.ring(ring, now + 30_000), "older than its end")
        // The server's clock runs far ahead.
        assertTrue(book.ring(ring.copy(until = now + 9_000_000), now + 40_000))
        assertEquals(emptyList(), book.now(now + 70_000))
    }

    @Test
    fun aStopThatComesFirstIsRemembered() {
        var kept = emptySet<String>()
        RingBook { kept = it }.stop(c, u, ring.until, now)
        // The app was closed in between.
        val book = RingBook(kept) { kept = it }
        assertFalse(book.ring(ring, now + 500))
        assertTrue(book.ring(ring.copy(user = v), now + 500), "another caller")
        assertFalse(book.ring(ring.copy(until = ring.until + 20_000), now + 500), "one ring at a time in a channel")
        book.stop(c, v, ring.until, now + 600)
        assertTrue(book.ring(ring.copy(until = ring.until + 20_000), now + 700), "a later call")
        book.stop("x", "y", now + 90_000, now + 60_000)
        assertEquals(setOf("x y ${now + 90_000}"), kept, "what is over is forgotten")
        assertTrue(RingBook(setOf("odd", "a b c")).ring(ring, now))
    }

    @Test
    fun aStopEndsOnlyItsOwnRing() {
        val book = RingBook()
        book.ring(ring, now)
        book.stop(c, v, ring.until, now)
        book.stop(c, u, ring.until - 20_000, now)
        assertEquals(1, book.now(now).size, "someone else's, and an older one")
        book.stop(c, u, ring.until, now)
        assertEquals(emptyList(), book.now(now))
    }

    private fun coming(soft: Boolean = false, until: Long = ring.until + 300) = Coming(c, "Aisha", Person(u, "Aisha", 0), until, soft)

    @Test
    fun pushAndTheOpenAppAreOneRing() {
        val book = RingBook()
        // Push was faster: the app not knowing it yet ends nothing.
        book.ring(ring, now)
        book.told(w, emptyList(), now)
        assertEquals(1, book.now(now).size)
        book.told(w, listOf(coming(soft = true)), now)
        assertEquals(listOf(true), book.now(now).map { it.soft })
        // Answered elsewhere, and push comes late.
        book.told(w, emptyList(), now + 100)
        assertEquals(emptyList(), book.now(now + 100))
        assertFalse(book.ring(ring, now + 200))
    }

    @Test
    fun whatIsAnsweredHereRingsNoMore() {
        val book = RingBook()
        book.told(w, listOf(coming()), now)
        book.done(w, c, now)
        assertEquals(emptyList(), book.now(now))
        // The app still shows it until the server has answered.
        book.told(w, listOf(coming()), now)
        assertEquals(emptyList(), book.now(now))
        assertFalse(book.ring(ring, now))
    }
}
