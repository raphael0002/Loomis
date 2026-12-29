package com.loomis.mobile.core

import com.loomis.mobile.ui.model.LinkRule
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** What waits for what in a plan (crates/mobile/src/message/schedule.rs). An id is that of a task or of a milestone. */
@Serializable
sealed interface ScheduleCall : Call {
    /** Has [after] wait for [before], or changes how it does. Replies with how many others that moved. */
    @Serializable
    @SerialName("LinkPlan")
    data class LinkPlan(val before: String, val after: String, val rule: LinkRule = LinkRule.FinishStart, val gap: Int = 0) : ScheduleCall

    @Serializable
    @SerialName("UnlinkPlan")
    data class UnlinkPlan(val before: String, val after: String) : ScheduleCall

    @Serializable
    @SerialName("LockPlan")
    data class LockPlan(val id: String, val locked: Boolean) : ScheduleCall

    /** Moves something with what is linked after it. Replies with how many others that moved. */
    @Serializable
    @SerialName("MovePlan")
    data class MovePlan(val id: String, val start: Int, val end: Int) : ScheduleCall
}
