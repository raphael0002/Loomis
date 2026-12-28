package com.loomis.mobile.app

import android.content.Context
import android.util.Log
import com.loomis.mobile.core.Line
import com.loomis.mobile.core.Why
import com.loomis.mobile.ui.model.Door
import io.livekit.android.AudioOptions
import io.livekit.android.LiveKit
import io.livekit.android.LiveKitOverrides
import io.livekit.android.RoomOptions
import io.livekit.android.audio.NoAudioHandler
import io.livekit.android.events.DisconnectReason
import io.livekit.android.events.RoomEvent
import io.livekit.android.events.collect
import io.livekit.android.room.RoomException
import io.livekit.android.room.participant.AudioTrackPublishDefaults
import io.livekit.android.room.participant.ConnectionQuality
import io.livekit.android.room.participant.RemoteParticipant
import io.livekit.android.room.track.RemoteAudioTrack
import io.livekit.android.room.track.TrackException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** One visit to a LiveKit room. Where the sound goes is the phone's matter, see [CallSound]. */
internal class LiveLine(app: Context) : Line {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val room = LiveKit.create(
        app,
        RoomOptions(audioTrackPublishDefaults = AudioTrackPublishDefaults(audioBitrate = BITRATE, dtx = true, red = false)),
        LiveKitOverrides(audioOptions = AudioOptions(audioHandler = NoAudioHandler())),
    )
    private val over = CompletableDeferred<Why>()
    private val speaks = MutableStateFlow(false)
    private var loud: (String) -> Int = { 100 }
    private var connecting: Job? = null

    override val talking = MutableStateFlow<Map<String, Int>>(emptyMap())
    override val weak = MutableStateFlow<Set<String>>(emptySet())
    override val connected = MutableStateFlow(true)

    override suspend fun join(door: Door.Open): Why? {
        scope.launch { room.events.collect(::hear) }
        // Goes on when whoever joins changes their mind, see [leave].
        val connecting = scope.async {
            try {
                room.connect(door.url, door.pass)
                null
            } catch (error: RoomException.ConnectException) {
                Log.w(TAG, "a call was not reached: ${error::class.simpleName}")
                Why.Unreachable
            }
        }
        this.connecting = connecting
        // The server answers, or that would have failed at once, but no voice gets through.
        val refused = withTimeoutOrNull(JOIN_MS) { listOf(connecting.await()) } ?: return Why.Blocked
        if (refused.single() == null) scope.launch { speaks.collect { send(it) } }
        return refused.single()
    }

    private fun hear(event: RoomEvent) {
        when (event) {
            is RoomEvent.Disconnected -> over.complete(
                when (event.reason) {
                    DisconnectReason.DUPLICATE_IDENTITY -> Why.Elsewhere
                    DisconnectReason.PARTICIPANT_REMOVED, DisconnectReason.ROOM_DELETED -> Why.TakenOut
                    else -> Why.Lost
                },
            )
            is RoomEvent.Reconnecting -> connected.value = false
            is RoomEvent.Reconnected -> connected.value = true
            is RoomEvent.ActiveSpeakersChanged -> talking.value = event.speakers.mapNotNull { one -> one.identity?.let { it.value to level(one.audioLevel) } }.toMap()
            is RoomEvent.ConnectionQualityChanged -> event.participant.identity?.let { who ->
                weak.update { if (event.quality == ConnectionQuality.POOR || event.quality == ConnectionQuality.LOST) it + who.value else it - who.value }
            }
            is RoomEvent.TrackSubscribed -> event.participant.tune()
            else -> Unit
        }
    }

    private fun level(loud: Float) = if (loud < 0.05f) 1 else if (loud < 0.2f) 2 else 3

    override suspend fun ended(): Why = over.await()

    override fun speak(on: Boolean) {
        // At once: sending what LiveKit has to be told waits for a connection that may be coming back.
        room.setMicrophoneMute(!on)
        speaks.value = on
    }

    private suspend fun send(on: Boolean) {
        while (speaks.value == on) {
            try {
                if (room.localParticipant.setMicrophoneEnabled(on)) return
            } catch (error: TrackException.PublishException) {
                Log.w(TAG, "the microphone was not sent: ${error::class.simpleName}")
            }
            delay(AGAIN_MS)
        }
    }

    override fun loudness(of: (user: String) -> Int) {
        loud = of
        room.remoteParticipants.values.forEach { it.tune() }
    }

    private fun RemoteParticipant.tune() {
        val volume = loud(identity?.value ?: return) / 100.0
        audioTrackPublications.forEach { (_, track) -> (track as? RemoteAudioTrack)?.setVolume(volume) }
    }

    /** LiveKit crashes when a room is closed while it still agrees with the server on the connection. */
    override fun leave() {
        room.setMicrophoneMute(true)
        loudness { 0 }
        scope.launch {
            withTimeoutOrNull(JOIN_MS) { connecting?.join() }
            delay(SETTLE_MS)
            room.release()
            scope.cancel()
        }
    }

    private companion object {
        const val TAG = "Loomis"
        const val BITRATE = 32_000
        const val JOIN_MS = 15_000L
        const val AGAIN_MS = 2_000L
        const val SETTLE_MS = 300L
    }
}
