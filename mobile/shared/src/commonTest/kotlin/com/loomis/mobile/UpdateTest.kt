package com.loomis.mobile

import com.loomis.mobile.core.Build
import com.loomis.mobile.core.NewerFile
import com.loomis.mobile.core.UPDATE_MAX
import com.loomis.mobile.core.about
import com.loomis.mobile.core.changed
import com.loomis.mobile.core.cutOff
import com.loomis.mobile.core.fetchable
import com.loomis.mobile.core.tooLarge
import com.loomis.mobile.core.Updating
import com.loomis.mobile.core.unfit
import com.loomis.mobile.ui.screens.weight
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFalse
import kotlin.test.assertNotNull
import kotlin.test.assertNull
import kotlin.test.assertTrue

/** What may take the place of the running app. */
class UpdateTest {
    private val running = Build("com.loomis.mobile", 10200, setOf("aa"))

    private fun file(name: String = "com.loomis.mobile", code: Long = 10300, signers: Set<String> = setOf("aa")) = Build(name, code, signers)

    @Test
    fun onlyANewerLoomisOfTheSameMakersFits() {
        assertNull(unfit(file(), running))
        assertTrue("not an app" in unfit(null, running).orEmpty())
        assertTrue("another app" in unfit(file(name = "com.loomis.mobile.evil"), running).orEmpty())
        assertTrue("not signed" in unfit(file(signers = setOf("bb")), running).orEmpty())
        assertTrue("not newer" in unfit(file(code = 10200), running).orEmpty())
        assertTrue("not newer" in unfit(file(code = 10100), running).orEmpty())
    }

    @Test
    fun oneRightSignerAmongOthersIsNotEnough() {
        assertNotNull(unfit(file(signers = setOf("aa", "bb")), running))
        assertNotNull(unfit(file(signers = emptySet()), running))
        // Nobody knows who made the running app either: then nothing fits.
        assertNotNull(unfit(file(signers = emptySet()), Build("com.loomis.mobile", 1, emptySet())))
    }

    @Test
    fun aDownloadThatStopsSaysWhy() {
        assertTrue("connection" in cutOff(50, 50))
        assertTrue("not enough room" in cutOff(50, 49))
    }

    @Test
    fun whatItWeighsIsSaidBefore() {
        assertEquals("It is 54.8 MB.", weight(57_428_129, metered = false))
        assertEquals("It is 54.8 MB and uses your mobile data.", weight(57_428_129, metered = true))
    }

    @Test
    fun anOlderFileIsNotOfferedAsTheNewerOne() {
        val (older, newer) = listOf("1.2.0", "1.3.0").map { NewerFile("https://example.com/Loomis-$it.apk", 5, it) }
        assertEquals(Updating.Declined, about(Updating.Declined, older, older))
        assertEquals(Updating.No, about(Updating.Declined, older, newer))
        assertEquals(Updating.No, about(Updating.Ready, older, null))
    }

    @Test
    fun onlyTheSignedFileIsUsed() {
        val signed = NewerFile("https://example.com/a.apk", 5, "ab")
        assertNull(changed(5, "ab", signed))
        for ((size, sum) in listOf(5L to "cd", 4L to "ab", 6L to "ab", 5L to "")) assertTrue("not the one" in changed(size, sum, signed).orEmpty(), "$size $sum")
    }

    @Test
    fun onlyASafeConnectionIsUsed() {
        assertTrue(fetchable("https://example.com/Loomis-1.3.0.apk"))
        for (address in listOf("http://example.com/a.apk", "http://127.0.0.1:8797/a.apk", "file:///sdcard/a.apk", "content://a/b", "HTTP://example.com", "")) assertFalse(fetchable(address), address)
        assertTrue(fetchable("http://127.0.0.1:8797/a.apk", tried = true))
        assertFalse(fetchable("http://127.0.0.1.example.com/a.apk", tried = true))
    }

    @Test
    fun aFileThatDoesNotFitIsNotFetched() {
        val plenty = Long.MAX_VALUE
        assertNull(tooLarge(50L * 1024 * 1024, plenty))
        // The server did not say: what comes is counted instead.
        assertNull(tooLarge(-1, 10))
        assertNull(tooLarge(UPDATE_MAX, plenty))
        assertEquals("The file is larger than any Loomis, so it was not used.", tooLarge(UPDATE_MAX + 1, plenty))
        assertTrue("not enough room" in tooLarge(50, 99).orEmpty())
    }
}
