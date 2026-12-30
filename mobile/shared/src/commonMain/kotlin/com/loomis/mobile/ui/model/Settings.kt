package com.loomis.mobile.ui.model

import kotlinx.serialization.Serializable

@Serializable
enum class ProjectRole { Lead, Member, Viewer }

/** What a project is and who is in it. */
@Serializable
data class SettingsData(
    val today: Int,
    val project: ProjectRef,
    /** Only the people in it see it. */
    val private: Boolean,
    val archived: Boolean,
    val lead: Person? = null,
    /** Who can be the lead, by name. */
    val leads: List<Person>,
    val health: Health? = null,
    /** A person set it; it is not worked out. */
    val healthSet: Boolean,
    val start: Int? = null,
    val target: Int? = null,
    /** The people in it, in the order they joined. */
    val team: List<Teammate>,
    /** Everyone else who can be put in it, by name. */
    val others: List<Person>,
    val canManage: Boolean,
    /** Whether this person can bring tasks from another tracker into it. */
    val canImport: Boolean = false,
)

@Serializable
data class Teammate(
    val person: Person,
    val role: ProjectRole,
    /** Guests cannot. */
    val canLead: Boolean,
)
