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

    /** Sends words when their time comes. */
    @Serializable
    @SerialName("SendLater")
    data class SendLater(val channel: String, val thread: String?, val text: String, val mentions: List<String>, val atMs: Long) : Extra

    /** Gives a message that waits another time. */
    @Serializable
    @SerialName("MoveLater")
    data class MoveLater(val id: String, val atMs: Long) : Extra

    /** Sends a message that waits at once. */
    @Serializable
    @SerialName("SendWaiting")
    data class SendWaiting(val id: String) : Extra

    /** Does not send it. Replies with its words as [Unsent][com.loomis.mobile.ui.model.Unsent]. */
    @Serializable
    @SerialName("DropLater")
    data class DropLater(val id: String) : Extra

    /** Tells this person of a message again then, or no longer. */
    @Serializable
    @SerialName("Remind")
    data class Remind(val id: String, val atMs: Long? = null) : Extra

    /** Makes a file of what the microphone gave, which goes. Replies with [VoiceMade][com.loomis.mobile.ui.model.VoiceMade]. */
    @Serializable
    @SerialName("FinishVoice")
    data class FinishVoice(val path: String) : Extra

    /** Sends a file that [FinishVoice] made, about the message [replyTo], whose author hears nothing when [quiet]. */
    @Serializable
    @SerialName("SendVoice")
    data class SendVoice(
        val channel: String,
        val thread: String?,
        val path: String,
        val replyTo: String? = null,
        val quiet: Boolean = false,
    ) : Extra

    /** Replies with the path of a spoken message on this phone. */
    @Serializable
    @SerialName("HearVoice")
    data class HearVoice(val id: String) : Extra

    /** Keeps a chat among this person's favourites, or no longer. */
    @Serializable
    @SerialName("Favour")
    data class Favour(val channel: String, val on: Boolean) : Extra

    /** Keeps a chat in a [group], or in none. */
    @Serializable
    @SerialName("MoveToGroup")
    data class MoveToGroup(val channel: String, val group: String?) : Extra

    /** Moves a chat past its neighbour in its group or among the favourites. */
    @Serializable
    @SerialName("MoveInGroup")
    data class MoveInGroup(val channel: String, val up: Boolean) : Extra

    /** Makes a group with a chat in it. */
    @Serializable
    @SerialName("MakeGroup")
    data class MakeGroup(val name: String, val channel: String?) : Extra

    @Serializable
    @SerialName("NameGroup")
    data class NameGroup(val id: String, val name: String) : Extra

    /** Its chats go back among the others. */
    @Serializable
    @SerialName("RemoveGroup")
    data class RemoveGroup(val id: String) : Extra

    /** Adds an emoji of the workspace's own: the picture in the file at [path]. */
    @Serializable
    @SerialName("AddEmoji")
    data class AddEmoji(val name: String, val path: String) : Extra

    @Serializable
    @SerialName("RemoveEmoji")
    data class RemoveEmoji(val name: String) : Extra
}
