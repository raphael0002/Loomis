package com.loomis.mobile.ui.model

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** What rings for this person and whom they ring. All times are by this phone's clock. */
@Serializable
data class CallsData(
    val coming: List<Coming>,
    val going: List<Rings>,
    val ringsFrom: RingsFrom,
    /** What can be said with one touch when declining. */
    val answers: List<String>,
    /** How far the server's clock is ahead of this phone's; null until it is known. */
    val aheadMs: Long? = null,
)

@Serializable
data class Coming(
    val channel: String,
    /** The channel's, or the other person's in a direct one. */
    val name: String,
    val by: Person,
    val untilMs: Long,
    /** This person is in another call: a small card and one soft sound. */
    val soft: Boolean,
)

/** How it goes, or went, with someone this person rang. */
@Serializable
data class Rings(
    val channel: String,
    val person: Person,
    val untilMs: Long,
    val went: RingWent,
    val said: String = "",
    val quietUntil: Long? = null,
    val inCall: Boolean = false,
    /** They were rung too often: not before then. */
    val againMs: Long? = null,
)

@Serializable
enum class RingWent { Rings, Accepted, Declined, NoAnswer, Quiet }

/** Whose calls ring. */
@Serializable
enum class RingsFrom { All, Shared, Nobody }

@Serializable
enum class CallWent { Runs, Over, Missed }

/** A call as its line in the chat shows it. */
@Serializable
data class CallLine(val went: CallWent, val beganMs: Long, val metMs: Long? = null, val endedMs: Long? = null, val people: List<Person>)

/** The call of a channel, also while nobody is in it. */
@Serializable
data class VoiceData(
    val channel: String,
    val name: String,
    val direct: Boolean,
    val beganMs: Long? = null,
    val about: String = "",
    val places: Int,
    val seats: List<Seat>,
    val maySpeak: Boolean,
    /** This person may show a screen or a camera in it. */
    val mayShow: Boolean = false,
    val invite: List<Invitee>,
    /** Someone moved this person from here to another call. */
    val moved: MovedTo? = null,
    val aloneAsksMs: Long,
    val aloneLeavesMs: Long,
) {
    val me: Seat? get() = seats.find { it.me }
    val others: Int get() = seats.count { !it.me }
}

@Serializable
data class Seat(
    val person: Person,
    val me: Boolean = false,
    val muted: Boolean = false,
    val soundOff: Boolean = false,
    /** First name of who muted them for everyone. */
    val mutedBy: String? = null,
    val soundOffBy: String? = null,
    val shows: Shows = Shows(),
)

/** What someone shows in a call beside their voice. */
@Serializable
enum class Show { Screen, Camera }

@Serializable
data class Shows(val screen: Boolean = false, val camera: Boolean = false) {
    operator fun contains(show: Show): Boolean = if (show == Show.Screen) screen else camera

    fun with(show: Show, on: Boolean): Shows = if (show == Show.Screen) copy(screen = on) else copy(camera = on)
}

/** Someone who can be rung into a call; one who [joins] has to be put into the channel first. */
@Serializable
data class Invitee(val person: Person, val status: Status, val joins: Boolean)

@Serializable
data class MovedTo(val channel: String, val name: String, val by: String)

/** The way into a call. */
@Serializable
sealed interface Door {
    @Serializable
    @SerialName("Open")
    class Open(val url: String, val pass: String) : Door

    @Serializable
    @SerialName("NoAccess")
    data object NoAccess : Door

    @Serializable
    @SerialName("Full")
    data object Full : Door

    @Serializable
    @SerialName("Off")
    data object Off : Door

    @Serializable
    @SerialName("Offline")
    data object Offline : Door
}

/** Someone who was not rung. */
/** The [channel] made for a call with several people, and those who were not rung. */
@Serializable
data class Called(val channel: String, val refused: List<NotRung>)

@Serializable
data class NotRung(val user: String, val here: Boolean, val why: String)

/** A person, with what one may do with them. */
@Serializable
data class PersonData(
    val person: Person,
    val me: Boolean,
    val role: String,
    val status: Status,
    /** The direct channel with them, whether it exists yet or not. */
    val direct: String,
    val mayMessage: Boolean,
    val mayCall: Boolean,
    val callRuns: Boolean,
    val channel: String? = null,
    /** They are in the call of that channel, and one may act on them there. */
    val inCall: InCallNow? = null,
    val manager: Boolean? = null,
    val mayRemove: Boolean,
    val mayBan: Boolean,
    val mayTimeOut: Boolean,
    val maySuspend: Boolean,
    val mayBanWorkspace: Boolean,
    val timedOutUntil: Long? = null,
    val timeOutsMs: List<Long>,
    val wipeDays: List<Int>,
    val reasonMax: Int,
)

@Serializable
data class InCallNow(val muted: Boolean, val soundOff: Boolean, val moves: List<MoveTo>)

@Serializable
data class MoveTo(val channel: String, val name: String, val people: Int)

/** Keeping someone out, or letting them back in. */
@Serializable
sealed interface Keep {
    @Serializable
    @SerialName("TimeOut")
    data class TimeOut(val lengthMs: Long? = null) : Keep

    @Serializable
    @SerialName("Channel")
    data class Channel(val channel: String, val wipeDays: Int? = null) : Keep

    @Serializable
    @SerialName("Suspend")
    data object Suspend : Keep

    @Serializable
    @SerialName("Workspace")
    data class Workspace(val wipeDays: Int? = null) : Keep
}

/** What a moderator does to someone in a call. */
@Serializable
sealed interface CallAction {
    @Serializable
    @SerialName("Mute")
    data class Mute(val on: Boolean) : CallAction

    @Serializable
    @SerialName("SoundOff")
    data class SoundOff(val on: Boolean) : CallAction

    @Serializable
    @SerialName("Move")
    data class Move(val to: String) : CallAction

    @Serializable
    @SerialName("Disconnect")
    data object Disconnect : CallAction
}
