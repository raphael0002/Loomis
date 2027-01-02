package com.loomis.mobile

import com.loomis.mobile.ui.model.DocumentsBy
import com.loomis.mobile.ui.model.FileKind
import com.loomis.mobile.ui.model.FolderRef
import com.loomis.mobile.ui.model.Looking
import com.loomis.mobile.ui.screens.sorting
import kotlin.test.Test
import kotlin.test.assertEquals

class DocumentsTest {
    private val path = listOf(FolderRef("a", "Design"), FolderRef("b", "Screens"))

    @Test
    fun backGoesOneStepAndKeepsTheOrder() {
        val open = Looking(folder = "b", by = DocumentsBy.Name, down = false, grid = true)
        assertEquals(open.copy(folder = "a"), open.back(path))
        assertEquals(open.copy(folder = null), open.copy(folder = "a").back(path.take(1)))
        assertEquals(null, open.copy(folder = null).back(emptyList()))
        // A search or a filter ends first, and the folder is still open then.
        assertEquals(open, open.copy(query = "x", kind = FileKind.Pdf).back(path))
        assertEquals(open.copy(folder = null), open.copy(folder = null, trash = true).back(emptyList()))
    }

    @Test
    fun theSameOrderTurns() {
        val new = Looking()
        assertEquals("Newest first", new.sorting)
        assertEquals("Oldest first", new.sorted(DocumentsBy.Added).sorting)
        assertEquals("Name, A to Z", new.sorted(DocumentsBy.Name).sorting)
        assertEquals("Largest first", new.sorted(DocumentsBy.Name).sorted(DocumentsBy.Size).sorting)
    }
}
