package com.loomis.mobile

import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import com.loomis.mobile.core.Call
import com.loomis.mobile.core.Event
import com.loomis.mobile.core.EventLoomis
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.core.Reply
import com.loomis.mobile.core.Screen
import com.loomis.mobile.ui.model.Tone
import com.loomis.mobile.ui.parts.Actions
import com.loomis.mobile.ui.parts.Edit
import com.loomis.mobile.ui.parts.Once
import com.loomis.mobile.ui.parts.OpenSheet
import com.loomis.mobile.ui.theme.Haptics
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNull
import kotlin.test.assertTrue
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking

private class Fake : EventLoomis() {
    val sent = mutableListOf<Pair<Call, CompletableDeferred<Reply>>>()

    override fun tell(screens: List<Screen>) = Unit
    override fun draws(glyph: String) = glyph != "🫨"
    override suspend fun call(call: Call): Reply = CompletableDeferred<Reply>().also { sent += call to it }.await()
    fun answer(reply: Reply) = sent.last().second.complete(reply)
    fun send(event: Event) = accept(event)
}

class ActionsTest {
    private val loomis = Fake()

    @Test
    fun theEmojiAreReadOnce() = runBlocking {
        val book = """{"tone":"None","often":[],"groups":[]}"""
        suspend fun read(tone: Tone?, answer: Reply) = coroutineScope {
            val error = async(Dispatchers.Unconfined) { loomis.readEmoji(tone) }
            loomis.sent.lastOrNull()?.second?.complete(answer)
            error.await()
        }
        assertEquals("Offline", read(null, Reply(error = "Offline")))
        assertNull(loomis.emoji.value)
        assertNull(read(null, Reply(value = LoomisJson.parseToJsonElement(book))))
        assertEquals(Tone.None, loomis.emoji.value?.tone)
        assertNull(read(null, Reply()))
        assertEquals(2, loomis.sent.size)
        // Another skin tone changes them.
        assertNull(read(Tone.Dark, Reply(value = LoomisJson.parseToJsonElement(book.replace("None", "Dark")))))
        assertEquals(Tone.Dark, loomis.emoji.value?.tone)
    }

    @Test
    fun emojiThePhoneCannotDrawAreLeftOut() = runBlocking {
        fun one(glyph: String) = """{"glyph":"$glyph","name":"a face","code":"face"}"""
        val book = """{"tone":"None","often":["😀","🫨"],"groups":[{"name":"Smileys","emoji":[${one("😀")},${one("🫨")}]}]}"""
        val read = async(Dispatchers.Unconfined) { loomis.readEmoji(null) }
        loomis.answer(Reply(value = LoomisJson.parseToJsonElement(book)))
        assertNull(read.await())
        assertEquals(listOf("😀"), loomis.emoji.value?.often)
        assertEquals(listOf("😀"), loomis.emoji.value?.groups?.single()?.emoji?.map { it.glyph })
    }

    private var felt = 0
    private var feel = true
    private val feedback = object : HapticFeedback {
        override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) {
            felt++
        }
    }
    private val actions = Actions(loomis, CoroutineScope(Dispatchers.Unconfined), Haptics(feedback) { feel })
    private val shown get() = actions.toast?.text

    @Test
    fun aQuietChangeTakesAwayTheOlderUndo() {
        actions.send(Call.ToggleDone("a"), "WEB-1 is done")
        loomis.answer(Reply(undo = true))
        assertEquals("WEB-1 is done", shown)

        actions.send(Call.StopTimer)
        loomis.answer(Reply(undo = false))
        assertEquals("WEB-1 is done", shown)

        actions.send(Call.ToggleDone("b"))
        loomis.answer(Reply(undo = true))
        assertNull(shown)
    }

    @Test
    fun aRefusalIsSaidOnTheOpenSheet() {
        val sheet = OpenSheet()
        actions.sheets += sheet
        actions.send(Call.LogMinutes("a", 0, 9), "Time logged")
        loomis.answer(Reply(error = "Say how long."))
        assertEquals("Say how long.", sheet.refusal)
        assertNull(shown)

        actions.send(Call.LogMinutes("a", 60, 9), "Time logged")
        assertNull(sheet.refusal)
        actions.sheets -= sheet
        loomis.answer(Reply(error = "Not allowed."))
        assertEquals("Not allowed.", shown)
    }

    @Test
    fun touchFeedbackTurnedOffIsOffAtOnce() {
        actions.refuse("No")
        assertEquals(1, felt)
        feel = false
        actions.refuse("No")
        assertEquals(1, felt)
    }

    @Test
    fun aDoubleTapSendsOnce() {
        val sending = Once(actions)
        var added = 0
        fun add() = sending.send(Call.CreateProject("Web", null, "#6366F1")) { added++ }
        add()
        add()
        assertEquals(1, loomis.sent.size)
        loomis.answer(Reply(error = "Offline"))
        assertEquals(0, added)
        assertFalse(sending.busy)
        add()
        loomis.answer(Reply())
        assertEquals(2, loomis.sent.size)
        assertEquals(1, added)
    }

    @Test
    fun aNoticeWaitsForSomeoneToHearIt() = runBlocking {
        loomis.send(Event.Notice("The change was undone."))
        assertEquals("The change was undone.", loomis.notices.first())
    }
}

class EditTest {
    private fun Edit.type(text: String) = words.edit { replace(0, length, text) }

    @Test
    fun aFieldThatWasOnlyTouchedSavesNothing() {
        val edit = Edit("Old", "Old")
        assertNull(edit.left("Someone else's", needs = true))
        assertEquals("Someone else's", edit.typed)
    }

    @Test
    fun aNewerValueShowsUnlessWordsAreBeingTyped() {
        val edit = Edit("Old", "Old")
        edit.arrived("Newer")
        assertEquals("Newer", edit.typed)
        edit.type("Mine")
        edit.arrived("Newest")
        assertEquals("Mine", edit.typed)
        assertEquals("Mine", edit.left("Newest", needs = true))
    }

    @Test
    fun aRefusedEditKeepsItsWordsUntilSavedOrDiscarded() {
        val edit = Edit("Old", "Old")
        edit.type("Mine ")
        assertEquals("Mine", edit.left("Old", needs = false))
        edit.refuse()
        edit.arrived("Newer")
        assertEquals("Mine ", edit.typed)
        assertTrue(edit.refused)
        edit.discard("Newer")
        assertEquals("Newer", edit.typed)
        assertFalse(edit.refused)
    }

    @Test
    fun aSavedEditFollowsTheAppAgain() {
        val edit = Edit("Old", "Old")
        edit.type("Mine")
        edit.arrived("Mine")
        edit.saved("Mine")
        edit.arrived("Newer")
        assertEquals("Newer", edit.typed)
    }

    @Test
    fun anEmptyTitleShowsTheOldOneAgain() {
        val edit = Edit("Old", "Old")
        edit.type("  ")
        assertNull(edit.left("Old", needs = true))
        assertEquals("Old", edit.typed)
        edit.type("")
        assertEquals("", edit.left("Old", needs = false))
    }
}
