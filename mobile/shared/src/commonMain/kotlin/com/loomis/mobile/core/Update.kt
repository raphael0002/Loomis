package com.loomis.mobile.core

import kotlinx.coroutines.flow.StateFlow

/** What an app file says it is, or what the running app is. [signers] are the SHA-256 sums of the certificates that signed it. */
class Build(val name: String, val code: Long, val signers: Set<String>)

private const val NO_ROOM = "There is not enough room on the phone. Free some, then try again."

/** No Loomis is larger; a wrong size must not fill the phone. */
const val UPDATE_MAX: Long = 200L * 1024 * 1024

/** Whether an update may be fetched from [address]: only over a connection nobody else can read or change. A [tried] build also takes one from its own computer. */
fun fetchable(address: String, tried: Boolean = false): Boolean =
    address.startsWith("https://") || tried && address.startsWith("http://127.0.0.1:")

/** Why a file of [size] bytes is not fetched with [free] bytes left on the phone; null when it may be. Installing needs the room a second time. */
fun tooLarge(size: Long, free: Long): String? = when {
    size > UPDATE_MAX -> "The file is larger than any Loomis, so it was not used."
    size > 0 && size * 2 > free -> NO_ROOM
    else -> null
}

/** Why a download ended with [missing] bytes still to come and [free] bytes left on the phone. */
fun cutOff(missing: Long, free: Long): String = if (free < missing) NO_ROOM else "The download stopped. Check the connection, then try again."

/** Why a file of [size] bytes with the sum [sha256] is not the one that was [signed]; null when it is. */
fun changed(size: Long, sha256: String, signed: NewerFile): String? =
    if (size == signed.size && sha256 == signed.sha256) null else "The file is not the one the makers of Loomis signed, so it was deleted."

/** Why the app in a [file] must not take the place of the [running] one; null when it may. */
fun unfit(file: Build?, running: Build): String? = when {
    file == null -> "The file is not an app, so it was deleted."
    file.name != running.name -> "The file is another app, so it was deleted."
    file.signers.isEmpty() || file.signers != running.signers -> "The file is not signed by the makers of this Loomis, so it was deleted."
    file.code <= running.code -> "The file is not newer than this Loomis, so it was deleted."
    else -> null
}

/** How far an update is. */
sealed interface Updating {
    data object No : Updating

    /** [all] is 0 until the server says how large it is. */
    data class Fetching(val got: Long, val all: Long) : Updating

    data object Checking : Updating

    /** The file is good, and waits to be installed. */
    data object Ready : Updating

    /** Android has to allow this app to install updates first. */
    data object NeedsLeave : Updating

    /** Android asks the person. */
    data object Asking : Updating

    /** The person said no to Android. The file is still there. */
    data object Declined : Updating

    data class Failed(val why: String) : Updating
}

/** What [now], the state of an update to [wanted], says to someone who is offered [file]: nothing when that is another one. */
fun about(now: Updating, wanted: NewerFile?, file: NewerFile?): Updating = if (wanted == file) now else Updating.No

/** Fetches a newer app, checks it, and hands it to Android, which asks the person. Nothing is ever installed without that. */
interface Updates {
    val state: StateFlow<Updating>

    /** The file [state] is about. */
    val wanted: NewerFile?

    /** Whether the network in use counts what it carries, as mobile data does. */
    val metered: Boolean

    /** Fetches [file] and checks it, unless Android has to allow this app to install first. */
    fun fetch(file: NewerFile)

    /** Checks what was fetched once more and hands it to Android, unless that has to allow it first. */
    fun install()

    /** Opens the page of the phone's settings where a person allows this app to install. */
    fun allow()

    /** Stops, and deletes what was fetched. */
    fun stop()
}
