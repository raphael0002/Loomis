package com.loomis.mobile

import com.loomis.mobile.core.Call
import com.loomis.mobile.core.LoomisJson
import com.loomis.mobile.ui.model.FileKind
import com.loomis.mobile.ui.model.Listing
import com.loomis.mobile.ui.model.Storage
import com.loomis.mobile.ui.model.StorageRules
import com.loomis.mobile.ui.model.StoredFiles
import com.loomis.mobile.ui.model.StoredList
import com.loomis.mobile.ui.parts.fileSize
import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertTrue
import kotlinx.serialization.json.jsonObject

/** What the core answered in its own test, read as the pages read it. */
class StorageTest {
    private val told = LoomisJson.parseToJsonElement(File("src/commonTest/resources/storage.json").readText()).jsonObject

    @Test
    fun theAnswersOfTheCoreAreRead() {
        val kept = LoomisJson.decodeFromJsonElement(Storage.serializer(), told.getValue("kept"))
        assertEquals(12, kept.months.size)
        assertEquals("Website", kept.projects.single().name)
        assertEquals(FileKind.Text, kept.kinds.single().kind)
        val listed = LoomisJson.decodeFromJsonElement(StoredFiles.serializer(), told.getValue("listed"))
        assertTrue(listed.files.single().let { it.alone && it.archivedMs != null && it.place == "Documents · Website" })
        val rules = LoomisJson.decodeFromJsonElement(StorageRules.serializer(), told.getValue("rules"))
        assertEquals("Every kind", rules.kindsNow)
        // The rules go back as they came.
        val small = rules.largest.first { it.name == "5 MB" }
        val call = LoomisJson.parseToJsonElement(LoomisJson.encodeToString(Call.serializer(), Call.SetStorageRules(small.rules)))
        assertEquals(small.rules, call.jsonObject["rules"])
    }

    @Test
    fun aListIsAskedForInTheWordsOfTheCore() {
        val listing = Listing(StoredList.Trash, kind = FileKind.PowerPoint, days = 7, skip = 100)
        val call = LoomisJson.encodeToString(Call.serializer(), Call.ListFiles(listing))
        assertTrue("\"list\":\"trash\"" in call && "\"days\":7" in call && "\"skip\":100" in call, call)
        assertEquals(listing, LoomisJson.decodeFromString<Listing>(LoomisJson.encodeToString(listing)))
        val all = LoomisJson.encodeToString(Call.serializer(), Call.ListFiles(Listing(StoredList.Newest)))
        assertTrue("\"list\":\"newest\"" in all, all)
    }

    @Test
    fun largeSizesAreInGigabytes() = assertEquals(listOf("1 KB", "1.5 MB", "2.4 GB"), listOf(900L, 1_572_864L, 2_576_980_378L).map(::fileSize))
}
