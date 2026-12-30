package com.loomis.mobile.app

import android.content.Context
import android.util.Log
import com.loomis.mobile.core.Line
import com.loomis.mobile.core.Why
import com.loomis.mobile.ui.model.Door
import com.loomis.mobile.ui.model.Show
import com.loomis.mobile.ui.parts.Film
import com.loomis.mobile.ui.parts.Reel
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
import io.livekit.android.room.participant.VideoTrackPublishOptions
import io.livekit.android.room.track.CameraPosition
import io.livekit.android.room.track.LocalTrackPublication
import io.livekit.android.room.track.LocalVideoTrack
import io.livekit.android.room.track.LocalVideoTrackOptions
import io.livekit.android.room.track.RemoteAudioTrack
import io.livekit.android.room.track.RemoteTrackPublication
import io.livekit.android.room.track.ScreenSharePresets
import io.livekit.android.room.track.Track
import io.livekit.android.room.track.TrackException
import io.livekit.android.room.track.TrackPublication
import io.livekit.android.room.track.VideoEncoding
import io.livekit.android.room.track.VideoPreset169
import io.livekit.android.room.track.VideoTrack
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** One visit to a LiveKit room. Where the sound goes is the phone's matter, see [CallSound]. */
internal class LiveLine(app: Context, private val sharing: ScreenShare) : Line {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val room = LiveKit.create(
        app,
        RoomOptions(
            // Pictures nobody looks at are not sent, in either direction.
            adaptiveStream = true,
            dynacast = true,
            audioTrackPublishDefaults = AudioTrackPublishDefaults(audioBitrate = BITRATE, dtx = true, red = false),
        ),
        LiveKitOverrides(audioOptions = AudioOptions(audioHandler = NoAudioHandler())),
    )
    private val over = CompletableDeferred<Why>()
    private val speaks = MutableStateFlow(false)
    private var loud: (String) -> Int = { 100 }
    private var connecting: Job? = null
    private var camera: LocalVideoTrack? = null
    private var screen: LocalVideoTrack? = null
    private var front = true
    private var rests = false
    private var watched = emptySet<String>()
    private var hushed = emptySet<String>()

    /** One for each track that runs, so that a picture on screen goes on. */
    private val made = mutableMapOf<VideoTrack, LiveFilm>()

    override val talking = MutableStateFlow<Map<String, Int>>(emptyMap())
    override val weak = MutableStateFlow<Set<String>>(emptySet())
    override val connected = MutableStateFlow(true)
    override val films = MutableStateFlow<Map<Reel, Film>>(emptyMap())
    override val sounding = MutableStateFlow<Set<String>>(emptySet())
    override val dropped = MutableSharedFlow<Show>(extraBufferCapacity = 2)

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
        if (refused.single() == null) {
            scope.launch { speaks.collect { send(it) } }
            follow()
        }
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
            is RoomEvent.TrackSubscribed -> {
                event.participant.tune()
                follow()
            }
            is RoomEvent.TrackPublished, is RoomEvent.TrackUnpublished, is RoomEvent.TrackUnsubscribed,
            is RoomEvent.TrackMuted, is RoomEvent.TrackUnmuted, is RoomEvent.ParticipantDisconnected,
            -> follow()
            else -> Unit
        }
    }

    // --- cameras and screens

    private fun film(track: VideoTrack) = made.getOrPut(track) { LiveFilm(room, track) }

    /** Reads again what there is to see. */
    private fun follow() {
        val now = buildMap {
            room.remoteParticipants.values.forEach { one ->
                val user = one.identity?.value ?: return@forEach
                (one.getTrackPublication(Track.Source.SCREEN_SHARE) as? RemoteTrackPublication)?.let { screen ->
                    screen.setSubscribed(user in watched)
                    if (user in watched) screen.running()?.let { put(Reel(user, Show.Screen), it) }
                }
                // Of a screen that is not watched nothing is heard either.
                one.shared()?.setSubscribed(user in watched && user !in hushed)
                one.getTrackPublication(Track.Source.CAMERA)?.running()?.let { put(Reel(user, Show.Camera), it) }
            }
            val me = room.localParticipant.identity?.value
            val own = camera
            if (me != null && own != null && !rests) put(Reel(me, Show.Camera), film(own).also { it.mirrored = front })
        }
        films.value = now
        sounding.value = room.remoteParticipants.values.filter { it.shared()?.muted == false }.mapNotNull { it.identity?.value }.toSet()
        made.values.retainAll(now.values.toSet())
    }

    private fun TrackPublication.running(): LiveFilm? = (track as? VideoTrack)?.takeIf { !muted }?.let(::film)

    /** The sound of their shared screen. */
    private fun RemoteParticipant.shared() = getTrackPublication(Track.Source.SCREEN_SHARE_AUDIO) as? RemoteTrackPublication

    override fun watch(users: Set<String>, hushed: Set<String>) {
        if (watched == users && this.hushed == hushed) return
        watched = users
        this.hushed = hushed
        follow()
    }

    override fun look(front: Boolean): Boolean {
        this.front = front
        val side = if (front) CameraPosition.FRONT else CameraPosition.BACK
        try {
            val running = camera
            if (running != null) {
                running.switchCamera(position = side)
            } else {
                val options = LocalVideoTrackOptions(position = side, captureParams = VideoPreset169.H720.capture)
                camera = room.localParticipant.createVideoTrack(options = options).also { it.startCapture() }
            }
        } catch (error: IllegalArgumentException) {
            Log.w(TAG, "no camera: ${error::class.simpleName}")
            return false
        }
        follow()
        return true
    }

    override suspend fun show(show: Show): Boolean = when (show) {
        Show.Camera -> camera?.let { send(it, VideoPreset169.H720.encoding, Track.Source.CAMERA) } ?: false
        Show.Screen -> share()
    }

    private suspend fun share(): Boolean {
        val yes = sharing.begin() ?: return false
        val track = room.localParticipant.createScreencastTrack(mediaProjectionPermissionResultData = yes) { dropped.tryEmit(Show.Screen) }
        screen = track
        track.startCapture()
        return send(track, ScreenSharePresets.H1080_FPS15.encoding, Track.Source.SCREEN_SHARE)
    }

    private suspend fun send(track: LocalVideoTrack, encoding: VideoEncoding, source: Track.Source): Boolean = try {
        room.localParticipant.publishVideoTrack(track, VideoTrackPublishOptions(videoEncoding = encoding, source = source))
    } catch (error: TrackException.PublishException) {
        Log.w(TAG, "a picture was not sent: ${error::class.simpleName}")
        false
    }

    override fun hide(show: Show) {
        val track = if (show == Show.Camera) camera else screen
        if (show == Show.Camera) {
            camera = null
        } else {
            screen = null
            sharing.end()
        }
        // Off the screen first: what is drawn may not end before.
        follow()
        track ?: return
        room.localParticipant.unpublishTrack(track)
        track.stop()
        track.dispose()
    }

    override fun rest(on: Boolean) {
        if (rests == on) return
        rests = on
        val track = camera ?: return
        if (on) track.stopCapture() else track.startCapture()
        (room.localParticipant.getTrackPublication(Track.Source.CAMERA) as? LocalTrackPublication)?.muted = on
        follow()
    }

    // --- voices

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
        Show.entries.forEach(::hide)
        watch(emptySet(), emptySet())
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
