package com.loomis.mobile.app

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.content.pm.Signature
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Build.VERSION
import android.os.Build.VERSION_CODES
import android.provider.Settings
import com.loomis.mobile.core.Build
import com.loomis.mobile.core.NewerFile
import com.loomis.mobile.core.Updates
import com.loomis.mobile.core.Updating
import com.loomis.mobile.core.changed
import com.loomis.mobile.core.cutOff
import com.loomis.mobile.core.fetchable
import com.loomis.mobile.core.tooLarge
import com.loomis.mobile.core.unfit
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.security.DigestInputStream
import java.security.MessageDigest
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Why an update stopped, in words for the person. */
private class Refused(val why: String) : Exception(why)

/** Brings a newer Loomis onto this phone: fetched into the app's own folder, checked there, and installed by Android once the person agrees. */
internal class AppUpdates(private val app: LoomisApplication, private val scope: CoroutineScope) : Updates {
    override val state = MutableStateFlow<Updating>(Updating.No)
    override val metered get() = app.getSystemService(ConnectivityManager::class.java).isActiveNetworkMetered
    private val folder = File(app.cacheDir, "updates")
    private val file = File(folder, "Loomis.apk")
    private val packages get() = app.packageManager

    /** What Android was asked last. An answer about one before it says nothing any more. */
    @Volatile
    private var asked = PackageInstaller.SessionInfo.INVALID_ID

    /** What goes on. It begins with deleting what an update before left behind: that is in place, or was given up. */
    private var work: Job = scope.launch(Dispatchers.IO) { clear() }

    /** What the file has to be. */
    override var wanted: NewerFile? = null
        private set


    /** Cut when the person stops: a read waits for the network, and does not hear of it otherwise. */
    @Volatile
    private var line: HttpURLConnection? = null

    /** Android may end the app when a person allows it to install, and what was fetched would be gone: so that comes first. */
    override fun fetch(file: NewerFile) = start {
        wanted = file
        if (!packages.canRequestPackageInstalls()) {
            state.value = Updating.NeedsLeave
            return@start
        }
        state.value = Updating.Fetching(0, file.size)
        withContext(Dispatchers.IO) { download(file) }
        state.value = Updating.Checking
        withContext(Dispatchers.IO) { check() }
        state.value = Updating.Ready
    }

    /** The file must be the signed one, and a newer Loomis from the makers of this one. */
    private fun check() {
        val signed = wanted
        if (signed == null || !file.exists()) throw Refused("The file is gone. Fetch it again.")
        val wrong = changed(file.length(), file.inputStream().use(::sum), signed) ?: unfit(packages.getPackageArchiveInfo(file.path, certificates)?.build(), running())
        if (wrong != null) throw Refused(wrong)
    }

    override fun install() = start {
        if (packages.canRequestPackageInstalls()) {
            state.value = Updating.Asking
            withContext(Dispatchers.IO) {
                check()
                hand()
            }
        } else {
            state.value = Updating.NeedsLeave
        }
    }

    override fun allow() {
        app.window?.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.fromParts("package", app.packageName, null)))
    }

    /** The person is in the app again, maybe from allowing it. */
    fun back() {
        if (state.value != Updating.NeedsLeave || !packages.canRequestPackageInstalls()) return
        if (file.exists()) install() else wanted?.let(::fetch)
    }

    override fun stop() {
        val before = work
        work = scope.launch {
            before.end()
            withContext(Dispatchers.IO) { clear() }
            state.value = Updating.No
        }
    }

    private fun clear() {
        takeBack()
        folder.deleteRecursively()
    }

    /** Android no longer has anything of ours to install. Its answers to that are about nothing any more. */
    private fun takeBack() {
        asked = PackageInstaller.SessionInfo.INVALID_ID
        val installer = packages.packageInstaller
        for (session in installer.mySessions) {
            try {
                installer.abandonSession(session.sessionId)
            } catch (_: SecurityException) {
                // It ended meanwhile.
            }
        }
    }

    private suspend fun Job.end() {
        cancel()
        withContext(Dispatchers.IO) { line?.disconnect() }
        join()
    }

    /** One thing at a time. What goes wrong deletes the file and says why. */
    private fun start(step: suspend () -> Unit) {
        val before = work
        work = scope.launch {
            before.end()
            try {
                step()
            } catch (refused: Refused) {
                fail(refused.why)
            } catch (_: IOException) {
                fail(withContext(Dispatchers.IO) { cutOff((wanted?.size ?: 0) - file.length(), app.cacheDir.usableSpace) })
            } catch (_: SecurityException) {
                fail("Android did not let Loomis install it.")
            } catch (ended: CancellationException) {
                throw ended
            } catch (_: IllegalStateException) {
                fail("Android could not take the update. Try again.")
            }
        }
    }

    private suspend fun fail(why: String) {
        withContext(Dispatchers.IO) { clear() }
        state.value = Updating.Failed(why)
    }

    private suspend fun download(wanted: NewerFile) {
        val tried = app.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0
        if (!fetchable(wanted.address, tried)) throw Refused("The address of the update is not safe, so it was not used.")
        clear()
        if (!folder.mkdirs()) throw IOException("no folder for the update")
        tooLarge(wanted.size, folder.usableSpace)?.let { throw Refused(it) }
        // It follows from one https address to another, and never to one without.
        val line = URL(wanted.address).openConnection() as HttpURLConnection
        this.line = line
        try {
            // Android would tell the phone's model and version.
            line.setRequestProperty("User-Agent", "Loomis")
            line.connectTimeout = CONNECT_MS
            line.readTimeout = READ_MS
            if (line.responseCode != HttpURLConnection.HTTP_OK) throw Refused("The update is not there yet (${line.responseCode}). Try again later.")
            line.inputStream.use { from -> file.outputStream().use { to -> copy(from, to, wanted) } }
            if (file.length() < wanted.size) throw IOException("the update ended early")
        } finally {
            line.disconnect()
            this.line = null
        }
    }

    private suspend fun copy(from: InputStream, to: OutputStream, wanted: NewerFile) {
        val some = ByteArray(64 * 1024)
        var got = 0L
        var said = 0L
        while (true) {
            currentCoroutineContext().ensureActive()
            val read = from.read(some)
            if (read < 0) return
            got += read
            if (got > wanted.size) changed(got, "", wanted)?.let { throw Refused(it) }
            to.write(some, 0, read)
            if (got - said >= STEP || got == wanted.size) {
                said = got
                state.value = Updating.Fetching(got, wanted.size)
            }
        }
    }

    /** Gives the file to Android, which asks the person and answers [InstallReceiver]. */
    private fun hand() {
        takeBack()
        val installer = packages.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL)
        params.setAppPackageName(app.packageName)
        params.setSize(file.length())
        // Also where Android would let an app update itself without a word.
        if (VERSION.SDK_INT >= VERSION_CODES.S) params.setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_REQUIRED)
        val id = installer.createSession(params)
        asked = id
        try {
            installer.openSession(id).use { session ->
                session.openWrite("Loomis", 0, file.length()).use { to ->
                    file.inputStream().use { it.copyTo(to) }
                    session.fsync(to)
                }
                // Android writes into it how it went, so it has to be changeable; only our own receiver gets it.
                val changeable = if (VERSION.SDK_INT >= VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
                val answer = PendingIntent.getBroadcast(app, id, Intent(app, InstallReceiver::class.java), PendingIntent.FLAG_UPDATE_CURRENT or changeable)
                session.commit(answer.intentSender)
            }
        } catch (error: IOException) {
            installer.abandonSession(id)
            throw Refused("The phone could not take the file. Free some room, then try again.").apply { initCause(error) }
        }
    }

    /** What Android says to what it was handed. */
    fun answered(intent: Intent) {
        if (intent.getIntExtra(PackageInstaller.EXTRA_SESSION_ID, PackageInstaller.SessionInfo.INVALID_ID) != asked) return
        when (val how = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> app.window?.startActivity(question(intent) ?: return)
            PackageInstaller.STATUS_SUCCESS -> stop()
            PackageInstaller.STATUS_FAILURE_ABORTED -> state.value = Updating.Declined
            else -> start { throw Refused(refusal(how)) }
        }
    }

    private fun refusal(how: Int): String = when (how) {
        PackageInstaller.STATUS_FAILURE_STORAGE -> "There is not enough room on the phone. Free some, then try again."
        PackageInstaller.STATUS_FAILURE_BLOCKED -> "This phone does not let Loomis install updates."
        PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> "This version does not run on this phone."
        else -> "Android did not install the update, so it was deleted."
    }

    @Suppress("DEPRECATION")
    private fun question(intent: Intent): Intent? =
        if (VERSION.SDK_INT >= VERSION_CODES.TIRAMISU) intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java) else intent.getParcelableExtra(Intent.EXTRA_INTENT)

    private fun running(): Build = packages.getPackageInfo(app.packageName, certificates).build()

    @Suppress("DEPRECATION")
    private val certificates = PackageManager.GET_SIGNATURES or if (VERSION.SDK_INT >= VERSION_CODES.P) PackageManager.GET_SIGNING_CERTIFICATES else 0

    @Suppress("DEPRECATION")
    private fun PackageInfo.build(): Build {
        val new = VERSION.SDK_INT >= VERSION_CODES.P
        val signers: Array<Signature>? = (if (new) signingInfo?.apkContentsSigners else null) ?: signatures
        return Build(packageName, if (new) longVersionCode else versionCode.toLong(), signers.orEmpty().map { sum(it.toByteArray().inputStream()) }.toSet())
    }

    private fun sum(of: InputStream): String {
        val digest = MessageDigest.getInstance("SHA-256")
        val some = ByteArray(64 * 1024)
        DigestInputStream(of, digest).let { while (it.read(some) >= 0) Unit }
        return digest.digest().toHexString()
    }

    private companion object {
        const val CONNECT_MS = 15_000
        const val READ_MS = 60_000

        /** How often it is told how far it is. */
        const val STEP = 256L * 1024
    }
}

/** Hears from Android how an update goes. */
class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = (context.applicationContext as LoomisApplication).updates.answered(intent)
}
