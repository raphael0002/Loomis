package com.loomis.mobile.ui.model

import kotlinx.serialization.Serializable

/** What a channel is and what is kept in it. */
@Serializable
data class ChannelData(
    val chat: Chat,
    val madeBy: Person? = null,
    val madeMs: Long,
    /** How many fit in its call, where that is limited, and how many without a limit. */
    val places: Int? = null,
    val placesMax: Int,
    val pins: Int,
    val decisions: List<Decision>,
    /** Those named in its newest messages. */
    val tasks: List<Task>,
    val files: List<File>,
    /** This person first, then by name. */
    val people: List<Seated>,
    val banned: List<Banned>,
    val canManage: Boolean,
    /** Who can be added; empty for someone who may not. */
    val others: List<Person>,
    val canLeave: Boolean,
    /** Only chosen people write here, and who does for someone who may change that. */
    val chosen: Boolean,
    val writers: WhoWrites? = null,
)

/** Someone in a channel. */
@Serializable
data class Seated(val person: Person, val role: String, val status: Status, val moderates: Boolean)

/** Someone who may not come back into a channel. [person] is unset once they left the workspace. */
@Serializable
data class Banned(val user: String, val person: Person? = null, val by: Person? = null, val atMs: Long, val reason: String)

/** What was decided in every channel this person sees, the last first. Some may be missing until it is [loaded]. */
@Serializable
data class DecisionsData(val items: List<Decision>, val loaded: Boolean, val older: Boolean)

/** A message that is a decision; [by] is who said so. */
@Serializable
data class Decision(val message: Message, val place: Place, val by: Person? = null, val atMs: Long)
