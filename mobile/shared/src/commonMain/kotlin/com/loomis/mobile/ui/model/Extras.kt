package com.loomis.mobile.ui.model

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
