package com.loomis.mobile.core

import com.loomis.mobile.ui.model.AuditKind
import com.loomis.mobile.ui.model.HookKind
import com.loomis.mobile.ui.model.Makers
import com.loomis.mobile.ui.model.Provider
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** The settings (crates/mobile/src/message/setup.rs). */
@Serializable
sealed interface Setup : Call {
    @Serializable
    @SerialName("EditProfile")
    data class EditProfile(val change: ProfileChange) : Setup

    /** This person's own agreed week, as typed: "38" or "37h 30m". */
    @Serializable
    @SerialName("SetHours")
    data class SetHours(val text: String) : Setup

    @Serializable
    @SerialName("RenameWorkspace")
    data class RenameWorkspace(val name: String) : Setup

    /** Replies with the names of all there are. */
    @Serializable
    @SerialName("TimeZones")
    data object TimeZones : Setup

    @Serializable
    @SerialName("SetTimeZone")
    data class SetTimeZone(val name: String) : Setup

    @Serializable
    @SerialName("SetCurrency")
    data class SetCurrency(val code: String) : Setup

    @Serializable
    @SerialName("SetMakers")
    data class SetMakers(val makers: Makers) : Setup

    /** The [week] starts on Monday. */
    @Serializable
    @SerialName("SetWorkWeek")
    data class SetWorkWeek(val week: List<Boolean>, val dayMinutes: Int) : Setup

    /** Nobody works on this day, or without a [name] everyone does again. */
    @Serializable
    @SerialName("SetDayOff")
    data class SetDayOff(val day: Int, val name: String? = null) : Setup

    @Serializable
    @SerialName("SetSignIn")
    data class SetSignIn(val provider: Provider, val on: Boolean) : Setup

    /** After how many [days] without use people have to sign in again; never without one. */
    @Serializable
    @SerialName("SetIdle")
    data class SetIdle(val days: Int? = null) : Setup

    /** How many [days] after they signed in people have to do so again; never without one. */
    @Serializable
    @SerialName("SetSessionDays")
    data class SetSessionDays(val days: Int? = null) : Setup

    /** Lets in only addresses of the domains in [text], split by commas or spaces; all of them without one. */
    @Serializable
    @SerialName("SetDomains")
    data class SetDomains(val text: String) : Setup

    @Serializable
    @SerialName("AskSecondStep")
    data class AskSecondStep(val on: Boolean) : Setup

    /** Has everybody sign in again for this workspace, whoever asks for it too. */
    @Serializable
    @SerialName("SignEverybodyOut")
    data object SignEverybodyOut : Setup

    /** Replies with this person's own [SecondStep][com.loomis.mobile.ui.model.SecondStep]. */
    @Serializable
    @SerialName("SecondStep")
    data object SecondStep : Setup

    /** Replies with a new [SecondStepSecret][com.loomis.mobile.ui.model.SecondStepSecret], which counts from its first right code on. */
    @Serializable
    @SerialName("BeginSecondStep")
    data object BeginSecondStep : Setup

    /** Replies with [SecondStepCodes][com.loomis.mobile.ui.model.SecondStepCodes]: the first right code of all brings the spare ones. */
    @Serializable
    @SerialName("PassSecondStep")
    data class PassSecondStep(val code: String) : Setup

    @Serializable
    @SerialName("EndSecondStep")
    data class EndSecondStep(val code: String) : Setup

    /** Ends this sign-in and shows where to sign in, which leads back to this workspace. */
    @Serializable
    @SerialName("SignInAgain")
    data object SignInAgain : Setup

    /** Makes a workspace and opens it. */
    @Serializable
    @SerialName("MakeWorkspace")
    data class MakeWorkspace(val name: String) : Setup

    /** Where this person is signed in; replies with a list of [SignedInOn][com.loomis.mobile.ui.model.SignedInOn]. */
    @Serializable
    @SerialName("Devices")
    data object Devices : Setup

    /** Signs this person out on another of their devices. */
    @Serializable
    @SerialName("EndDevice")
    data class EndDevice(val id: String) : Setup

    /** Replies with an [AuditLog][com.loomis.mobile.ui.model.AuditLog]: the newest entries, or those older than [before]. */
    @Serializable
    @SerialName("Audit")
    data class Audit(
        val kind: AuditKind? = null,
        val text: String = "",
        val before: String? = null,
        val person: String? = null,
        val ip: String? = null,
        val fromMs: Long? = null,
        val untilMs: Long? = null,
    ) : Setup

    /** Posts a project's task updates to the channel behind an address. */
    @Serializable
    @SerialName("ConnectHook")
    data class ConnectHook(val project: String, val kind: HookKind, val url: String) : Setup

    @Serializable
    @SerialName("RemoveHook")
    data class RemoveHook(val id: String) : Setup

    /** Reads the export at [path]; replies with `ImportSeen` and makes nothing yet. Without a [format] its columns tell. */
    @Serializable
    @SerialName("ReadImport")
    data class ReadImport(val project: String, val path: String, val format: String? = null) : Setup

    /** Makes the tasks of the export at [path]; replies with what came of it, in words. */
    @Serializable
    @SerialName("Import")
    data class Import(val project: String, val path: String, val format: String) : Setup
}

@Serializable
sealed interface ProfileChange {
    @Serializable
    @SerialName("Name")
    data class Name(val value: String) : ProfileChange

    @Serializable
    @SerialName("Title")
    data class Title(val value: String) : ProfileChange

    /** When the usual day starts and ends, in minutes after midnight; neither says nothing. */
    @Serializable
    @SerialName("Day")
    data class Day(val starts: Int? = null, val ends: Int? = null) : ProfileChange
}
