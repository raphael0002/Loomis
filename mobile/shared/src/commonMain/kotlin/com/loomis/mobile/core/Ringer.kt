package com.loomis.mobile.core

import com.loomis.mobile.ui.model.Coming
import com.loomis.mobile.ui.model.Link
import kotlin.time.Clock
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Everything that rings on this phone, whoever told of it first, until it is answered here or elsewhere,
 * is taken back, or ends by itself.
 */
class Ringer(
    private val loomis: Loomis,
    private val calling: Calling,
    private val scope: CoroutineScope,
    private val book: RingBook,
    private val clock: () -> Long = { Clock.System.now().toEpochMilliseconds() },
) {
    private val now = MutableStateFlow(emptyList<Ringing>())
    val rings: StateFlow<List<Ringing>> = now.asStateFlow()

    /** The app is in front with nothing over its pages, and shows itself what rings. */
    val inApp = MutableStateFlow(false)

    private var ends: Job? = null

    init {
        scope.launch {
            loomis.calls.collect { calls ->
                val workspace = workspace ?: return@collect
                if (calls == null) return@collect
                calls.aheadMs?.let { calling.choices.aheadMs = it }
                change { book.told(workspace, calls.coming, clock()) }
            }
        }
    }

    private val workspace get() = (loomis.session.value as? Session.SignedIn)?.workspace

    fun heard(push: RingPush) {
        val ahead = calling.choices.aheadMs
        when (push) {
            is RingPush.Rings -> again(push.ring.copy(until = push.ring.until - ahead))
            is RingPush.Stops -> change { book.stop(push.channel, push.user, push.until - ahead, clock()) }
        }
    }

    /** Its notification outlives the app, which knows nothing of it once it was closed. */
    fun again(ring: Ringing) = change { book.ring(ring.copy(soft = calling.runs), clock()) }

    private fun change(what: () -> Unit) {
        what()
        look()
    }

    private fun look() {
        ends?.cancel()
        now.value = book.now(clock())
        val next = now.value.minOfOrNull { it.until } ?: return
        ends = scope.launch {
            delay(next - clock())
            look()
        }
    }

    /** What the app knows of it beyond what push said. */
    fun about(ring: Ringing): Coming? = loomis.calls.value?.coming?.find { it.channel == ring.channel && workspace == ring.workspace }

    /** The way into the call has begun, or was refused, once this is done. */
    fun answer(ring: Ringing): Job {
        change { book.done(ring.workspace, ring.channel, clock()) }
        return scope.launch {
            if (!arrive(ring.workspace)) return@launch
            val into = known(ring)?.let { about -> about.name.takeIf { it != about.by.name } } ?: ring.into
            calling.answer(ring.channel, into ?: ring.by, direct = into == null)
        }
    }

    /** Push does not say which channel it is, so the app looks once it is connected. */
    private suspend fun known(ring: Ringing): Coming? = about(ring) ?: withTimeoutOrNull(ARRIVE_MS) {
        loomis.session.first { it is Session.SignedIn && it.link == Link.Online }
        withTimeoutOrNull(KNOWN_MS) { loomis.calls.first { about(ring) != null } }
        about(ring)
    }

    /** Also from another workspace, and right after the app was started for it. */
    private suspend fun arrive(workspace: String): Boolean {
        val session = withTimeoutOrNull(ARRIVE_MS) {
            loomis.session.first { it is Session.SignedOut || it is Session.SignedIn && (it.workspace == workspace || it.workspaces.any { one -> one.id == workspace }) }
        }
        if (session !is Session.SignedIn) return false.also { calling.say("That call could not be answered.") }
        if (session.workspace == workspace) return true
        val refused = loomis.call(Call.SwitchWorkspace(workspace)).error
        if (refused != null) return false.also { calling.say(refused) }
        return withTimeoutOrNull(ARRIVE_MS) { loomis.session.first { (it as? Session.SignedIn)?.workspace == workspace } } != null
    }

    /** The same without waiting for it. */
    fun declineNow(ring: Ringing, said: String = "") {
        scope.launch { decline(ring, said) }
    }

    /** Returns once the server heard of it, so that the app is kept awake for that. */
    suspend fun decline(ring: Ringing, said: String = "") {
        change { book.done(ring.workspace, ring.channel, clock()) }
        val here = withTimeoutOrNull(ARRIVE_MS) { loomis.session.first { it != null } } as? Session.SignedIn ?: return
        if (here.workspace == ring.workspace) calling.decline(ring.channel, said) else loomis.call(Call.DeclineElsewhere(ring.workspace, ring.channel))
    }

    private companion object {
        const val ARRIVE_MS = 10_000L
        const val KNOWN_MS = 2_000L
    }
}
