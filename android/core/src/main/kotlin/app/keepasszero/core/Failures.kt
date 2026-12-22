package app.keepasszero.core

import android.system.ErrnoException
import android.system.OsConstants
import app.keepasszero.ffi.VaultException

/** Why the core refused, for the screens to word. */
fun VaultException.failure(): Failure = when (this) {
    is VaultException.WrongKey, is VaultException.NoCredentials -> Failure.WRONG_CREDENTIALS
    is VaultException.NotKdbx -> Failure.NOT_A_DATABASE
    is VaultException.Damaged -> Failure.DAMAGED
    is VaultException.TooLarge -> Failure.TOO_LARGE
    is VaultException.InvalidKeyFile -> Failure.BAD_KEY_FILE
    is VaultException.Locked -> Failure.LOCKED
    is VaultException.Cancelled -> Failure.CANCELLED
    is VaultException.UpgradeRequired -> Failure.UPGRADE_NEEDED
    is VaultException.MergeConflict -> Failure.CONFLICT
    is VaultException.Unsupported, is VaultException.HardwareKeyMissing,
    is VaultException.HardwareKeyTimeout, is VaultException.HardwareKeyNotTouched,
    is VaultException.HardwareKeyFailed, is VaultException.HardwareKeyMismatch,
    -> Failure.UNSUPPORTED
    else -> Failure.INTERNAL
}

/** For the outer edge of an operation: every way it can end, as a reason. */
internal fun Throwable.reason(): Failure = when (this) {
    is VaultException -> failure()
    is StorageException -> reason
    is OutOfMemoryError -> Failure.TOO_LARGE
    else -> if (isDiskFull()) Failure.NO_SPACE else Failure.INTERNAL
}

internal fun Throwable.errno(): Int? =
    generateSequence(this) { it.cause }.take(8).filterIsInstance<ErrnoException>().firstOrNull()?.errno

internal fun Throwable.isDiskFull() = errno().let { it == OsConstants.ENOSPC || it == OsConstants.EDQUOT }
