package com.loomis.mobile.ui.model

import kotlinx.serialization.Serializable

/** An amount as people read it, and as they would type it. */
@Serializable
data class Amount(val shown: String, val typed: String)

/** A project's budget, what it paid for and how it bills. Whoever may set a budget but not see money gets the hours alone, without [money]. */
@Serializable
data class BudgetData(
    val today: Int,
    val project: ProjectRef,
    val hours: Gauge,
    val currency: String = "",
    val money: Gauge? = null,
    /** Time that no rate covers, so that its cost is missing. */
    val unrated: String? = null,
    val ending: Ending? = null,
    val gain: Gain? = null,
    /** Null for a way of billing that a newer Loomis has. */
    val billing: Billing? = null,
    val fee: Amount? = null,
    /** Billable time without a billed rate, which earns nothing. */
    val unbilled: String? = null,
    /** Newest first. */
    val expenses: List<Expense> = emptyList(),
    /** What they come to. */
    val spent: String = "",
    /** Used before, the most used first. */
    val categories: List<String> = emptyList(),
    /** Whose time costs something here, by name. */
    val rates: List<Rated> = emptyList(),
    val canBudget: Boolean,
    /** Whether this person may change how it bills and what it paid for. */
    val canSpend: Boolean = false,
    val canRate: Boolean = false,
)

@Serializable
enum class Billing { NonBillable, TimeMaterials, FixedFee }

/** A budget and what went of it. */
@Serializable
data class Gauge(
    val used: String,
    val budget: Amount? = null,
    /** Past 100 too; 0 without a budget. */
    val percent: Int,
    val strain: Strain,
    val outlook: Outlook? = null,
)

@Serializable
enum class Strain { Fine, Near, Over }

/** How long a budget lasts at the pace of the last four weeks. */
@Serializable
data class Outlook(
    val pace: String,
    val lasts: Lasts,
    /** The target date of the project, when the budget ends before it. */
    val before: Int? = null,
)

/** What a project costs in the end if it goes on like this. */
@Serializable
data class Ending(val cost: String, val left: String? = null, val over: Boolean)

@Serializable
data class Gain(val profit: String, val loss: Boolean, val margin: Int? = null, val revenue: String, val cost: String)

@Serializable
data class Expense(val id: String, val day: Int, val amount: Amount, val category: String, val note: String, val billable: Boolean)

/** Someone and the rate their time counts at in a project. */
@Serializable
data class Rated(val person: Person, val rate: HourRate? = null)

/** What an hour of someone costs and is billed at. */
@Serializable
data class HourRate(
    val id: String,
    /** Null for every project without its own. */
    val project: ProjectRef? = null,
    val cost: Amount,
    val bill: Amount? = null,
    /** What stays of a billed hour, in percent; below 0 it loses money. */
    val margin: Int? = null,
    val from: Int,
)

/** What an hour of everyone costs, for those who set it. */
@Serializable
data class RatesData(val today: Int, val currency: String, val people: List<Earner>, val projects: List<ProjectRef>)

@Serializable
data class Earner(
    val person: Person,
    /** The one that counts today where a project has none of its own. */
    val now: HourRate? = null,
    /** Those for every project first, the newest first. */
    val rates: List<HourRate>,
)

/** How a project bills from now on, with the [fee] as it was typed. */
@Serializable
data class Billed(val billing: Billing, val fee: String = "")
