package com.loomis.mobile.ui.model

import kotlinx.serialization.Serializable

/** What waits on a project's triage, its templates, and what repeats. */
@Serializable
data class TriageData(
    val today: Int,
    val project: ProjectRef,
    /** The one that came first is first. */
    val waiting: List<Triaged>,
    val templates: List<Template>,
    val repeats: List<Repeat>,
    /** Whether this person may make and remove templates, and start tasks from them. */
    val canMake: Boolean,
    val canRepeat: Boolean,
    /** The most days between two tasks of a repeat. */
    val everyMax: Int,
)

@Serializable
data class Triaged(val task: Task, val canDecide: Boolean)

/** A shape for new tasks; one made from it is called [title]. */
@Serializable
data class Template(val id: String, val name: String, val title: String)

/** A template that makes a task every so many days. Once its template is gone it has no [name] and makes nothing. */
@Serializable
data class Repeat(val id: String, val name: String? = null, val everyDays: Int, val next: Int)
