package com.loomis.mobile.ui.model

import androidx.compose.runtime.Immutable
import kotlinx.serialization.Serializable

/** Messages that were looked for, the newest first. */
@Serializable
data class FoundMessages(
    val items: List<FoundMessage> = emptyList(),
    val more: Boolean = false,
    /** The server did not answer: these are only the messages on this phone. */
    val offline: Boolean = false,
    /** Too little was asked for to look. */
    val idle: Boolean = false,
)

@Serializable
data class FoundMessage(val place: Place, val author: Person? = null, val text: List<Piece>, val createdMs: Long)

/** A part of a found text; [hit] when it is a word that was looked for. */
@Serializable
data class Piece(val text: String, val hit: Boolean = false)

/** One of the workspace's own emoji, which a text carries as ":name:". [by] is who added it, unless they left. */
@Immutable
@Serializable
data class OwnEmoji(val name: String, val picture: String, val by: String? = null)

/** Chats that this person keeps together, by their ids: in a group, or without an [id] as favourites. */
@Serializable
data class Kin(val id: String? = null, val name: String, val chats: List<String>)

/** How long a spoken message is, and how loud each part of it, from 0 to 100. */
@Immutable
@Serializable
data class Voice(val ms: Int, val bars: List<Int>)

@Serializable
data class VoiceMade(val path: String, val ms: Int, val bars: List<Int>)

/** A spoken message that waits in its chat until it is sent or removed. */
@Serializable
data class KeptVoice(val channel: String, val thread: String?, val made: VoiceMade)

/** Those of one [user] of this phone. */
@Serializable
data class KeptVoices(val user: String = "", val voices: List<KeptVoice> = emptyList())

/** A message that waits for its time to be sent; [failed] when that came and it could not be. */
@Serializable
data class Waiting(val id: String, val place: Place, val said: String, val atMs: Long, val failed: Boolean = false)

/** A poll under its question, as it stands for this person. */
@Immutable
@Serializable
data class Poll(
    val choices: List<PollChoice>,
    val many: Boolean = false,
    /** Nobody sees who chose what. */
    val secret: Boolean = false,
    /** How many people voted. */
    val voters: Int = 0,
    /** It has not ended; at [endsMs] it does by itself. */
    val open: Boolean = true,
    val endsMs: Long? = null,
    val canVote: Boolean = false,
    val canEnd: Boolean = false,
)

/** [names] are the first names of who chose it, and "You"; nobody when that is hidden. */
@Immutable
@Serializable
data class PollChoice(val text: String, val votes: Int = 0, val mine: Boolean = false, val names: List<String> = emptyList())
