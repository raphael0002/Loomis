package com.loomis.mobile.ui.model

import kotlinx.serialization.Serializable

/** What a project pays for again and again, for who may see money. */
@Serializable
data class SubscriptionsData(
    val today: Int,
    val project: ProjectRef,
    /** What a new price is in. */
    val currency: String,
    /** What the active ones come to, one for each currency. */
    val costs: List<SubscriptionCost>,
    /** The day of the next renewal, a late one too. */
    val next: Int? = null,
    /** How many are active. */
    val active: Int,
    /** The next to renew first within each group, the archived ones last. */
    val subscriptions: List<Subscription>,
    /** Who can look after one, by name. */
    val people: List<Person>,
    val canChange: Boolean,
)

@Serializable
data class SubscriptionCost(val month: String, val year: String, val kinds: List<KindCost> = emptyList())

/** What the active ones of a kind cost in a [month], in the smallest coin, and as people read it. */
@Serializable
data class KindCost(val kind: SubscriptionKind = SubscriptionKind.Other, val month: Long, val shown: String)

@Serializable
enum class SubscriptionKind { Domain, Hosting, Media, Email, Software, Other }

@Serializable
enum class CadenceUnit {
    Week,
    Month,
    Year,

    /** One of a newer Loomis. The words that came with it say which. */
    Unknown,
    ;

    companion object {
        val offered = entries - Unknown
    }
}

@Serializable
enum class SubscriptionState { Active, Paused, Cancelled }

/** Where a subscription stands, in the order the page lists them. Soon is within 30 days, Stopped is paused or cancelled. */
@Serializable
enum class Renews { Late, Soon, Later, Stopped, Archived }

@Serializable
data class Subscription(
    val id: String,
    val name: String,
    val provider: String,
    val kind: SubscriptionKind = SubscriptionKind.Other,
    val price: Amount,
    /** What it comes to in a month. */
    val month: String,
    /** "Yearly", "Every 3 months". */
    val rhythm: String,
    val every: Int,
    val unit: CadenceUnit,
    val started: Int? = null,
    val next: Int,
    /** It renews without anybody paying by hand. */
    val auto: Boolean,
    val state: SubscriptionState,
    val due: Renews,
    /** Whether a renewal can be recorded: not for one priced in a currency the workspace left. */
    val renewable: Boolean,
    val url: String,
    val note: String,
    val person: Person? = null,
) {
    fun draft() = SubscriptionDraft(name, provider, kind, price.typed, every, unit, started, next, auto, url, note, person?.id)
}

/** A subscription as someone typed it. */
@Serializable
data class SubscriptionDraft(
    val name: String,
    val provider: String = "",
    val kind: SubscriptionKind,
    val amount: String,
    val every: Int,
    val unit: CadenceUnit,
    val started: Int? = null,
    val next: Int,
    val auto: Boolean,
    val url: String = "",
    val note: String = "",
    val person: String? = null,
)
