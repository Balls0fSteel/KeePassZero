package app.keepasszero.core

import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.security.MessageDigest

/** Ends the name of a file that is still being written. */
internal const val PART = ".part"

/** Writes a private file so that it is either whole and on disk, or not there. */
internal fun writeDurably(file: File, bytes: ByteArray) {
    val dir = file.parentFile ?: throw IOException()
    if (!dir.isDirectory && !dir.mkdirs() && !dir.isDirectory) throw IOException()
    val part = File(dir, file.name + PART)
    try {
        FileOutputStream(part).use {
            it.write(bytes)
            it.fd.sync()
        }
        if (!part.readBytes().contentEquals(bytes)) throw IOException()
        Os.rename(part.path, file.path)
    } catch (e: Exception) {
        part.delete()
        throw e
    }
    syncDirectory(dir)
}

/** Not every file system allows it; the rename then reaches the disk a little later. */
internal fun syncDirectory(dir: File) {
    try {
        val fd = Os.open(dir.path, OsConstants.O_RDONLY, 0)
        try {
            Os.fsync(fd)
        } finally {
            Os.close(fd)
        }
    } catch (_: ErrnoException) {
    }
}

internal fun sha256(bytes: ByteArray): String =
    MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
