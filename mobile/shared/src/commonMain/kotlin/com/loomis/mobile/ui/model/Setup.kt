package com.loomis.mobile.ui.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** The settings that only some people have (crates/mobile/src/message/setup.rs). */
@Serializable
enum class Offer { Workspace, Security, Audit, Connections, NewWorkspace }

/** Who can create projects; admins always can. */
@Serializable
enum class Makers(val label: String) {
    Admins("Admins only"),
    Leads("Admins and team leads"),
    Everyone("Everyone except guests"),
}

@Serializable
data class ProfileData(
    val name: String,
    /** What they do; empty when they have not said. */
    val title: String,
    val email: String,
    /** The usual day, in minutes after midnight: both or neither. */
    val starts: Int? = null,
    val ends: Int? = null,
    val weekMinutes: Int,
    val canSetWeek: Boolean,
    val zone: String,
)

@Serializable
data class WorkspaceData(
    val name: String,
    val zone: String,
    /** Whether this person may change what is not said to be otherwise. */
    val canRun: Boolean,
    /** Null for whoever sees no money. */
    val money: MoneyIn? = null,
    /** Null when the roles say something else. */
    val makers: Makers? = null,
    val canSetMakers: Boolean,
    /** Monday first. */
    val week: List<Boolean>,
    val dayMinutes: Int,
    val daysOff: List<Off>,
    val today: Int,
)

/** What the workspace counts money in. */
@Serializable
data class MoneyIn(
    val code: String? = null,
    val canChange: Boolean,
    /** Rates or budgets use it, and until they are gone it stays. */
    val inUse: Boolean,
)

/** A day off for everyone. */
@Serializable
data class Off(val day: Int, val name: String)

@Serializable
data class SecurityData(
    val ways: List<Way>,
    val idleDays: Int? = null,
    /** The days one can choose, besides never. */
    val idleChoices: List<Int>,
    val sessionDays: Int? = null,
    val sessionChoices: List<Int> = emptyList(),
    /** The only domains whose addresses get in; none for all. */
    val domains: List<String> = emptyList(),
    /** Whether everybody needs a second step. */
    val secondStep: Boolean = false,
)

/** This person's own second step: the six-digit codes of an app. */
@Serializable
data class SecondStep(
    /** Whether the server can keep one. */
    val offered: Boolean,
    val on: Boolean,
    /** Whether this sign-in passed it. */
    val passed: Boolean,
    /** How many spare codes are left. */
    val spare: Int,
    /** Whether the server knows it, and the other rules that came with it. */
    val known: Boolean = true,
)

/** What a code app is given, to type in or as a [link]. No data class: that would write it out in a log. */
@Serializable
class SecondStepSecret(val secret: String, val link: String)

@Serializable
class SecondStepCodes(val spare: List<String> = emptyList())

/** A way to sign in. The [last] one stays on. */
@Serializable
data class Way(val provider: Provider, val on: Boolean, val last: Boolean)

/** Where task updates go besides here. */
@Serializable
data class ConnectionsData(
    /** Those this person can connect, by name. */
    val projects: List<ProjectRef>,
    val hooks: List<Hook>,
)

/** The chat apps a project can post to. */
@Serializable
enum class HookKind { Slack, Teams }

/** A project that posts to a chat app. Of its address only the [host] is known here. */
@Serializable
data class Hook(val id: String, val project: ProjectRef, val kind: HookKind, val host: String)

@Serializable
data class SignedInOn(
    val id: String,
    /** Empty when the device gave no name. */
    val device: String,
    val lastUsedMs: Long,
    /** This phone. */
    val here: Boolean,
)

@Serializable
enum class AuditKind {
    @SerialName("private")
    Private,

    @SerialName("role")
    Role,

    @SerialName("member")
    Member,

    /** Asked for, it finds the sign-ins too. */
    @SerialName("security")
    Security,

    /** Projects, tasks, rates and connections that were taken away, brought back or changed. */
    @SerialName("work")
    Work,

    @SerialName("sign_in")
    SignIn,

    /** A kind from a newer server. */
    @SerialName("unknown")
    Unknown,
}

@Serializable
data class AuditCount(val kind: AuditKind, val count: Long)

@Serializable
data class AuditLog(
    val entries: List<Audited>,
    val more: Boolean,
    /** How many of each kind there are; with the newest entries only. */
    val counts: List<AuditCount> = emptyList(),
)

@Serializable
data class Audited(
    val id: String,
    val atMs: Long,
    val by: Person? = null,
    /** Whoever did it is not in the workspace any more; without them and [by] nobody was signed in. */
    val left: Boolean,
    val what: String,
    val kind: AuditKind = AuditKind.Unknown,
    /** Empty when it was not done from a named device. */
    val device: String,
    /** "Loomis 0.4.0 on Windows"; empty when unknown. */
    val app: String = "",
    val ip: String? = null,
    /** What the person had signed in with. */
    val provider: Provider? = null,
    val session: String? = null,
)

/** What an export would make. */
@Serializable
data class ImportSeen(
    val format: String,
    val tasks: Int,
    /** The titles of the first few. */
    val first: List<String>,
    /** The statuses of the project that get some. */
    val lands: List<ImportLands>,
    /** "Row 3 has no title and will be left out." */
    val leftOut: String? = null,
    /** Why there is nothing to import. */
    val problem: String? = null,
)

@Serializable
data class ImportLands(val name: String, val tasks: Int)
