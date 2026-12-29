package com.loomis.mobile.ui.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement

/** What a workspace keeps, for its owners and admins. Rooms are in words: "4.2 GB". */
@Serializable
data class Storage(
    val used: String,
    val limit: String? = null,
    /** How many percent of the [limit] are used. */
    val percent: Int? = null,
    /** There is little room left. */
    val warning: String? = null,
    /** All but the trash. */
    val files: Sum,
    val trash: Sum,
    /** In projects and chats this person is not in. */
    val hidden: Sum? = null,
    val kinds: List<Part>,
    val projects: List<Part>,
    val people: List<Part>,
    /** The last twelve, the oldest first. */
    val months: List<Month>,
    /** What is still being done about the files. */
    val health: List<String>,
)

@Serializable
data class Sum(val files: Int, val room: String)

/** The files of one [kind], [project] or [person], and how many percent of the largest part that is. */
@Serializable
data class Part(
    val name: String,
    val files: Int,
    val room: String,
    val percent: Int,
    val kind: FileKind? = null,
    val project: String? = null,
    val person: String? = null,
)

/** What a [month], from 1, added, and how many percent of the fullest one that is. */
@Serializable
data class Month(val month: Int, val year: Int, val room: String, val percent: Int)

@Serializable
enum class StoredList {
    @SerialName("newest") Newest,
    @SerialName("largest") Largest,
    @SerialName("trash") Trash,

    /** Put into a chat and not sent yet. */
    @SerialName("unsent") Unsent,

    /** No preview could be made. */
    @SerialName("failed") Failed,
}

/** Which files of the workspace to list. */
@Serializable
data class Listing(
    val list: StoredList = StoredList.Newest,
    val text: String = "",
    val kind: FileKind? = null,
    val project: String? = null,
    val person: String? = null,
    /** Added in the last so many days. */
    val days: Int? = null,
    /** Those that are here already. */
    val skip: Int = 0,
) {
    val narrowed: Boolean get() = text.isNotBlank() || kind != null || project != null || person != null || days != null
}

/** Some [files], and whose and which projects' a list can be narrowed to. */
@Serializable
data class StoredFiles(val files: List<StoredFile>, val more: Boolean, val everyone: List<Person>, val everywhere: List<ProjectRef>)

/** A file and what it belongs to: a [task], the documents of a [project], or a [channel]. One of a chat goes with its message and cannot be deleted [alone]. */
@Serializable
data class StoredFile(
    val file: File,
    val place: String,
    val task: String? = null,
    val project: String? = null,
    val channel: String? = null,
    val message: String? = null,
    val archivedMs: Long? = null,
    val alone: Boolean,
)

/** The rules for files. [quality] is missing where the server makes no previews. */
@Serializable
data class StorageRules(
    val quality: List<RuleChoice>? = null,
    val largest: List<RuleChoice>,
    val kinds: List<RuleChoice>,
    val trash: List<RuleChoice>,
    val space: List<RuleChoice>,
    val largestNow: String,
    val kindsNow: String,
)

/** It is taken by sending its [rules] back, which only the core reads. */
@Serializable
data class RuleChoice(val name: String, val detail: String? = null, val on: Boolean, val rules: JsonElement)
