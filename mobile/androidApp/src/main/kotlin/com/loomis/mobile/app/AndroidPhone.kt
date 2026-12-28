package com.loomis.mobile.app

import android.Manifest.permission.CAMERA
import android.Manifest.permission.RECORD_AUDIO
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.provider.OpenableColumns
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.activity.result.contract.ActivityResultContracts.TakePicture
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.FileProvider
import androidx.lifecycle.lifecycleScope
import com.loomis.mobile.ui.parts.Phone
import com.loomis.mobile.ui.parts.Picked
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The clipboard, the camera and the file picker. Made with the activity: answers must be asked for before it starts. */
internal class AndroidPhone(private val activity: ComponentActivity) : Phone {
    private val app get() = activity.application as LoomisApplication
    private val asking = AndroidAlerts(activity) { app.alerts }
    override val alerts get() = asking.takeIf { app.alerts.possible }
    /** How many parts of the page ask for light signs on the phone's own bars. */
    private var dark by mutableIntStateOf(0)
    val light get() = dark > 0
    private var then: ((Picked) -> Unit)? = null
    private var shot: File? = null

    private val shutter = activity.registerForActivityResult(TakePicture()) { taken ->
        val file = shot
        if (taken && file != null) then?.invoke(Picked(file.name, file.path))
        then = null
    }
    private val files = activity.registerForActivityResult(OpenDocument()) { uri ->
        val done = then
        then = null
        if (uri != null && done != null) activity.lifecycleScope.launch { copied(uri)?.let(done) }
    }

    private var heard: ((Boolean) -> Unit)? = null
    private var refusedBefore = false
    private val question = activity.registerForActivityResult(RequestPermission()) { yes ->
        val then = heard
        heard = null
        then?.invoke(yes)
        // Refused twice, Android shows its question no more, and only its settings can say yes.
        if (!yes && insists && !refusedBefore && !activity.shouldShowRequestPermissionRationale(asked)) {
            activity.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", activity.packageName, null)))
        }
    }
    private var insists = false
    private var asked = RECORD_AUDIO

    private fun ask(what: String, insist: Boolean, then: (Boolean) -> Unit) {
        heard = then
        insists = insist
        asked = what
        refusedBefore = activity.shouldShowRequestPermissionRationale(what)
        question.launch(what)
    }

    override fun microphone(insist: Boolean, then: (Boolean) -> Unit) = ask(RECORD_AUDIO, insist, then)

    override fun camera(then: (Boolean) -> Unit) = ask(CAMERA, insist = true, then)

    private var shares: ((Boolean) -> Unit)? = null
    private val sharing = activity.registerForActivityResult(StartActivityForResult()) { result ->
        val then = shares
        shares = null
        val yes = result.data.takeIf { result.resultCode == Activity.RESULT_OK }
        yes?.let(app.screen::allow)
        then?.invoke(yes != null)
    }

    override fun screen(then: (Boolean) -> Unit) {
        shares = then
        sharing.launch(activity.getSystemService(MediaProjectionManager::class.java).createScreenCaptureIntent())
    }

    override fun copy(text: String) =
        activity.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Loomis", text))

    /** Android asks this of an app that can use the camera itself, too. */
    override fun photo(then: (Picked) -> Unit) = camera { yes -> if (yes) shoot(then) }

    private fun shoot(then: (Picked) -> Unit) {
        val file = File(folder(), "photo-${System.currentTimeMillis()}.jpg")
        shot = file
        open(shutter, FileProvider.getUriForFile(activity, "${activity.packageName}.files", file), then)
    }

    override fun file(then: (Picked) -> Unit) = open(files, arrayOf("*/*"), then)

    override fun lightBars(on: Boolean) {
        dark += if (on) 1 else -1
    }

    /** A phone without a camera or a file app has nothing to open. */
    private fun <T> open(launcher: ActivityResultLauncher<T>, input: T, then: (Picked) -> Unit) {
        this.then = then
        try {
            launcher.launch(input)
        } catch (_: ActivityNotFoundException) {
            this.then = null
        }
    }

    /** The core reads files, not the addresses Android gives. What is too large is cut just past the limit, and the core says so. */
    private suspend fun copied(uri: Uri): Picked? = withContext(Dispatchers.IO) {
        try {
            val name = activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "file"
            val file = File.createTempFile("pick", null, folder())
            activity.contentResolver.openInputStream(uri)?.use { from ->
                file.outputStream().use { to ->
                    val part = ByteArray(64 * 1024)
                    var left = LIMIT + 1
                    while (left > 0) {
                        val read = from.read(part, 0, minOf(part.size.toLong(), left).toInt())
                        if (read < 0) break
                        to.write(part, 0, read)
                        left -= read
                    }
                }
            } ?: return@withContext null
            Picked(name, file.path)
        } catch (_: IOException) {
            null
        }
    }

    private fun folder() = folder(activity.cacheDir).apply { mkdirs() }

    companion object {
        private const val LIMIT = 50L * 1024 * 1024

        /** Holds copies only while they are sent; a new process starts with it empty. */
        fun folder(cache: File) = File(cache, "uploads")
    }
}
