package com.loomis.mobile.ui.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** A folder or a file of a project's documents, by its id. */
@Serializable
sealed interface Thing {
    val id: String

    @Serializable
    @SerialName("Folder")
    data class Folder(override val id: String) : Thing

    @Serializable
    @SerialName("File")
    data class File(override val id: String) : Thing
}

@Serializable
enum class DocumentsBy { Name, Kind, Owner, Size, Added }

/** Which documents of a project show, and how. The filters and the [query] go over all folders. */
@Serializable
data class Looking(
    /** The open folder; null is the top. */
    val folder: String? = null,
    val trash: Boolean = false,
    val query: String = "",
    val kind: FileKind? = null,
    val person: String? = null,
    val by: DocumentsBy = DocumentsBy.Added,
    val down: Boolean = true,
    val grid: Boolean = false,
) {
    val searches: Boolean get() = !trash && (query.isNotBlank() || kind != null || person != null)

    /** The same look on another place, with nothing looked for. */
    fun at(folder: String?, trash: Boolean = false) = Looking(folder, trash, by = by, down = down, grid = grid)

    /** Pressed again, the same order turns. New and large come first, names from A. */
    fun sorted(by: DocumentsBy) = copy(by = by, down = if (by == this.by) !down else by == DocumentsBy.Added || by == DocumentsBy.Size)

    /** One step back: out of a search, out of the trash, or to the folder above. Null at the top. */
    fun back(path: List<FolderRef>): Looking? = when {
        searches -> at(folder)
        trash -> at(null)
        folder != null -> at(path.dropLast(1).lastOrNull()?.id)
        else -> null
    }
}

@Serializable
data class FolderRef(val id: String, val name: String)

@Serializable
data class DocumentsData(
    val project: ProjectRef,
    val looking: Looking,
    /** From the top down to the open folder. */
    val path: List<FolderRef>,
    val items: List<Document>,
    /** Who added documents here. */
    val people: List<Person>,
    /** How many files the project has, in all its folders. */
    val files: Int,
    /** Nothing is here, not even in the trash. */
    val bare: Boolean,
    val canEdit: Boolean,
    val canErase: Boolean,
    val going: List<Going> = emptyList(),
)

@Serializable
sealed interface Document {
    val id: String
    val name: String

    /** The folders it lies in, where things of several are listed; empty at the top. */
    val within: String?
    val thing: Thing

    @Serializable
    @SerialName("Folder")
    data class Folder(override val id: String, override val name: String, val items: Int, val createdMs: Long, override val within: String? = null) : Document {
        override val thing: Thing get() = Thing.Folder(id)
    }

    @Serializable
    @SerialName("File")
    data class Paper(val file: File, override val within: String? = null) : Document {
        override val id: String get() = file.id
        override val name: String get() = file.name
        override val thing: Thing get() = Thing.File(id)
    }
}

/** A place in the tree of folders, [depth] folders down. */
@Serializable
data class FolderPlace(val folder: String? = null, val name: String, val depth: Int, val can: Boolean)

/** What to do with a file whose name is taken. */
@Serializable
enum class Same { KeepBoth, Replace }

/** A [name] that is taken in a [folder], or at the top. */
@Serializable
data class Taken(val name: String, val folder: String? = null)

/** Files with the searched words in them, the best matches first. */
@Serializable
data class FoundFiles(val hits: List<FoundFile> = emptyList(), val more: Boolean = false)

/** The [line] round the words, on a [page] from 1, and the task, documents or chat the file belongs to. */
@Serializable
data class FoundFile(val file: File, val page: Int, val line: List<Piece>, val place: String)

@Serializable
data class Piece(val text: String, val found: Boolean)
