package com.loomis.mobile.core

import com.loomis.mobile.ui.model.Door
import com.loomis.mobile.ui.model.Show
import com.loomis.mobile.ui.parts.Film
import com.loomis.mobile.ui.parts.Reel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow

/** Why a call ended that nobody here left. One that [passes] may work a moment later. */
enum class Why(val text: String, val passes: Boolean = false) {
    Lost("The connection was lost. Join again when your network is back.", true),
    Offline("Loomis is offline. Join again when you are connected.", true),
    Unreachable("Loomis could not reach the call. Try again in a moment.", true),
    Blocked("Your network blocks calls. Try another network, or ask who runs it to allow them.", true),
    Off("Calls do not work right now. Try again in a moment.", true),
    Elsewhere("You joined this call from another device."),
    NoAccess("You no longer have access to this call."),
    TakenOut("A moderator took you out of the call."),
    Full("This call is full. Join when somebody leaves."),
}

/** One visit to the room of a call, as the platform makes it. */
interface Line {
    /** Who speaks now, by user, from 1 for quietly to 3. */
    val talking: StateFlow<Map<String, Int>>

    /** Whose connection is bad. */
    val weak: StateFlow<Set<String>>

    /** False while a short gap is being bridged. */
    val connected: StateFlow<Boolean>

    /** Null once in the room, or why not. */
    suspend fun join(door: Door.Open): Why?

    /** Returns when the visit ended other than by [leave]. */
    suspend fun ended(): Why

    fun speak(on: Boolean)

    /** The cameras that are on, this person's own too, and the shared screens that are watched. */
    val films: StateFlow<Map<Reel, Film>>

    /** Whose shared screen comes with sound. */
    val sounding: StateFlow<Set<String>>

    /** What this person shows and the phone ended by itself. */
    val dropped: Flow<Show>

    /** Runs the own camera for this person alone, the one on their side or the other. False when that is not possible. */
    fun look(front: Boolean): Boolean

    /** Lets everybody see the camera that runs, or the screen the phone was allowed to share. */
    suspend fun show(show: Show): Boolean

    fun hide(show: Show)

    /** The camera takes no picture meanwhile, but stays on. */
    fun rest(on: Boolean)

    /** Whose shared screens are taken in, and which of them without their sound. */
    fun watch(users: Set<String>, hushed: Set<String>)

    /** How loud each person is, those who come later too, in percent up to 200. */
    fun loudness(of: (user: String) -> Int)

    /** Nothing is said, heard or shown any more, from this moment on. */
    fun hush()

    /** Leaves the room. When this returns, the microphone and the sound of the phone are let go. */
    suspend fun leave()
}

enum class OutputKind { Earpiece, Speaker, Headset, Bluetooth, Other }

/** A place where the sound of a call can go. */
data class Output(val id: String, val name: String, val kind: OutputKind)

/** The short sounds of a call. */
enum class Blip { Join, Leave, SomeoneJoins, SomeoneLeaves, Mute, Unmute, SoundOff, SoundOn, Lost, Moved, Calling }

/** The sound of this phone. */
interface Sound {
    /** What there is while a call goes on, and which one is used. */
    val outputs: StateFlow<List<Output>>
    val output: StateFlow<Output?>

    /** Loomis may use the microphone. */
    val allowed: Boolean

    /** An ordinary phone call goes on. */
    val busy: Boolean

    fun choose(output: Output)

    /** Takes the sound back after an ordinary phone call. */
    fun back()

    fun play(blip: Blip)

    /** Returns once every sound begun has been heard to its end. */
    suspend fun played()
}

/** What a person chose for calls on this phone. */
class CallChoices(private val read: (String) -> String?, private val write: (String, String) -> Unit) {
    /** How far the server's clock is ahead of this phone's, as push tells times by that one. */
    var aheadMs: Long
        get() = read("ahead")?.toLongOrNull() ?: 0
        set(value) = write("ahead", "$value")

    /** They left the microphone off last time. */
    var microphoneOff: Boolean
        get() = read("microphone") == "off"
        set(value) = write("microphone", if (value) "off" else "on")

    fun percent(user: String): Int = read("volume.$user")?.toIntOrNull()?.coerceIn(0, LOUDEST) ?: 100

    fun setPercent(user: String, percent: Int) = write("volume.$user", "${percent.coerceIn(0, LOUDEST)}")

    /** Not heard here, whatever the loudness. */
    fun silenced(user: String): Boolean = read("silenced.$user") == "yes"

    fun silence(user: String, on: Boolean) = write("silenced.$user", if (on) "yes" else "no")

    companion object {
        const val LOUDEST = 200
    }
}
