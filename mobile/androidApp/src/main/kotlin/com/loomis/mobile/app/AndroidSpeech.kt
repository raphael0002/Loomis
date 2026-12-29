package com.loomis.mobile.app

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaPlayer
import android.media.MediaRecorder
import android.util.Log
import com.loomis.mobile.ui.parts.Speech
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.abs
import kotlin.math.sqrt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.launch

/** The microphone and the speaker, for spoken messages. Called on the main thread. */
internal class AndroidSpeech(context: Context, private val scope: CoroutineScope, private val folder: () -> File) : Speech {
    override var onTaken: () -> Unit = {}
    private val audio = context.getSystemService(AudioManager::class.java)
    private val voice = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()
    private val turn = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_EXCLUSIVE).setAudioAttributes(voice)
        .setOnAudioFocusChangeListener { if (it < 0) onTaken() }.build()

    @Volatile
    private var records = false
    private var writing: Deferred<File?>? = null

    /** The app asks for the microphone before it records. */
    @SuppressLint("MissingPermission")
    override fun record(onLoud: (Float) -> Unit): Boolean {
        val least = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
        val microphone = try {
            AudioRecord(MediaRecorder.AudioSource.MIC, RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, maxOf(least, RATE))
        } catch (error: IllegalArgumentException) {
            return failed(error)
        } catch (error: SecurityException) {
            return failed(error)
        }
        try {
            microphone.startRecording()
        } catch (error: IllegalStateException) {
            microphone.release()
            return failed(error)
        }
        if (microphone.recordingState != AudioRecord.RECORDSTATE_RECORDING || audio.requestAudioFocus(turn) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
            microphone.release()
            return false
        }
        records = true
        writing = scope.async(Dispatchers.IO) { written(microphone, onLoud) }
        return true
    }

    private fun failed(error: Exception): Boolean {
        Log.w("Loomis", "nothing is recorded: ${error::class.simpleName}")
        return false
    }

    private fun written(microphone: AudioRecord, onLoud: (Float) -> Unit): File? = try {
        val file = File.createTempFile("voice", ".pcm", folder())
        file.outputStream().use { out ->
            val part = ShortArray(RATE / 10)
            val bytes = ByteBuffer.allocate(part.size * 2).order(ByteOrder.LITTLE_ENDIAN)
            while (records) {
                val read = microphone.read(part, 0, part.size)
                if (read <= 0) break
                bytes.asShortBuffer().put(part, 0, read)
                out.write(bytes.array(), 0, read * 2)
                val loud = sqrt((0 until read).maxOf { abs(part[it].toInt()) } / 32_768f)
                scope.launch(Dispatchers.Main) { onLoud(loud) }
            }
        }
        // The microphone gave up by itself.
        if (records) scope.launch(Dispatchers.Main) { onTaken() }
        file
    } catch (error: IOException) {
        Log.w("Loomis", "a recording is not kept: ${error::class.simpleName}")
        scope.launch(Dispatchers.Main) { onTaken() }
        null
    } finally {
        microphone.release()
    }

    override suspend fun recorded(): String? {
        records = false
        val file = writing?.await()
        writing = null
        audio.abandonAudioFocusRequest(turn)
        return file?.path
    }

    override fun forget(path: String) {
        scope.launch(Dispatchers.IO) { File(path).delete() }
    }

    private var player: MediaPlayer? = null
    private var ready = false
    private var from = 0
    private var fast = 1f

    override fun play(path: String, fromMs: Int, speed: Float, onEnd: (Boolean) -> Unit) {
        hush()
        if (audio.requestAudioFocus(turn) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) return onEnd(false)
        from = fromMs
        fast = speed
        val next = MediaPlayer()
        player = next
        val end = { whole: Boolean ->
            hush()
            onEnd(whole)
        }
        next.setAudioAttributes(voice)
        next.setOnPreparedListener {
            it.seekTo(from.toLong(), MediaPlayer.SEEK_CLOSEST)
            it.start()
            ready = true
            speed(fast)
        }
        next.setOnCompletionListener { end(true) }
        next.setOnErrorListener { _, _, _ ->
            end(false)
            true
        }
        try {
            next.setDataSource(path)
            next.prepareAsync()
        } catch (error: IOException) {
            Log.w("Loomis", "nothing plays: ${error::class.simpleName}")
            end(false)
        }
    }

    override fun speed(speed: Float) {
        fast = speed
        val now = player?.takeIf { ready } ?: return
        now.playbackParams = now.playbackParams.setSpeed(speed)
    }

    override val atMs: Int get() = player?.takeIf { ready }?.currentPosition ?: from

    override fun hush() {
        val last = player ?: return
        from = atMs
        player = null
        ready = false
        last.release()
        audio.abandonAudioFocusRequest(turn)
    }

    private companion object {
        /** As the core reads it (crates/domain/src/spoken.rs). */
        const val RATE = 16_000
    }
}
