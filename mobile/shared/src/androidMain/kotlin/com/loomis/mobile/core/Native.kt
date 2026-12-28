package com.loomis.mobile.core

import android.system.Os
import java.io.File

/** The Rust core. Its function names are looked up by JNI, so they are kept from renaming. */
object Native {
    init {
        // Android 14 and later keep the current certificates in the first one.
        val certificates = listOf("/apex/com.android.conscrypt/cacerts", "/system/etc/security/cacerts").filter { File(it).isDirectory }
        Os.setenv("SSL_CERT_DIR", certificates.joinToString(":"), true)
        System.loadLibrary("loomis")
    }

    /** Once per process. */
    external fun open(dir: String, device: String, host: Host)

    /** Returns at once; the answer comes to [Host.reply]. */
    external fun call(id: Long, call: ByteArray)
}

/** Called by Rust, from its own threads. */
interface Host {
    fun reply(id: Long, reply: ByteArray)
    fun event(event: ByteArray)
    fun browse(url: String)

    /** Null where the sheet cannot be shown, empty when the person closed it. */
    fun googleSheet(clientId: String, nonce: String): String?
    fun secret(key: String): String?
    fun keep(key: String, value: String?)
}
