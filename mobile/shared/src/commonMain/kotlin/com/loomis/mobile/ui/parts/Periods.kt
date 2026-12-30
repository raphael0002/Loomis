package com.loomis.mobile.ui.parts

import com.loomis.mobile.ui.model.Every
import com.loomis.mobile.ui.model.Period

/** The week or month that [day] is in. */
internal fun periodOf(every: Every, day: Int): Period = Period(every, if (every == Every.Week) day - weekday(day) else day - civil(day).third + 1)

// No month is longer than 31 days, and none shorter than 28.
internal fun Period.next(): Period = periodOf(every, first + if (every == Every.Week) 7 else 31)

internal fun Period.before(): Period = periodOf(every, first - 1)

/** "Dec 28 – Jan 3", "December 2026". */
internal fun Period.days(today: Int): String = if (every == Every.Week) {
    weekSpan(first, today)
} else {
    civil(first).let { (year, month) -> "${MONTHS[month - 1]} $year" }
}

/** "This week"; null for one further away. */
internal fun Period.near(today: Int): String? {
    val now = periodOf(every, today)
    val which = when (this) {
        now.before() -> "Last"
        now -> "This"
        now.next() -> "Next"
        else -> return null
    }
    return "$which ${every.name.lowercase()}"
}
