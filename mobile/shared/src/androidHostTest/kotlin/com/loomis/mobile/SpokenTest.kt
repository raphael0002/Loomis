package com.loomis.mobile

import com.loomis.mobile.core.Call
import com.loomis.mobile.core.EventLoomis
import com.loomis.mobile.core.Extra
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.Reply
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.KeptVoices
import com.loomis.mobile.ui.parts.Prefs
import com.loomis.mobile.ui.parts.Speech
import com.loomis.mobile.ui.screens.LONGEST_VOICE_MS
import com.loomis.mobile.ui.screens.Voices
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers

/** Spoken messages as they are made and heard, without a microphone. */
class SpokenTest {
    private val sent = mutableListOf<Call>()
    private var refusal: String? = null
    private val loomis = object : EventLoomis() {
        override fun tell(screens: List<Screen>) = Unit
        override fun draws(glyph: String) = true
        override suspend fun call(call: Call): Reply {
            sent += call
            return refusal?.let { Reply(it) } ?: Reply(value = LoomisJson.parseToJsonElement("""{"path":"made.wav","ms":700,"bars":[1,2]}"""))
        }
    }

    private class Device : Speech {
        override var onTaken = {}
        var loud: ((Float) -> Unit)? = null
        var plays: Triple<String, Int, Float>? = null
        var end: (Boolean) -> Unit = {}
        val gone = mutableListOf<String>()
        override var atMs = 0

        override fun record(onLoud: (Float) -> Unit): Boolean {
            if (loud != null) return false
            loud = onLoud
            return true
        }

        override suspend fun recorded(): String {
            loud = null
            return "raw.pcm"
        }

        override fun forget(path: String) {
            gone += path
        }

        override fun play(path: String, fromMs: Int, speed: Float, onEnd: (Boolean) -> Unit) {
            plays = Triple(path, fromMs, speed)
            end = onEnd
        }

        override fun speed(speed: Float) {
            plays = plays?.copy(third = speed)
        }

        override fun hush() {
            plays = null
        }
    }

    private val device = Device()
    private val refused = mutableListOf<String>()
    private val voices = Voices(device, loomis, CoroutineScope(Dispatchers.Unconfined)) { refused += it }

    @Test
    fun whatWasRecordedIsHeardAndThenSent() {
        val tape = voices.tape("c", null)
        assertTrue(tape.start())
        assertFalse(tape.start(), "one is running")
        repeat(7) { device.loud?.invoke(0.5f) }
        assertEquals(700, tape.ms)
        tape.finish()
        assertEquals("made.wav", tape.made?.path)
        assertTrue(voices.tape("c", null).on, "it waits in its chat")
        assertFalse(voices.tape("other", null).on)
        var done = false
        tape.send("c", null) { done = true }
        assertEquals(listOf<Call>(Extra.FinishVoice("raw.pcm"), Extra.SendVoice("c", null, "made.wav")), sent)
        assertTrue(done)
        assertFalse(tape.on)
    }

    @Test
    fun oneThatWaitsIsThereWhenTheAppStartsAgain() {
        val store = mutableMapOf<String, String>()
        val prefs = Prefs(store::get, store::set)
        fun voices() = Voices(device, loomis, CoroutineScope(Dispatchers.Unconfined), prefs.voices.voices, { prefs.voices = KeptVoices("ada", it) }) { refused += it }
        val first = voices().tape("c", "t")
        first.start()
        first.finish()
        val again = voices()
        assertFalse(again.tape("c", null).on)
        assertEquals("made.wav", again.tape("c", "t").made?.path)
        again.tape("c", "t").drop()
        assertEquals(listOf("made.wav"), device.gone)
        assertFalse(voices().tape("c", "t").on)
    }

    @Test
    fun oneThatIsRefusedStays() {
        val tape = voices.tape("c", "t")
        tape.start()
        tape.finish()
        refusal = "You cannot write here."
        tape.send("c", "t") { error("it was not sent") }
        assertEquals("made.wav", tape.made?.path)
        assertEquals(listOf("You cannot write here."), refused)
    }

    @Test
    fun itEndsByItselfAfterFiveMinutes() {
        val tape = voices.tape("c", null)
        tape.start()
        val loud = device.loud!!
        repeat(LONGEST_VOICE_MS / 100 + 5) { loud(0.1f) }
        assertFalse(tape.records)
        assertEquals(listOf<Call>(Extra.FinishVoice("raw.pcm")), sent)
    }

    @Test
    fun oneThatIsThrownAwayLeavesNoFile() {
        val tape = voices.tape("c", null)
        tape.start()
        tape.drop()
        tape.start()
        tape.finish()
        tape.drop()
        assertEquals(listOf("raw.pcm", "made.wav"), device.gone)
        assertFalse(tape.on)
    }

    @Test
    fun onlyOnePlaysAndGoesOnWhereItStopped() {
        voices.play("a", "a.wav")
        device.atMs = 1500
        voices.play("b", "b.wav")
        assertEquals("b", voices.playing)
        assertEquals(1500, voices.at("a"))
        voices.play("a", "a.wav")
        assertEquals(Triple("a.wav", 1500, 1f), device.plays)
        voices.faster()
        assertEquals(1.5f, device.plays?.third)
        voices.seek("a", 400)
        assertEquals(Triple("a.wav", 400, 1.5f), device.plays)
        device.end(true)
        assertNull(voices.playing)
        assertEquals(0, voices.at("a"))
    }

    @Test
    fun aCallTakesTheSound() {
        voices.play("a", "a.wav")
        val tape = voices.tape("c", null)
        tape.start()
        assertNull(voices.playing, "a recording does not hear another message")
        device.onTaken()
        assertFalse(tape.records)
        assertEquals("made.wav", tape.made?.path)
    }
}
