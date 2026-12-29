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
}
