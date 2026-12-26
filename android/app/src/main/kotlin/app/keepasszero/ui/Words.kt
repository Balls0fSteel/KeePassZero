package app.keepasszero.ui

import android.content.Context
import android.text.format.DateUtils
import android.text.format.Formatter
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import app.keepasszero.R
import app.keepasszero.core.DatabaseRef
import app.keepasszero.core.Failure
import app.keepasszero.ffi.ImportException
import app.keepasszero.ffi.ImportFormat
import app.keepasszero.ffi.KdfWeakness
import app.keepasszero.ffi.MergeReport
import app.keepasszero.ffi.StrengthRating
import app.keepasszero.ffi.Weakness
import java.text.DateFormat
import java.util.Date

/**
 * A message by its resource, so a model can hold it without a context. No data class: the same words
 * said again while they are still on screen are news, and must be shown again.
 */
class Words(@param:StringRes val id: Int, val args: List<Any> = emptyList()) {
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

/** Why another file was not merged in. */
fun Failure.mergeWords(): Words = when (this) {
    Failure.WRONG_CREDENTIALS -> Words(R.string.merge_other_key)
    Failure.CONFLICT -> Words(R.string.merge_refused)
    Failure.UNUSUAL_COST -> Words(R.string.merge_unusual_cost)
    else -> words()
}

/** What came in with another file. */
fun MergeReport.words(): Words {
    val counts = listOf(entriesAdded, entriesUpdated, entriesMoved, entriesDeleted)
    return when {
        !changed -> Words(R.string.merge_nothing)
        counts.all { it == 0uL } -> Words(R.string.merge_no_entries)
        else -> Words(R.string.merge_done, counts.map { it.toLong() })
    }
}

@StringRes
fun StrengthRating.words(): Int = when (this) {
    StrengthRating.VERY_WEAK -> R.string.strength_very_weak
    StrengthRating.WEAK -> R.string.strength_weak
    StrengthRating.FAIR -> R.string.strength_fair
    StrengthRating.STRONG -> R.string.strength_strong
    StrengthRating.VERY_STRONG -> R.string.strength_very_strong
}

/** Why a password is easy to guess. */
@StringRes
fun Weakness.words(): Int = when (this) {
    Weakness.SHORT -> R.string.weak_short
    Weakness.COMMON_PASSWORD -> R.string.weak_common
    Weakness.DICTIONARY_WORD -> R.string.weak_word
    Weakness.REPEATS -> R.string.weak_repeats
    Weakness.SEQUENCE -> R.string.weak_sequence
    Weakness.KEYBOARD_WALK -> R.string.weak_keyboard
    Weakness.DATE -> R.string.weak_date
    Weakness.FEW_CHARACTER_CLASSES -> R.string.weak_few_kinds
}

/** Why a file cannot be imported, and what to do. */
fun ImportException.words(): Words = Words(
    when (this) {
        is ImportException.NotRecognized -> R.string.import_not_recognized
        is ImportException.Encrypted -> R.string.import_encrypted
        is ImportException.Damaged -> R.string.import_damaged
        is ImportException.TooLarge -> R.string.import_too_large
        is ImportException.Empty -> R.string.import_empty
    }
)

@StringRes
fun ImportFormat.words(): Int = when (this) {
    ImportFormat.CSV -> R.string.import_format_csv
    ImportFormat.BITWARDEN_JSON -> R.string.import_format_bitwarden
    ImportFormat.ONE_PASSWORD1PUX -> R.string.import_format_1password
}

@StringRes
fun KdfWeakness.words(): Int = when (this) {
    KdfWeakness.LOW_MEMORY -> R.string.kdf_low_memory
    KdfWeakness.FEW_ITERATIONS -> R.string.kdf_few_iterations
    KdfWeakness.FEW_ROUNDS -> R.string.kdf_few_rounds
}

/** Where the file is, in words that help; null when nobody can tell. */
@Composable
fun DatabaseRef.place(): String? = if (isOnDevice) stringResource(R.string.on_device) else provider

fun dateTime(unix: Long): String =
    DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(unix * 1000))

@Composable
fun size(bytes: Long): String = Formatter.formatShortFileSize(LocalContext.current, bytes)

@Composable
fun ago(unixMillis: Long): String =
    if (System.currentTimeMillis() - unixMillis < DateUtils.MINUTE_IN_MILLIS) stringResource(R.string.just_now)
    else DateUtils.getRelativeTimeSpanString(unixMillis, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS).toString()
