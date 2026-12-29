package com.loomis.mobile.ui.model

import kotlinx.serialization.Serializable

/** What waits for what in a project's plan, and when. */
@Serializable
data class ScheduleData(
    val today: Int,
    val project: ProjectRef,
    /** What has dates, and what is linked. */
    val items: List<PlanLine>,
    val links: List<PlanLink>,
    val canPlan: Boolean,
    /** The longest wait and the longest overlap of a link, in working days. */
    val gapMax: Int,
    val overlapMax: Int,
)

/** One task or milestone of the plan; a milestone has no [key]. */
@Serializable
data class PlanLine(
    val id: String,
    val key: String? = null,
    val name: String,
    val dates: Dates? = null,
    val locked: Boolean,
    /** The first dates it was given, once those are not its dates any more. */
    val first: Dates? = null,
    /** How many working days later than first planned it ends; below zero it is sooner. */
    val late: Int,
)

@Serializable
data class Dates(val start: Int, val end: Int)

@Serializable
data class PlanLink(
    val before: String,
    val after: String,
    val rule: LinkRule,
    /** In working days; below zero the two overlap. */
    val gap: Int,
    /** Where [after] has to go to keep a link that its dates break. */
    val fix: Dates? = null,
)

/** What the later one of a link waits for. */
@Serializable
enum class LinkRule(val title: String) {
    FinishStart("Starts after it finishes"),
    StartStart("Starts after it starts"),
    FinishFinish("Finishes after it finishes"),
    StartFinish("Finishes after it starts"),
    ;

    val fromFinish: Boolean get() = this == FinishStart || this == FinishFinish
    val toStart: Boolean get() = this == FinishStart || this == StartStart
}
