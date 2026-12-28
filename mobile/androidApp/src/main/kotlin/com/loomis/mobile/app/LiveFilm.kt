package com.loomis.mobile.app

import android.view.ViewGroup.LayoutParams
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import com.loomis.mobile.ui.parts.Film
import io.livekit.android.renderer.TextureViewRenderer
import io.livekit.android.room.Room
import io.livekit.android.room.track.RemoteVideoTrack
import io.livekit.android.room.track.Track
import io.livekit.android.room.track.VideoTrack
import io.livekit.android.room.track.video.VideoSinkVisibility
import livekit.org.webrtc.RendererCommon.ScalingType

/** A camera or a shared screen of a LiveKit room. */
internal class LiveFilm(private val room: Room, private val track: VideoTrack) : Film {
    /** As in a mirror, the way everybody knows their own face. */
    var mirrored by mutableStateOf(false)

    @Composable
    override fun Picture(whole: Boolean, modifier: Modifier) {
        Box(modifier, Alignment.Center, propagateMinConstraints = !whole) {
            AndroidView(
                factory = { context ->
                    TextureViewRenderer(context).apply {
                        val side = if (whole) WRAP_CONTENT else MATCH_PARENT
                        layoutParams = LayoutParams(side, side)
                        // Nobody touches the phone while they watch.
                        keepScreenOn = true
                        setScalingType(if (whole) ScalingType.SCALE_ASPECT_FIT else ScalingType.SCALE_ASPECT_FILL)
                        room.initVideoRenderer(this)
                        if (whole && track is RemoteVideoTrack) track.addRenderer(this, Sharp) else track.addRenderer(this)
                    }
                },
                onRelease = { view ->
                    track.removeRenderer(view)
                    view.release()
                },
                update = { it.setMirror(mirrored) },
            )
        }
    }

    /** Words on a shared screen are to be read when it is made larger, so it comes in full. */
    private object Sharp : VideoSinkVisibility() {
        override fun isVisible() = true
        override fun size() = Track.Dimensions(1920, 1080)
    }
}
