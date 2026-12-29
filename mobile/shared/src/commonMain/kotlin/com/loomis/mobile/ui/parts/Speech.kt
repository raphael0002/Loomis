package com.loomis.mobile.ui.parts

/** What the phone itself does for spoken messages: it hears or plays one at a time. */
interface Speech {
    /** Another app, or a call, has the sound now: what goes on here has to end. */
    var onTaken: () -> Unit

    /**
     * Begins to write what the microphone hears to a new file: 16-bit samples of one channel, 16 000
     * in a second. [onLoud] is told ten times a second how loud it is, from 0 to 1. False when the
     * microphone is not to be had.
     */
    fun record(onLoud: (Float) -> Unit): Boolean

    /** Ends the recording and gives its file, unless there was no room for it. */
    suspend fun recorded(): String?

    /** A recording that nobody wants. */
    fun forget(path: String)

    /** Plays a file from [fromMs] on. [onEnd] is told once it is through, or false when it cannot be played. */
    fun play(path: String, fromMs: Int, speed: Float, onEnd: (whole: Boolean) -> Unit)

    fun speed(speed: Float)

    /** Where it plays, in milliseconds. */
    val atMs: Int

    /** Stops playing. */
    fun hush()
}
