package com.loomis.mobile.core

import android.content.Context
import android.content.Intent
import android.graphics.Paint
import android.os.Build
import android.util.Log
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import kotlinx.serialization.SerializationException

/** The real thing: calls and events cross to Rust as JSON. Make one per process. */
class RustLoomis(
    context: Context,
    open: (Intent) -> Unit,
    googleSheet: (clientId: String, nonce: String) -> String?,
    private val signInEnded: (Boolean) -> Unit,
) : EventLoomis() {
    private val waiting = ConcurrentHashMap<Long, CompletableDeferred<Reply>>()
    private val lastId = AtomicLong()
    private val signingIn = AtomicInteger()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    init {
        val host = AndroidHost(
            context.applicationContext,
            open,
            googleSheet,
            onReply = { id, json -> waiting.remove(id)?.complete(read(json) { LoomisJson.decodeFromString<Reply>(it) } ?: UNREADABLE) },
            onEvent = { json -> read(json, Event::parse)?.let(::accept) },
        )
        Native.open(context.filesDir.resolve("loomis").apply { mkdirs() }.path, "${Build.MANUFACTURER} ${Build.MODEL}", host)
    }

    override fun watch(screens: List<Screen>) {
        // Undispatched, so two watches in a row reach Rust in the order they were made.
        scope.launch(start = CoroutineStart.UNDISPATCHED) { call(Call.Watch(screens)) }
    }

    override fun draws(glyph: String) = Paint().hasGlyph(glyph)

    override suspend fun call(call: Call): Reply {
        if (call !is Call.SignIn) return ask(call)
        // Android may take the window away while the browser is in front. Signing in goes on without it.
        signingIn.incrementAndGet()
        return scope.async {
            val reply = ask(call)
            // The core refuses a second sign-in at once; the first is still under way then.
            if (signingIn.decrementAndGet() == 0 || reply.error == null) signInEnded(reply.error == null)
            reply
        }.await()
    }

    private suspend fun ask(call: Call): Reply {
        val id = lastId.incrementAndGet()
        val answer = CompletableDeferred<Reply>()
        waiting[id] = answer
        try {
            Native.call(id, LoomisJson.encodeToString(Call.serializer(), call).encodeToByteArray())
            return answer.await()
        } finally {
            waiting.remove(id)
        }
    }

    /** A message this version cannot read must not take the app down with it. */
    private fun <T> read(json: String, parse: (String) -> T): T? = try {
        parse(json)
    } catch (error: SerializationException) {
        Log.e("Loomis", "unreadable message from the core: ${error::class.simpleName}")
        null
    } catch (error: IllegalArgumentException) {
        Log.e("Loomis", "unreadable message from the core: ${error::class.simpleName}")
        null
    } catch (error: NoSuchElementException) {
        Log.e("Loomis", "unreadable message from the core: ${error::class.simpleName}")
        null
    }

    private companion object {
        val UNREADABLE = Reply(error = "Loomis could not read the answer. Update the app and try again.")
    }
}
