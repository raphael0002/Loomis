package com.loomis.mobile

import com.loomis.mobile.core.Event
import com.loomis.mobile.core.NewerFile
import com.loomis.mobile.core.Screen
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue

/** What Rust sends, line by line, against the Kotlin side of the contract. */
class EventsTest {
    @Test
    fun everyRecordedEventIsRead() {
        val lines = File("src/commonTest/resources/events.jsonl").readLines().filter { it.isNotBlank() }
        assertTrue(lines.size > 50)
        val failures = lines.mapIndexedNotNull { i, line -> runCatching { Event.parse(line) }.exceptionOrNull()?.let { "${i + 1}: ${it.message?.take(300)}" } }
        assertEquals(emptyList(), failures)
    }

    @Test
    fun goneAndNoticeAreRead() {
        assertEquals(Event.Gone(Screen.Task("a")), Event.parse("""{"t":"Gone","screen":{"t":"Task","id":"a"}}"""))
        assertEquals(Event.Update("0.7.0", "https://x.test/v0.7.0", NewerFile("https://x.test/a.apk", 5, "0a"), true), Event.parse("""{"t":"Update","version":"0.7.0","page":"https://x.test/v0.7.0","file":{"address":"https://x.test/a.apk","size":5,"sha256":"0a"},"asks":true}"""))
        assertEquals(Event.Update("0.7.0", "https://x.test/v0.7.0", null, false), Event.parse("""{"t":"Update","version":"0.7.0","page":"https://x.test/v0.7.0","file":null,"asks":false}"""))
        assertEquals(Event.Notice("Hello"), Event.parse("""{"t":"Notice","text":"Hello"}"""))
    }
}
