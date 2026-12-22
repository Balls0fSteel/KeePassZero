package app.keepasszero.ui

import android.content.Context
import android.text.format.DateUtils
import android.text.format.Formatter
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import app.keepasszero.R
import app.keepasszero.core.Failure
import app.keepasszero.ffi.KdfWeakness
import app.keepasszero.ffi.StrengthRating
import java.text.DateFormat
import java.util.Date

/** A message by its resource, so a model can hold it without a context. */
data class Words(@param:StringRes val id: Int, val args: List<Any> = emptyList()) {
    constructor(@StringRes id: Int, arg: Any) : this(id, listOf(arg))

    @Composable
    fun text(): String = stringResource(id, *args.toTypedArray())

    fun text(context: Context): String = context.getString(id, *args.toTypedArray())
}

/** What went wrong and what to do next. */
fun Failure.words(): Words = Words(
    when (this) {
        Failure.WRONG_CREDENTIALS -> R.string.failure_wrong_credentials
        Failure.NOT_A_DATABASE -> R.string.failure_not_a_database
        Failure.DAMAGED -> R.string.failure_damaged
        Failure.UNSUPPORTED -> R.string.failure_unsupported
        Failure.UNUSUAL_COST -> R.string.failure_unusual_cost
        Failure.TOO_LARGE -> R.string.failure_too_large
        Failure.BAD_KEY_FILE -> R.string.failure_bad_key_file
        Failure.NO_ACCESS -> R.string.failure_no_access
        Failure.FILE_MISSING -> R.string.failure_file_missing
        Failure.OFFLINE -> R.string.failure_offline
        Failure.READ_ONLY -> R.string.failure_read_only
        Failure.SIGN_IN -> R.string.failure_sign_in
        Failure.NO_SPACE -> R.string.failure_no_space
        Failure.WRITE_NOT_KEPT -> R.string.failure_write_not_kept
        Failure.CONFLICT -> R.string.failure_conflict
        Failure.UPGRADE_NEEDED -> R.string.failure_upgrade_needed
        Failure.LOCKED -> R.string.failure_locked
        Failure.CANCELLED -> R.string.failure_cancelled
        Failure.INTERNAL -> R.string.failure_internal
    }
)

@StringRes
fun StrengthRating.words(): Int = when (this) {
    StrengthRating.VERY_WEAK -> R.string.strength_very_weak
    StrengthRating.WEAK -> R.string.strength_weak
    StrengthRating.FAIR -> R.string.strength_fair
    StrengthRating.STRONG -> R.string.strength_strong
    StrengthRating.VERY_STRONG -> R.string.strength_very_strong
}

@StringRes
fun KdfWeakness.words(): Int = when (this) {
    KdfWeakness.LOW_MEMORY -> R.string.kdf_low_memory
    KdfWeakness.FEW_ITERATIONS -> R.string.kdf_few_iterations
    KdfWeakness.FEW_ROUNDS -> R.string.kdf_few_rounds
}

fun dateTime(unix: Long): String =
    DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(unix * 1000))

@Composable
fun size(bytes: Long): String = Formatter.formatShortFileSize(LocalContext.current, bytes)

@Composable
fun ago(unixMillis: Long): String =
    if (System.currentTimeMillis() - unixMillis < DateUtils.MINUTE_IN_MILLIS) stringResource(R.string.just_now)
    else DateUtils.getRelativeTimeSpanString(unixMillis, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS).toString()
