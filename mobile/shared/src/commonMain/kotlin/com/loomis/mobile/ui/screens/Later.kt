package com.loomis.mobile.ui.screens

import androidx.compose.runtime.Composable
import com.loomis.mobile.ui.parts.DayTile
import com.loomis.mobile.ui.parts.DayTime
import com.loomis.mobile.ui.parts.DaySheet
import com.loomis.mobile.ui.parts.Here
import com.loomis.mobile.ui.parts.LocalHere
import com.loomis.mobile.ui.parts.dayOf
import com.loomis.mobile.ui.parts.dueDay
import com.loomis.mobile.ui.parts.inside
import com.loomis.mobile.ui.parts.minuteOf
import com.loomis.mobile.ui.parts.msAt
import com.loomis.mobile.ui.parts.timeOf

/** A day without a time begins with the working day. */
private const val START_OF_WORK = 9 * 60

/** "tomorrow at 9:00 am", within a sentence. */
internal fun atText(ms: Long, here: Here): String = "${dueDay(dayOf(ms, here), here.today).inside} at ${timeOf(ms, here)}"

/** A moment in a form, which opens the days and the clock. */
@Composable
internal fun MomentTile(name: String, at: Long?, none: String, onClick: () -> Unit) =
    DayTile(name, at?.let { atText(it, LocalHere.current).replaceFirstChar(Char::uppercase) } ?: none, onClick)

/** The day, or the time on the day that is chosen; nothing takes the moment away. */
@Composable
internal fun MomentSheet(title: String, at: Long?, onPick: (Long?) -> Unit, onClosed: () -> Unit) {
    val here = LocalHere.current
    val minute = at?.let { minuteOf(it, here) }
    DaySheet(
        title,
        at?.let { dayOf(it, here) },
        here.today,
        { day -> onPick(day?.let { msAt(it, minute ?: START_OF_WORK, here) }) },
        onClosed,
        time = DayTime(minute) { day, time -> onPick(msAt(day, time ?: START_OF_WORK, here)) },
    )
}
