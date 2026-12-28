package com.loomis.mobile.app

import android.Manifest.permission.RECORD_AUDIO
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.SoundPool
import android.net.Uri
import android.os.PowerManager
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
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** In a call, or on the way into one. */
internal val OwnCall?.runs get() = this != null && stage != Stage.Over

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
    ).mapValues { pool.load(app, it.value, 1) }
    private var control: CallControlScope? = null
    private var ways = emptyList<CallEndpointCompat>()
    private var calling: Calling? = null

    override val outputs = MutableStateFlow(emptyList<Output>())
    override val output = MutableStateFlow<Output?>(null)
    override val busy get() = audio.mode == AudioManager.MODE_IN_CALL
    override val allowed get() = app.checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED

    override fun play(blip: Blip) {
        blips[blip]?.let { pool.play(it, 1f, 1f, 0, 0, 1f) }
    }

    fun follow(calling: Calling) {
        this.calling = calling
        scope.launch {
            while (true) {
                val call = calling.own.first { it.runs } ?: continue
                during(calling, call)
            }
        }
    }

    /** Until this call is over or another one takes its place. */
    private suspend fun during(calling: Calling, call: OwnCall) = coroutineScope {
        launch { phoneCalls(calling) }
        launch { darkAtTheEar() }
        launch { withAndroid(calling, call) }
        calling.own.first { !it.runs || it?.channel != call.channel }
        withTimeoutOrNull(END_MS) { control?.disconnect(DisconnectCause(DisconnectCause.LOCAL)) }
        // What listens to Android within a call does not end with it.
        coroutineContext.cancelChildren()
    }

    private suspend fun withAndroid(calling: Calling, call: OwnCall) {
        try {
            telecom.registerAppWithTelecom(CallsManager.CAPABILITY_BASELINE)
            telecom.addCall(
                CallAttributesCompat(call.name, Uri.fromParts("loomis", call.channel, null), CallAttributesCompat.DIRECTION_OUTGOING),
                onAnswer = { },
                onDisconnect = { calling.leave() },
                onSetActive = { calling.hold(false) },
                onSetInactive = { calling.hold(true) },
            ) {
                control = this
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
            alone(error)
        } catch (error: SecurityException) {
            alone(error)
        } catch (error: UnsupportedOperationException) {
            alone(error)
        } finally {
            control = null
            ways = emptyList()
            outputs.value = emptyList()
            output.value = null
        }
    }

    /** The same without Android's help, on whatever it plays calls. */
    private suspend fun alone(error: Exception) {
        Log.w("Loomis", "Android does not know of the call: ${error::class.simpleName}")
        audio.mode = AudioManager.MODE_IN_COMMUNICATION
        try {
            awaitCancellation()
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
        const val END_MS = 1_000L

        /** Longer than anyone holds a phone to the ear. */
        const val LONGEST_MS = 12 * 3_600_000L
    }
}
