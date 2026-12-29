package com.loomis.mobile.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** Triage, templates and tasks that repeat (crates/mobile/src/message/triage.rs). */
@Serializable
sealed interface TriageCall : Call {
    @Serializable
    @SerialName("TriageTask")
    data class TriageTask(val task: String, val action: TriageAction) : TriageCall

    /** Keeps what a task is made of, under its title, to start others from. */
    @Serializable
    @SerialName("SaveTemplate")
    data class SaveTemplate(val task: String) : TriageCall

    @Serializable
    @SerialName("RemoveTemplate")
    data class RemoveTemplate(val id: String) : TriageCall

    /** Replies with the id of the task it made. */
    @Serializable
    @SerialName("StartTemplate")
    data class StartTemplate(val id: String) : TriageCall

    /** Makes a task from a template every so many days, the first one on the day [starts]. */
    @Serializable
    @SerialName("RepeatTemplate")
    data class RepeatTemplate(val id: String, val everyDays: Int, val starts: Int) : TriageCall

    @Serializable
    @SerialName("StopRepeat")
    data class StopRepeat(val id: String) : TriageCall
}

/** What happens to a task on triage: it goes there, into the project, or into the archive. */
@Serializable
enum class TriageAction { Send, Accept, Decline }
