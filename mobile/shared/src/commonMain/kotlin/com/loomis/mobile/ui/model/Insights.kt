package com.loomis.mobile.ui.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** How work moves through a project, or through all of them. */
@Serializable
data class InsightsData(
    val today: Int,
    /** Null for all of them. */
    val project: ProjectRef? = null,
    val projects: List<ProjectRef>,
    val state: Figures,
    /** The first day of each shown week, oldest first. The rest is empty until the figures are here. */
    val weeks: List<Int>,
    val trends: List<Trend>,
    /** Hours, and cost for people who may see money. */
    val burns: List<Spending>,
    val findings: List<Finding>,
    /** Percent of the time from start to done spent in progress; the rest was in review. */
    val working: Int? = null,
    /** How long a task waits before work starts. */
    val waiting: String? = null,
    val stays: List<LongStay>,
    val finish: Finish? = null,
    /** Finished, in progress, and to do in each shown week; of one project only. */
    val flow: List<List<Int>>,
    /** How many tasks one person should have in progress at most. */
    val limit: Int,
    val people: List<Busy>,
    val logged: String,
    /** By project, or by person in one; null for whoever may not see who logged it. */
    val parts: List<TimePart>? = null,
    /** For people who may see money. */
    val gains: List<ProjectGain>,
)

/** [Hidden]: they are for members of the project. */
@Serializable
enum class Figures { Loading, Hidden, Ready }

@Serializable
enum class TrendKind { Finished, TimeToFinish, InProgress }

/** A measure week by week. */
@Serializable
data class Trend(
    val kind: TrendKind,
    val value: String,
    val change: String? = null,
    /** Whether that is good news. */
    val good: Boolean,
    /** Null for a week that has none. */
    val values: List<Long?>,
    val shown: List<String>,
    val usual: String? = null,
)

/** What a project used so far, at the end of each shown week. */
@Serializable
data class Spending(
    val money: Boolean,
    val values: List<Long>,
    val shown: List<String>,
    /** What the plan says for each of those weeks; empty without a budget and a target date. */
    val plan: List<Long>,
    val budget: String? = null,
    /** What the plan says for today. */
    val planned: String? = null,
    val target: Int? = null,
    val pace: String,
    val lasts: Lasts? = null,
)

@Serializable
enum class FindingKind { SlowReviews, OverBudget, MoreFinished, FewerFinished }

/** Something worth a look. */
@Serializable
data class Finding(val kind: FindingKind, val title: String, val text: String, val project: ProjectRef? = null)

@Serializable
enum class WorkStage { Doing, Review, Waiting }

/** An open task that is long at its stage. */
@Serializable
data class LongStay(val stage: WorkStage, val task: String, val key: String, val title: String, val time: String)

/** [half] of the finished tasks took this long or less, and 85 of 100 took [most]. */
@Serializable
data class Finish(val half: String, val most: String, val count: Int)

/** Someone's work in progress, [here] and in every project; [full] when that is as much as one should have. */
@Serializable
data class Busy(val person: Person, val here: Int, val total: Int, val full: Boolean)

@Serializable
data class TimePart(val name: String, val person: Person? = null, val project: ProjectRef? = null, val shown: String, val percent: Int)

@Serializable
data class ProjectGain(
    val project: ProjectRef,
    val profit: String,
    val loss: Boolean,
    val margin: Int? = null,
    val revenue: String,
    val cost: String,
    /** What it costs in the end if it goes on like this. */
    val ending: String,
)

/** What a report to share is about. */
@Serializable
sealed interface ReportOf {
    /** The hours of every project. */
    @Serializable
    @SerialName("Time")
    data object Time : ReportOf

    /** For people who may see money. */
    @Serializable
    @SerialName("Profit")
    data object Profit : ReportOf

    /** Of every project when [project] is null. */
    @Serializable
    @SerialName("Insights")
    data class Insights(val project: String? = null, val weeks: Int) : ReportOf
}

/** A file for a spreadsheet. */
@Serializable
data class SharedReport(val name: String, val text: String)
