package com.loomis.mobile.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** What came to the chats later (crates/mobile/src/message/extras.rs). */
@Serializable
sealed interface Extra : Call {
    /** Looks through every message this person may read; [skip] are there already. Replies with [FoundMessages][com.loomis.mobile.ui.model.FoundMessages]. */
    @Serializable
    @SerialName("SearchMessages")
    data class SearchMessages(
        val text: String,
        val channel: String? = null,
        val from: String? = null,
        val files: Boolean = false,
        val beforeMs: Long? = null,
        val skip: Int = 0,
    ) : Extra

    /** Asks everyone in a chat to choose. */
    @Serializable
    @SerialName("PostPoll")
    data class PostPoll(
        val channel: String,
        val thread: String?,
        val question: String,
        /** Empty ones are left out. */
        val options: List<String>,
        val many: Boolean = false,
        val secret: Boolean = false,
        val endsMs: Long? = null,
    ) : Extra

    /** Chooses an option by its place, or takes the choice back. */
    @Serializable
    @SerialName("Vote")
    data class Vote(val id: String, val option: Int) : Extra

    @Serializable
    @SerialName("ClosePoll")
    data class ClosePoll(val id: String) : Extra
}
