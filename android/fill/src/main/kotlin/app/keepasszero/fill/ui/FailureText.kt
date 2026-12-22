package app.keepasszero.fill.ui

import androidx.annotation.StringRes
import app.keepasszero.core.Failure
import app.keepasszero.fill.R

@StringRes
internal fun unlockText(reason: Failure): Int = when (reason) {
    Failure.WRONG_CREDENTIALS -> R.string.fill_unlock_wrong
    Failure.BAD_KEY_FILE -> R.string.fill_unlock_bad_key_file
    Failure.NO_ACCESS -> R.string.fill_unlock_no_access
    Failure.FILE_MISSING -> R.string.fill_unlock_missing
    Failure.OFFLINE -> R.string.fill_unlock_offline
    Failure.SIGN_IN -> R.string.fill_cloud_sign_in
    Failure.NOT_A_DATABASE, Failure.DAMAGED -> R.string.fill_unlock_damaged
    Failure.UNSUPPORTED, Failure.TOO_LARGE -> R.string.fill_unlock_unsupported
    // Only the app itself asks whether to go on; it remembers the yes.
    Failure.UNUSUAL_COST -> R.string.fill_unlock_unusual_cost
    else -> R.string.fill_unlock_failed
}

/** Why the provider's file does not have the change yet. */
@StringRes
internal fun saveText(reason: Failure): Int = when (reason) {
    Failure.NO_ACCESS, Failure.READ_ONLY -> R.string.fill_save_read_only
    Failure.FILE_MISSING -> R.string.fill_save_missing
    Failure.OFFLINE -> R.string.fill_save_offline
    Failure.SIGN_IN -> R.string.fill_cloud_sign_in
    Failure.NO_SPACE -> R.string.fill_save_no_space
    Failure.CONFLICT, Failure.WRONG_CREDENTIALS -> R.string.fill_save_conflict
    Failure.UPGRADE_NEEDED -> R.string.fill_old_format
    Failure.UNUSUAL_COST -> R.string.fill_unlock_unusual_cost
    Failure.LOCKED -> R.string.fill_save_locked
    else -> R.string.fill_save_failed
}
