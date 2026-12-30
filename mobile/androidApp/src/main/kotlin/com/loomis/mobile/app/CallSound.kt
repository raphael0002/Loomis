package com.loomis.mobile.app

import android.Manifest.permission.RECORD_AUDIO
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.SoundPool
import android.net.Uri
import android.os.PowerManager
import android.os.SystemClock
import android.telecom.DisconnectCause
import android.util.Log
import androidx.core.telecom.CallAttributesCompat
import androidx.core.telecom.CallControlResult
import androidx.core.telecom.CallControlScope
import androidx.core.telecom.CallEndpointCompat
import androidx.core.telecom.CallException
import androidx.core.telecom.CallsManager
import com.loomis.mobile.core.Blip
import com.loomis.mobile.core.Calling
import com.loomis.mobile.core.Output
import com.loomis.mobile.core.OutputKind
import com.loomis.mobile.core.OwnCall
import com.loomis.mobile.core.Sound
import com.loomis.mobile.core.Stage
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** In a call, or on the way into one. */
internal val OwnCall?.runs get() = this != null && stage != Stage.Over

/** A short sound that is loaded, and how long it takes. */
private class Clip(val id: Int, val ms: Long)

/**
 * Tells Android of the call, as it does for ordinary ones: that finds headsets and cars, and pauses one
 * call for another. Where Android refuses, the call goes on without that.
 */
internal class CallSound(private val app: Context, private val scope: CoroutineScope) : Sound {
    private val audio = app.getSystemService(AudioManager::class.java)
    private val telecom = CallsManager(app)
    private val pool = SoundPool.Builder().setMaxStreams(3).setAudioAttributes(
        AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION_SIGNALLING).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build(),
    ).build()
    private val blips = mapOf(
        Blip.Join to R.raw.join,
        Blip.Leave to R.raw.leave,
        Blip.SomeoneJoins to R.raw.someone_joins,
        Blip.SomeoneLeaves to R.raw.someone_leaves,
        Blip.Mute to R.raw.mute,
        Blip.Unmute to R.raw.unmute,
        Blip.SoundOff to R.raw.sound_off,
        Blip.SoundOn to R.raw.sound_on,
        Blip.Lost to R.raw.lost,
        Blip.Moved to R.raw.moved,
        Blip.Calling to R.raw.calling,
    ).mapValues { (_, file) -> Clip(pool.load(app, file, 1), app.resources.openRawResourceFd(file).use { it.length * 1_000 / BYTES_A_SECOND }) }
    private var tone = 0
    private var endsMs = 0L
    private var control: CallControlScope? = null
    private var ways = emptyList<CallEndpointCompat>()
    private var calling: Calling? = null

    override val outputs = MutableStateFlow(emptyList<Output>())
    override val output = MutableStateFlow<Output?>(null)
    override val busy get() = audio.mode == AudioManager.MODE_IN_CALL
    override val allowed get() = app.checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED

    override fun play(blip: Blip) {
        val clip = blips[blip] ?: return
        // Whoever leaves while it still rings hears that end, not the rest of the tone.
        if (blip == Blip.Leave) pool.stop(tone)
        val stream = pool.play(clip.id, 1f, 1f, 0, 0, 1f)
        if (blip == Blip.Calling) tone = stream
        endsMs = SystemClock.elapsedRealtime() + clip.ms + LATE_MS
    }

    /** SoundPool does not say when a sound is over. */
    override suspend fun played() = delay(endsMs - SystemClock.elapsedRealtime())

    fun follow(calling: Calling) {
        this.calling = calling
        scope.launch {
            while (true) {
                val call = calling.own.first { it.runs } ?: continue
                during(calling, call)
            }
        }
    }

    /**
     * Until this call is over or another one takes its place. Android gets its sound back last: with the
     * call goes its speaker or headset, and what still plays then jumps to another one, at another loudness.
     */
    private suspend fun during(calling: Calling, call: OwnCall) = coroutineScope {
        val over = CompletableDeferred<Unit>()
        launch { phoneCalls(calling) }
        launch { darkAtTheEar() }
        val back = CompletableDeferred<Unit>()
        launch { withAndroid(calling, call, over, back) }
        calling.own.first { !it.runs || it?.channel != call.channel }
        withTimeoutOrNull(QUIET_MS) { calling.quiet() }
        over.complete(Unit)
        withTimeoutOrNull(END_MS) { back.await() }
        // What listens to Android within a call does not end with it.
        coroutineContext.cancelChildren()
    }

    /** Ends the call at Android once it is [over], also when Android only then gets it, and says when that is done. */
    private suspend fun withAndroid(calling: Calling, call: OwnCall, over: Deferred<Unit>, back: CompletableDeferred<Unit>) {
        try {
            telecom.registerAppWithTelecom(CallsManager.CAPABILITY_BASELINE)
            telecom.addCall(
                CallAttributesCompat(call.name, Uri.fromParts("loomis", call.channel, null), CallAttributesCompat.DIRECTION_OUTGOING),
                onAnswer = { },
                // Android ends the call when this returns, so not in the middle of a sound.
                onDisconnect = {
                    calling.leave()
                    withTimeoutOrNull(QUIET_MS) { calling.quiet() }
                },
                onSetActive = { calling.hold(false) },
                onSetInactive = { calling.hold(true) },
            ) {
                control = this
                launch {
                    over.await()
                    disconnect(DisconnectCause(DisconnectCause.LOCAL))
                    back.complete(Unit)
                }
                launch {
                    setActive()
                    // People look at the screen in a channel, and hold the phone to the ear with one person.
                    val first = currentCallEndpoint.first()
                    if (!call.direct && first.type == CallEndpointCompat.TYPE_EARPIECE) {
                        availableEndpoints.first().find { it.type == CallEndpointCompat.TYPE_SPEAKER }?.let { requestEndpointChange(it) }
                    }
                }
                launch { currentCallEndpoint.collect { output.value = it.output } }
                launch {
                    availableEndpoints.collect { all ->
                        ways = all
                        outputs.value = all.map { it.output }
                    }
                }
            }
        } catch (error: CallException) {
            alone(error, over)
        } catch (error: SecurityException) {
            alone(error, over)
        } catch (error: UnsupportedOperationException) {
            alone(error, over)
        } finally {
            control = null
            ways = emptyList()
            outputs.value = emptyList()
            output.value = null
            back.complete(Unit)
        }
    }

    /** The same without Android's help, on whatever it plays calls. */
    private suspend fun alone(error: Exception, over: Deferred<Unit>) {
        Log.w("Loomis", "Android does not know of the call: ${error::class.simpleName}")
        audio.mode = AudioManager.MODE_IN_COMMUNICATION
        try {
            over.await()
        } finally {
            audio.mode = AudioManager.MODE_NORMAL
        }
    }

    /** Android says when a phone call pauses this one, but not when that is over. */
    private suspend fun phoneCalls(calling: Calling) {
        var before = calling.own.value?.held == true
        while (true) {
            delay(LOOK_MS)
            val now = busy
            if (now) calling.hold(true) else if (before) back()
            before = now
        }
    }

    override fun back() {
        scope.launch {
            val here = control
            if (here == null || here.setActive() is CallControlResult.Success) calling?.hold(false)
        }
    }

    /** A cheek must not press buttons. */
    private suspend fun darkAtTheEar() {
        val power = app.getSystemService(PowerManager::class.java)
        if (!power.isWakeLockLevelSupported(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK)) return
        val lock = power.newWakeLock(PowerManager.PROXIMITY_SCREEN_OFF_WAKE_LOCK, "loomis:call")
        try {
            output.collect {
                val ear = it?.kind == OutputKind.Earpiece
                if (ear && !lock.isHeld) lock.acquire(LONGEST_MS) else if (!ear && lock.isHeld) lock.release()
            }
        } finally {
            if (lock.isHeld) lock.release()
        }
    }

    override fun choose(output: Output) {
        val way = ways.find { it.identifier.toString() == output.id } ?: return
        scope.launch { control?.requestEndpointChange(way) }
    }

    private val CallEndpointCompat.output
        get() = Output(
            identifier.toString(),
            name.toString(),
            when (type) {
                CallEndpointCompat.TYPE_EARPIECE -> OutputKind.Earpiece
                CallEndpointCompat.TYPE_SPEAKER -> OutputKind.Speaker
                CallEndpointCompat.TYPE_WIRED_HEADSET -> OutputKind.Headset
                CallEndpointCompat.TYPE_BLUETOOTH -> OutputKind.Bluetooth
                else -> OutputKind.Other
            },
        )

    private companion object {
        const val LOOK_MS = 1_000L

        /** Longer than any sound of a call and the end of its room take. */
        const val QUIET_MS = 3_000L

        /** Longer than Android may take to answer that there is a call. */
        const val END_MS = 6_000L

        /** Until a sound begun comes out of the phone. */
        const val LATE_MS = 150L

        /** All of them have one channel with 48,000 values of two bytes. */
        const val BYTES_A_SECOND = 96_000L

        /** Longer than anyone holds a phone to the ear. */
        const val LONGEST_MS = 12 * 3_600_000L
    }
}
