package com.loomis.mobile.ui.parts

import com.loomis.mobile.ui.model.Person
import com.loomis.mobile.ui.model.Plan
import com.loomis.mobile.ui.model.Presence
import com.loomis.mobile.ui.model.Priority
import com.loomis.mobile.ui.model.Reach
import com.loomis.mobile.ui.model.Reaction
import com.loomis.mobile.ui.model.Status
import kotlin.math.abs
import kotlin.time.Clock

private val WEEKDAYS = listOf("Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday")
internal val MONTHS = listOf(
    "January", "February", "March", "April", "May", "June",
    "July", "August", "September", "October", "November", "December",
)

const val DAY_MS = 86_400_000L

/** 0 is Monday. 1970-01-01 was a Thursday. */
internal fun weekday(day: Int): Int = (day + 3).mod(7)

internal fun weekdayName(day: Int): String = WEEKDAYS[weekday(day)]

/** Year, month 1 to 12 and day of the month of an epoch day (Hinnant's civil_from_days). */
internal fun civil(day: Int): Triple<Int, Int, Int> {
    val shifted = day + 719_468
    val era = shifted.floorDiv(146_097)
    val dayOfEra = shifted - era * 146_097
    val yearOfEra = (dayOfEra - dayOfEra / 1460 + dayOfEra / 36_524 - dayOfEra / 146_096) / 365
    val dayOfYear = dayOfEra - (365 * yearOfEra + yearOfEra / 4 - yearOfEra / 100)
    val shiftedMonth = (5 * dayOfYear + 2) / 153
    val month = if (shiftedMonth < 10) shiftedMonth + 3 else shiftedMonth - 9
    return Triple(yearOfEra + era * 400 + if (month <= 2) 1 else 0, month, dayOfYear - (153 * shiftedMonth + 2) / 5 + 1)
}

/** "Friday, December 11". */
internal fun longDay(day: Int): String {
    val (_, month, date) = civil(day)
    return "${weekdayName(day)}, ${MONTHS[month - 1]} $date"
}

/** "Dec 11", with the year when it is another one and not near. */
internal fun shortDay(day: Int, today: Int): String {
    val (year, month, date) = civil(day)
    val short = "${MONTHS[month - 1].take(3)} $date"
    return if (year == civil(today).first || abs(day - today) < 183) short else "$short, $year"
}

/** "Dec 1 – Dec 12", or "Dec 1" for that day alone. */
internal fun daysBetween(from: Int, to: Int, today: Int): String =
    if (from == to) shortDay(from, today) else "${shortDay(from, today)} – ${shortDay(to, today)}"

/** "Today", "Tomorrow", else the date. */
internal fun dueDay(day: Int, today: Int): String = when (day - today) {
    0 -> "Today"
    1 -> "Tomorrow"
    else -> shortDay(day, today)
}

/** "Jan 5, in 8 days", "Jan 5, today", "Jan 5, 3 days late": the day something is planned for. */
internal fun planDay(day: Int, today: Int): String {
    val left = day - today
    val far = if (left == 0) "today" else if (left > 0) "in ${count(left, "day")}" else "${count(-left, "day")} late"
    return "${shortDay(day, today)}, $far"
}

/** A first day that has passed is not late. */
internal fun firstDay(day: Int, today: Int): String = if (day < today) shortDay(day, today) else planDay(day, today)

/** When a milestone or a release is planned for, or went out. */
internal fun Plan.whenWords(today: Int): String = when {
    released != null -> "Released ${shortDay(released, today)}"
    day == null -> "No date"
    reach == Reach.Reached -> shortDay(day, today)
    else -> planDay(day, today)
}

/** "6 of 10 tasks done". */
internal fun Plan.doneWords(): String = if (total == 0) (if (released != null) "No tasks" else "No tasks yet") else "$done of ${count(total, "task")} done"

/** "Tomorrow, 5:00 pm", or the day alone when no time was given. */
internal fun dueAt(day: Int, minute: Int?, here: Here): String =
    listOfNotNull(dueDay(day, here.today), minute?.let { clockTime(it, here.fullDay) }).joinToString()

/** The same words within a sentence: "today", but "Dec 11". */
internal val String.inside: String
    get() = if (this == "Today" || this == "Tomorrow" || this == "Yesterday" || this == "Now") lowercase() else this

/** "Dec 7 – 13", "Nov 30 – Dec 6". */
internal fun weekSpan(monday: Int, today: Int): String {
    val sunday = monday + 6
    val end = if (civil(monday).second == civil(sunday).second) "${civil(sunday).third}" else shortDay(sunday, today)
    return "${shortDay(monday, today)} – $end"
}

/** "5h 12m", "0h 45m": the same width for every length, so columns of them line up. */
internal fun hm(minutes: Int): String = "${minutes / 60}h ${(minutes % 60).toString().padStart(2, '0')}m"

/** "8h", "7h 30m": a target, where nothing lines up. */
internal fun target(minutes: Int): String = if (minutes % 60 == 0) "${minutes / 60}h" else hm(minutes)

internal fun spokenDuration(minutes: Int): String = when {
    minutes < 60 -> count(minutes, "minute")
    minutes % 60 == 0 -> count(minutes / 60, "hour")
    else -> "${count(minutes / 60, "hour")} ${count(minutes % 60, "minute")}"
}

/** "0:42:26". */
internal fun clock(seconds: Long): String {
    fun two(n: Long) = n.toString().padStart(2, '0')
    return "${seconds / 3600}:${two(seconds / 60 % 60)}:${two(seconds % 60)}"
}

/** "0:42", or "1:05:09" from an hour on. */
internal fun callClock(seconds: Long): String = clock(seconds).let { if (seconds < 3600) it.substringAfter(':').removePrefix("0") else it }

internal fun nowMs(): Long = Clock.System.now().toEpochMilliseconds()

/** "Now", "9:42 am", "Yesterday", "Dec 9". */
internal fun moment(ms: Long, here: Here, now: Long = nowMs()): String {
    val local = here.local(ms)
    val day = local.floorDiv(DAY_MS).toInt()
    val today = here.local(now).floorDiv(DAY_MS).toInt()
    if (now - ms < 60_000) return "Now"
    if (day == today - 1) return "Yesterday"
    if (day != today) return shortDay(day, today)
    return timeOf(ms, here)
}

internal fun dayOf(ms: Long, here: Here): Int = here.local(ms).floorDiv(DAY_MS).toInt()

internal fun minuteOf(ms: Long, here: Here): Int = (here.local(ms).mod(DAY_MS) / 60_000).toInt()

/** "Today", "Yesterday", else the date. */
internal fun pastDay(day: Int, today: Int): String = when (day) {
    today -> "Today"
    today - 1 -> "Yesterday"
    else -> shortDay(day, today)
}

/** "9:42 am", or "9:42" on a phone that counts to 24. */
internal fun timeOf(ms: Long, here: Here): String {
    val local = here.local(ms)
    return clockTime((local.mod(DAY_MS) / 60_000).toInt(), here.fullDay)
}

/** The same for [minutes] after midnight. */
internal fun clockTime(minutes: Int, fullDay: Boolean): String {
    val hour = minutes / 60
    val end = (minutes % 60).toString().padStart(2, '0')
    if (fullDay) return "$hour:$end"
    // The two never stand on different lines.
    return "${(hour + 11) % 12 + 1}:$end\u00A0${if (hour < 12) "am" else "pm"}"
}

internal val Presence.label: String
    get() = when (this) {
        Presence.Online -> "Online"
        Presence.Away -> "Away"
        Presence.InCall -> "In a call"
        Presence.DoNotDisturb -> "Do not disturb"
        Presence.Offline -> "Offline"
    }

/** When something ends: "10:50 am" today, "Dec 9, 8:00 am" on another day. */
internal fun endOf(ms: Long, here: Here, now: Long = nowMs()): String {
    val day = here.local(ms).floorDiv(DAY_MS).toInt()
    val today = here.local(now).floorDiv(DAY_MS).toInt()
    val time = timeOf(ms, here)
    return if (day == today) time else "${dueDay(day, today).inside}, $time"
}

/** "Do not disturb until 3:00 pm", "Last seen at 9:42 am". */
internal fun Status.words(here: Here, now: Long = nowMs()): String {
    if (presence == Presence.DoNotDisturb && untilMs != null) return "Do not disturb until ${endOf(untilMs, here, now)}"
    if (presence != Presence.Offline || lastSeenMs == null) return presence.label
    if (now - lastSeenMs < 60_000) return "Last seen just now"
    val today = here.local(lastSeenMs).floorDiv(DAY_MS) == here.local(now).floorDiv(DAY_MS)
    return "Last seen ${if (today) "at ${timeOf(lastSeenMs, here)}" else moment(lastSeenMs, here, now).inside}"
}

/** The same with what the person wrote. */
internal fun Status.line(here: Here, now: Long = nowMs()): String = listOf(words(here, now), text).filter { it.isNotEmpty() }.joinToString(" · ")

/** The moment [days] from today when a clock shows [minute]. */
internal fun atMinute(minute: Int, days: Int, here: Here, now: Long = nowMs()): Long {
    val local = here.local(now)
    return now - local.mod(DAY_MS) + days * DAY_MS + minute * 60_000L
}

/** The moment a clock shows [minute] on [day]. */
internal fun msAt(day: Int, minute: Int, here: Here): Long {
    val wall = day * DAY_MS + minute * 60_000L
    // How far local time is ahead then, first guessed and then read where it counts.
    val near = wall - (here.local(wall) - wall)
    return wall - (here.local(near) - near)
}

/** The next time a clock shows [minute]. */
internal fun nextTime(minute: Int, here: Here, now: Long = nowMs()): Long =
    atMinute(minute, 0, here, now).takeIf { it > now } ?: atMinute(minute, 1, here, now)

/** "412 KB", "1.8 MB", "2.4 GB". */
internal fun fileSize(bytes: Long): String {
    val kb = (bytes + 1023) / 1024
    if (kb < 1000) return "$kb KB"
    val unit = if (bytes < 1L shl 30) 1L shl 20 else 1L shl 30
    val tenths = (bytes * 10 + unit / 2) / unit
    return "${tenths / 10}.${tenths % 10} ${if (unit == 1L shl 20) "MB" else "GB"}"
}

internal fun count(n: Int, what: String, many: String = "${what}s"): String = if (n == 1) "1 $what" else "$n $many"

internal val Person.first: String get() = name.substringBefore(' ')

/** The first name, or the whole one where [people] holds two of it. */
internal fun Person.among(people: List<Person>): String = if (people.count { it.first == first } > 1) name else first

internal fun initials(name: String): String =
    name.split(' ').filter { it.isNotBlank() }.let { words ->
        when (words.size) {
            0 -> "?"
            1 -> words[0].take(2)
            else -> "${words.first().first()}${words.last().first()}"
        }
    }.uppercase()

internal val Priority.label: String
    get() = if (this == Priority.None) "No priority" else name

/** The six reactions people can give, as the desktop shows them. */
internal val Reaction.emoji: String
    get() = when (this) {
        Reaction.ThumbsUp -> "👍"
        Reaction.Heart -> "❤️"
        Reaction.Party -> "🎉"
        Reaction.Laugh -> "😄"
        Reaction.Eyes -> "👀"
        Reaction.Thanks -> "🙏"
    }
