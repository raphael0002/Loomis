package com.loomis.mobile.ui.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** Everyone in the workspace, and who is asked to join. */
@Serializable
data class PeopleData(
    /** By name. */
    val members: List<Member>,
    val suspended: List<Member>,
    /** Those nobody answered yet, the last to expire first. */
    val invitations: List<Invited>,
    /** What an invitation can hold; null for someone who may not invite. */
    val inviting: Inviting? = null,
)

@Serializable
data class Member(
    val person: Person,
    val me: Boolean,
    /** Empty for whoever may not see it. */
    val email: String,
    val title: String,
    val role: String,
    /** Their role sees every project. */
    val everywhere: Boolean,
    /** How many they are in. */
    val projects: Int,
    val lead: Person? = null,
    /** Whether they see money. Null for whoever looks after neither people nor roles. */
    val finance: Boolean? = null,
    val banned: Boolean,
)

/** Someone who was asked to join. Whoever is signed in may give the role, and so send it again or cancel it, when they [can change][canChange] it. */
@Serializable
data class Invited(val id: String, val email: String, val role: String, val by: Person? = null, val expiresMs: Long, val canChange: Boolean = true)

@Serializable
data class Inviting(
    val roles: List<RoleOffer>,
    /** The one most people get. */
    val usual: String,
    /** The name of the one the invite link gives. */
    val byLink: String,
    /** Those they can be put in, by name. */
    val projects: List<ProjectRef>,
)

@Serializable
data class RoleOffer(val id: String, val name: String, val about: String, val guest: Boolean, val everywhere: Boolean)

/** Someone, and what can be changed about them; a list is empty when nothing can. */
@Serializable
data class MemberData(
    val member: Member,
    val role: String? = null,
    val roles: List<RoleOffer>,
    val leads: List<Person>,
    /** Their projects, and those they can be put in, by name. */
    val projects: List<InProject>,
    /** Why finance access cannot be given or taken. */
    val financeFixed: String? = null,
    val suspended: Boolean,
    /** They can be signed out, and let back in. */
    val canManage: Boolean,
    /** Their second step can be taken away, for a lost phone. */
    val canResetStep: Boolean = false,
)

@Serializable
data class InProject(val project: ProjectRef, val role: ProjectRole? = null, val canChange: Boolean, val canLead: Boolean)

@Serializable
data class RolesData(val roles: List<Role>)

@Serializable
data class Role(
    val id: String,
    val name: String,
    val about: String,
    val guest: Boolean,
    /** Made here, so its name can change too. */
    val custom: Boolean,
    val rights: List<Right>,
    /** Who has it, by name. */
    val holders: List<Person>,
    val canEdit: Boolean,
    /** A new role can start from it. */
    val canCopy: Boolean,
)

@Serializable
enum class Level { No, Own, Team, All }

/** What a role can allow; the core sends every one of them. */
@Serializable
enum class Permission {
    SeeProjects, EditTasks, PlanTimeline, CreateProjects,
    SeeTime, ApproveTime, SeePeople,
    SeeBudgets, SeeRates, ManageBilling,
    PostPublicly, CreateChannels, TellEveryone, CallPeople, ShareScreen, ModerateCalls, ModeratePeople,
    ManageMembers, ManageRoles, ReadAudit,
}

@Serializable
data class Right(
    val permission: Permission,
    val level: Level,
    /** What it can be set to by this person. */
    val levels: List<Level>,
    /** No guest ever has it. */
    val notForGuests: Boolean,
)

@Serializable
data class Grant(val permission: Permission, val level: Level)

/** The addresses in what somebody typed or pasted. */
@Serializable
data class Addressed(
    val emails: List<String>,
    /** Why some of them cannot be invited. */
    val wrong: List<String>,
    /** Those that are not of this person's company. */
    val outside: List<String>,
)

/** The link everyone of the company can join with; without a [url] it is off, without a [domain] there can be none. */
@Serializable
data class InviteLink(val url: String? = null, val domain: String? = null, @SerialName("expires_ms") val expiresMs: Long? = null)

@Serializable
enum class LinkChange {
    @SerialName("on")
    On,

    @SerialName("off")
    Off,

    @SerialName("reset")
    Reset,
}
