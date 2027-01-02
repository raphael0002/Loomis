package com.loomis.mobile.app

import android.Manifest.permission.CAMERA
import android.Manifest.permission.RECORD_AUDIO
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.media.ExifInterface
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.provider.Settings
import android.webkit.MimeTypeMap
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.CreateDocument
import androidx.activity.result.contract.ActivityResultContracts.OpenMultipleDocuments
import androidx.activity.result.contract.ActivityResultContracts.PickMultipleVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.activity.result.contract.ActivityResultContracts.TakePicture
import androidx.annotation.RequiresApi
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asAndroidBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.unit.IntRect
import androidx.core.content.FileProvider
import androidx.core.graphics.scale
import androidx.lifecycle.lifecycleScope
import com.loomis.mobile.ui.parts.Phone
import com.loomis.mobile.ui.parts.Picked
import java.io.File
import java.io.IOException
import java.time.LocalDateTime
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The clipboard, the camera and the file picker. Made with the activity: answers must be asked for before it starts. */
internal class AndroidPhone(private val activity: ComponentActivity) : Phone {
    private val app get() = activity.application as LoomisApplication
    private val asking = AndroidAlerts(activity) { app.alerts }
    override val alerts get() = asking.takeIf { app.alerts.possible }
    override val updates get() = app.updates
    override val speech by lazy { AndroidSpeech(activity, activity.lifecycleScope, ::folder) }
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
    private val files = activity.registerForActivityResult(OpenMultipleDocuments(), ::picked)
    private val media = activity.registerForActivityResult(PickMultipleVisualMedia(), ::picked)
    private val gallery = activity.registerForActivityResult(PickVisualMedia()) { picked(listOfNotNull(it)) }

    private fun picked(uris: List<Uri>) {
        val done = then ?: return
        then = null
        activity.lifecycleScope.launch { uris.forEach { uri -> copied(uri)?.let(done) } }
    }

    /** The file that waits for its place, and who hears whether it got one. */
    private var keeps: Pair<File, (Boolean) -> Unit>? = null
    private val placed = activity.registerForActivityResult(CreateDocument("*/*")) { uri ->
        val (file, then) = keeps ?: return@registerForActivityResult
        keeps = null
        if (uri != null) activity.lifecycleScope.launch { then(moved(file, uri)) }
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
        val file = File(folder(), "Photo ${LocalDateTime.now().format(DateTimeFormatter.ofPattern("yyyy-MM-dd HH.mm.ss", Locale.ROOT))}.jpg")
        shot = file
        open(shutter, shared(file), then)
    }

    private fun shared(file: File) = FileProvider.getUriForFile(activity, "${activity.packageName}.files", file)

    override fun files(then: (Picked) -> Unit) = open(files, arrayOf("*/*"), then)

    override fun media(then: (Picked) -> Unit) = open(media, PickVisualMediaRequest(PickVisualMedia.ImageAndVideo), then)

    override fun outbox(id: String): String = File(folder(), "out/$id").path

    override fun open(path: String): Boolean {
        val file = File(path)
        val kind = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "*/*"
        return try {
            activity.startActivity(Intent(Intent.ACTION_VIEW).setDataAndType(shared(file), kind).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
            true
        } catch (_: ActivityNotFoundException) {
            false
        }
    }

    override fun share(name: String, text: String): Boolean {
        val file = File(outbox("reports"), name)
        try {
            file.parentFile?.mkdirs()
            file.writeText(text)
        } catch (_: IOException) {
            return false
        }
        val uri = shared(file)
        val send = Intent(Intent.ACTION_SEND).setType("text/csv").putExtra(Intent.EXTRA_STREAM, uri).putExtra(Intent.EXTRA_SUBJECT, name)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        // The phone's own sheet shows the file's name from here.
        send.clipData = ClipData.newRawUri(name, uri)
        activity.startActivity(Intent.createChooser(send, null))
        return true
    }

    override fun keep(path: String, then: (Boolean) -> Unit) {
        val file = File(path)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            activity.lifecycleScope.launch { then(downloaded(file)) }
            return
        }
        // Older phones let the person choose the place instead.
        keeps = file to then
        try {
            placed.launch(file.name)
        } catch (_: ActivityNotFoundException) {
            keeps = null
            then(false)
        }
    }

    @RequiresApi(Build.VERSION_CODES.Q)
    private suspend fun downloaded(file: File): Boolean {
        val about = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, file.name)
            // Nobody sees it before it is whole.
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val store = activity.contentResolver
        val place = store.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, about) ?: return false
        val whole = moved(file, place)
        if (whole) store.update(place, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null) else store.delete(place, null, null)
        return whole
    }

    private suspend fun moved(file: File, to: Uri): Boolean = withContext(Dispatchers.IO) {
        try {
            activity.contentResolver.openOutputStream(to)?.use { out -> file.inputStream().use { it.copyTo(out) } } != null
        } catch (_: IOException) {
            false
        } finally {
            file.delete()
        }
    }

    override fun picture(then: (Picked) -> Unit) = open(gallery, PickVisualMediaRequest(PickVisualMedia.ImageOnly), then)

    override suspend fun read(path: String, most: Int): ImageBitmap? = withContext(Dispatchers.IO) {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) decoded(File(path), most) else olderDecoded(path, most)
        } catch (_: IOException) {
            null
        }?.asImageBitmap()
    }

    @RequiresApi(Build.VERSION_CODES.P)
    private fun decoded(file: File, most: Int) = ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
        // To be drawn from in software when it is cut.
        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        val (wide, high) = info.size.width to info.size.height
        val longest = maxOf(wide, high)
        if (longest > most) decoder.setTargetSize(maxOf(1, wide * most / longest), maxOf(1, high * most / longest))
    }

    private fun olderDecoded(path: String, most: Int): Bitmap? {
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(path, size)
        val step = BitmapFactory.Options().apply {
            inSampleSize = 1
            while (maxOf(size.outWidth, size.outHeight) / inSampleSize > most) inSampleSize *= 2
        }
        val picture = BitmapFactory.decodeFile(path, step) ?: return null
        val turn = when (ExifInterface(path).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)) {
            ExifInterface.ORIENTATION_ROTATE_90 -> 90f
            ExifInterface.ORIENTATION_ROTATE_180 -> 180f
            ExifInterface.ORIENTATION_ROTATE_270 -> 270f
            else -> return picture
        }
        return Bitmap.createBitmap(picture, 0, 0, picture.width, picture.height, Matrix().apply { postRotate(turn) }, true)
    }

    override suspend fun cut(picture: ImageBitmap, part: IntRect): String? = withContext(Dispatchers.IO) {
        try {
            val whole = Bitmap.createBitmap(picture.asAndroidBitmap(), part.left, part.top, part.width, part.height)
            val side = minOf(part.width, CUT_SIDE)
            val file = File.createTempFile("cut", ".png", folder())
            val written = file.outputStream().use { whole.scale(side, side).compress(Bitmap.CompressFormat.PNG, 100, it) }
            file.path.takeIf { written }
        } catch (_: IOException) {
            null
        }
    }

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
        private const val LIMIT = 100L * 1024 * 1024

        /** Twice what the server keeps, so it has something to shrink. */
        private const val CUT_SIDE = 512

        /** Holds copies only while they are sent; a new process empties it, but for spoken messages that wait. */
        fun folder(cache: File) = File(cache, "uploads")
    }
}
