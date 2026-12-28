package com.loomis.mobile.core

import com.loomis.mobile.ui.model.Coming
import kotlin.math.abs

/** A call that rings on this phone. Two rings into the same channel are one. */
data class Ringing(
    val workspace: String,
    val channel: String,
    val user: String,
    val by: String,
    /** The channel's name when it is not a direct call. */
    val into: String? = null,
    val until: Long,
    val soft: Boolean = false,
) {
    val place: Pair<String, String> get() = workspace to channel
}

/** What push says about a ring. */
sealed interface RingPush {
    data class Rings(val ring: Ringing) : RingPush
    data class Stops(val channel: String, val user: String, val until: Long) : RingPush
}

/** Null unless it is about a ring, with proper ids: it comes from outside the app. */
fun ringPush(data: Map<String, String>): RingPush? {
    val kind = data["kind"]
    if (kind != "ring" && kind != "ring_stop") return null
    val about = target(data["workspace"], channel = data["channel"]) ?: return null
    val channel = about.channel ?: return null
    val user = data["user"]?.takeIf { target(it, channel = channel) != null } ?: return null
    val until = data["until"]?.toLongOrNull() ?: return null
    return if (kind == "ring_stop") RingPush.Stops(channel, user, until)
    else RingPush.Rings(Ringing(about.workspace, channel, user, data["by"] ?: "Someone", until = until))
}

/**
 * What rings now. It is told twice, by push and by the open app, in any order: a stop can come before
 * its ring. [stopped] is what was kept of that, and [keep] keeps it, as the app may be closed between.
 */
class RingBook(stopped: Set<String> = emptySet(), private val keep: (Set<String>) -> Unit = {}) {
    private data class Stop(val channel: String, val user: String, val until: Long)

    private var stops = stopped.mapNotNull { line ->
        val (channel, user, until) = line.split(' ').takeIf { it.size == 3 } ?: return@mapNotNull null
        until.toLongOrNull()?.let { Stop(channel, user, it) }
    }
    private var rings = emptyList<Ringing>()

    /** The rings the open app told of last. */
    private var told = emptySet<Pair<String, String>>()

    fun now(now: Long): List<Ringing> {
        rings = rings.filter { it.until > now }
        return rings
    }

    /** False when it does not ring: it is over, was stopped before, or rings already. */
    fun ring(ring: Ringing, now: Long): Boolean {
        val over = stops.any { it.channel == ring.channel && it.user == ring.user && abs(it.until - ring.until) <= SAME_MS }
        if (ring.until <= now || over || now(now).any { it.place == ring.place }) return false
        // A wrong clock must not make it ring for hours.
        rings = rings + ring.copy(until = minOf(ring.until, now + LONGEST_MS))
        return true
    }

    fun stop(channel: String, user: String, until: Long, now: Long) {
        // Someone else may ring into the same channel meanwhile.
        rings = rings.filterNot { it.channel == channel && it.user == user && it.until <= until + SAME_MS }
        stops = stops.filter { it.until > now } + Stop(channel, user, until)
        keep(stops.map { "${it.channel} ${it.user} ${it.until}" }.toSet())
    }

    /** Answered or declined on this phone. */
    fun done(workspace: String, channel: String, now: Long) =
        now(now).filter { it.workspace == workspace && it.channel == channel }.forEach { stop(it.channel, it.user, it.until, now) }

    /** What the open app shows as ringing in its workspace. */
    fun told(workspace: String, coming: List<Coming>, now: Long) {
        val here = coming.map { workspace to it.channel }.toSet()
        // One it has not heard of yet may have come by push. One it knew is over.
        (told - here).forEach { (space, channel) -> if (space == workspace) done(space, channel, now) }
        told = here
        coming.forEach { one ->
            val ring = Ringing(workspace, one.channel, one.by.id, one.by.name, one.name.takeIf { it != one.by.name }, one.untilMs, one.soft)
            if (!ring(ring, now)) rings = rings.map { if (it.place == ring.place) ring.copy(until = minOf(it.until, ring.until)) else it }
        }
    }

    private companion object {
        /** The phone's clock and the server's differ a little. */
        const val SAME_MS = 2_000L
        const val LONGEST_MS = 30_000L
    }
}
