package com.loomis.mobile.ui.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** The order the backlog is read in; [Yours] is as people arranged it by hand. */
@Serializable
enum class WaitingOrder { Yours, Priority, Smallest, Newest }

/** The sprints of a project, what waits for one, and how the ended ones went. */
@Serializable
data class SprintsData(
    val today: Int,
    val project: ProjectRef,
    /** The running one first, then those to come. */
    val open: List<Sprint>,
    /** Newest first. */
    val past: List<PastSprint>,
    val backlog: List<WaitingTask>,
    /** The points the team usually finishes in one, once that is known. */
    val usual: Int? = null,
    /** The one the backlog plans into. */
    val target: String? = null,
    /** The days a new one would have. */
    val starts: Int,
    val ends: Int,
    val canManage: Boolean,
)

@Serializable
data class Sprint(
    val id: String,
    /** Its own, or the one from its number. */
    val name: String,
    val numbered: String,
    val named: Boolean,
    val goal: String,
    val starts: Int,
    val ends: Int,
    val running: Boolean,
    /** Which day of it today is, from 1. */
    val day: Int,
    val length: Int,
    val work: Work,
    /** Points above what the team usually finishes. */
    val over: Int? = null,
    /** Those still open first. */
    val tasks: List<Task>,
    val load: List<Load>,
    /** How the running one goes, once the server said so. */
    val burn: Burn? = null,
)

/** Work in [points], or in tasks while none has an estimate. */
@Serializable
data class Work(
    val points: Boolean,
    val done: Int,
    val review: Int,
    val doing: Int,
    val all: Int,
    val percent: Int,
    val tasks: Int,
    /** Tasks that completing the sprint moves on. */
    val unfinished: Int,
)

@Serializable
data class Load(val person: Person, val work: Work)

/** How the work of a sprint shrinks, against a straight line down to nothing on its last day. */
@Serializable
data class Burn(
    /** What was in it on the first known day, and what is in it now. */
    val first: Int,
    val now: Int,
    /** Tenths of what the line leaves for today, and how far above it the work stands. */
    val idealTenths: Int,
    val behindTenths: Int,
    val days: List<BurnDay>,
)

@Serializable
data class BurnDay(val day: Int, val left: Int)

@Serializable
data class PastSprint(val id: String, val name: String, val starts: Int, val ends: Int, val work: Work)

/** A task that is in no sprint. */
@Serializable
data class WaitingTask(val task: Task, val kind: TaskKind)

/** Where the unfinished tasks of a completed sprint go. */
@Serializable
sealed interface SprintTo {
    @Serializable
    @SerialName("Sprint")
    data class Into(val id: String) : SprintTo

    @Serializable
    @SerialName("New")
    data object New : SprintTo

    @Serializable
    @SerialName("Backlog")
    data object Backlog : SprintTo
}
