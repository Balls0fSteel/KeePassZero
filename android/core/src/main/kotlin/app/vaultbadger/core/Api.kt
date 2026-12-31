// The contract between the core module and the parts that use it (screens, autofill,
// passkeys). One process, one open database at a time, shared by all of them.
//
// Nothing here logs. No name, path, URL or value may go into an exception message.

package app.vaultbadger.core

import android.app.Activity
import android.net.Uri
import app.vaultbadger.ffi.Command
import app.vaultbadger.ffi.MergeReport
import app.vaultbadger.ffi.Vault
import app.vaultbadger.ffi.VaultException
import kotlinx.coroutines.flow.StateFlow

/**
 * Everything the app keeps for its whole life. [Core] implements it: call `Core.start(context)`
 * in `Application.onCreate` (again is harmless), then use `Core.sessions` and the others.
 */
interface CoreServices {
    val settings: SettingsStore
    val recents: Recents
    val sessions: Sessions
    val quickUnlock: QuickUnlock
    val backups: Backups
    val clipboard: SecretClipboard

    /** The services this build reaches itself (D35); none in an offline one. */
    val clouds: List<Cloud> get() = emptyList()
}

/** A database the user has opened. The key file's contents are never kept, only where it is. */
data class DatabaseRef(
    val id: String,
    val uri: Uri,
    val name: String,
    /** The app that provides the file, as the system names it ("OneDrive"), when known. */
    val provider: String?,
    val keyFile: Uri?,
    val lastOpened: Long,
) {
    /** The name for people: every file here is a .kdbx. */
    val title: String get() = titleOf(name)

    /** In the storage of this device. Android then names a part of itself as the [provider], such as "Download Manager". */
    val isOnDevice: Boolean
        get() = when (uri.authority) {
            "com.android.providers.downloads.documents", "com.android.providers.media.documents" -> true
            // Memory cards and USB sticks have the same provider.
            "com.android.externalstorage.documents" -> uri.lastPathSegment.orEmpty().startsWith("primary:")
            else -> false
        }
}

internal fun titleOf(name: String) = if (name.endsWith(".kdbx", ignoreCase = true)) name.dropLast(5).ifBlank { name } else name

/** A larger key file is refused. */
const val MAX_KEY_FILE = 16 shl 20

interface Recents {
    val items: StateFlow<List<DatabaseRef>>

    /**
     * Keeps read and write access to a picked file across restarts and puts it first.
     *
     * A file app may only lend a file, for reading and for this once. When the same file was
     * picked before, the answer is that one, which can be saved.
     */
    suspend fun add(uri: Uri): DatabaseRef

    /** Another app lent this file: it cannot be saved, and is out of reach after a restart. */
    fun isLent(database: DatabaseRef): Boolean

    /** The database unlocked last, unless another app lent its file for that one time only. */
    fun lastUsed(): DatabaseRef?

    /** [id] was unlocked just now. Filling and passkeys offer only databases that were. */
    fun opened(id: String)

    /** Null forgets it. The access it needs is kept as long as it is listed or in use. */
    fun setKeyFile(id: String, keyFile: Uri?)

    /** Also removes its quick unlock, its pending copy if it holds nothing new, and the access grant. */
    suspend fun forget(id: String)
}

/**
 * Password bytes and key file for one unlock. The callee wipes [password].
 *
 * After [Failure.UNUSUAL_COST], and the user's yes, unlock again with [allowUnusualCost]. The
 * yes is for the cost that was refused and is remembered for this database; any other unusual
 * cost is asked about again, also when the flag is always set.
 */
class UnlockInput(val password: ByteArray?, val keyFile: Uri?, val allowUnusualCost: Boolean = false)

sealed interface SessionState {
    data object None : SessionState
    data class Unlocking(val database: DatabaseRef) : SessionState
    data class Open(val session: Session) : SessionState
}

interface Sessions {
    val state: StateFlow<SessionState>

    /**
     * Opens a database, closing another open one first. A copy left from an unfinished save is
     * merged in ([UnlockOutcome.recovered]). Throws nothing: every failure is an outcome.
     */
    suspend fun unlock(database: DatabaseRef, input: UnlockInput): UnlockOutcome

    /** With the material [QuickUnlock.unwrap] gave, which is wiped. */
    suspend fun unlock(
        database: DatabaseRef, quick: ByteArray, allowUnusualCost: Boolean = false,
    ): UnlockOutcome

    /** Creates a file the user picked with `ACTION_CREATE_DOCUMENT`, opens it and remembers its key file. */
    suspend fun create(uri: Uri, name: String, input: UnlockInput): UnlockOutcome

    fun cancelUnlock()

    /** Wipes the decrypted database at once. A save that runs keeps its pending copy. */
    fun lock()

    /** Any touch or key in our screens: restarts the idle timer. */
    fun userActive()

    /**
     * Call right before our own file picker, camera page or system prompt opens. The next
     * single stay in the background may then last 120 seconds, or `lockAfterSeconds` when that
     * is longer. Used up when we return, and lapses when we do not leave within 10 seconds.
     * The screen going off still locks at once.
     */
    fun expectReturn()
}

sealed interface UnlockOutcome {
    data class Opened(val session: Session, val recovered: Boolean) : UnlockOutcome
    data class Failed(val reason: Failure) : UnlockOutcome
}

/** Why something did not work, for the screens to word. */
enum class Failure {
    WRONG_CREDENTIALS, NOT_A_DATABASE, DAMAGED, UNSUPPORTED, TOO_LARGE, BAD_KEY_FILE,
    /**
     * The file, or a copy to merge, asks for far more key derivation work than any app sets.
     * Nothing was run. Ask the user, then see [UnlockInput]. On a save: the file was changed
     * to such a cost meanwhile; the next unlock asks.
     */
    UNUSUAL_COST,
    /** The access grant is gone or the provider refuses: pick the file again. */
    NO_ACCESS,
    FILE_MISSING, OFFLINE, READ_ONLY, NO_SPACE,
    /** The cloud service wants the user to sign in again. */
    SIGN_IN,
    /** The provider accepted a write but gives other bytes back. */
    WRITE_NOT_KEPT,
    /** The file on the provider is another database, or cannot be merged. */
    CONFLICT,
    /** Reading was from KDBX 3.1: saving converts it, ask first ([Session.allowUpgrade]). */
    UPGRADE_NEEDED,
    LOCKED, CANCELLED, INTERNAL,
}

interface Session {
    val database: DatabaseRef

    /** Goes up with every change, also one merged from the file. Screens reload on it. */
    val revision: StateFlow<Long>
    val saveState: StateFlow<SaveState>

    /** The key file this database opens with, also when it is not remembered. See [knowsKeyFile]. */
    val keyFile: Uri?

    /** False after a quick unlock without a remembered key file: there may be one. */
    val knowsKeyFile: Boolean

    /** The master key was changed to one with [file], or without a key file. */
    fun usesKeyFile(file: Uri?)

    /** The user agreed to convert a KDBX 3.1 file. */
    var allowUpgrade: Boolean

    /** Reads off the main thread. Throws [VaultException]. */
    suspend fun <T> read(block: (Vault) -> T): T

    /**
     * One transaction and one save. [build] returns the commands to apply. It may also apply
     * commands itself, on the vault it is given, when the next one needs a new id:
     *
     *     edit { v -> val id = v.apply(Command.AddEntry(group), now()).createdId!!
     *                 listOf(Command.EditEntry(id, fields)) }
     *
     * When [build] throws or a command is refused, everything is rolled back, nothing is saved
     * and the exception comes out. (The core can take back 50 steps; keep an edit shorter.)
     * `SetKdf`, `SetCipher`, `SetCompression` and `ChangeCredentials` cannot be undone, so they
     * go in the returned list and only with their own kind: a mix is `InvalidArgument`.
     *
     * When the save fails the change stays in memory and in an encrypted pending copy, and
     * [SaveOutcome.Kept] says why. The save goes on when the caller's coroutine is cancelled.
     * [EditOutcome.createdId] is the id the last creating command made, wherever it ran.
     */
    suspend fun edit(build: (Vault) -> List<Command>): EditOutcome

    /**
     * Reverts the last edit and saves. Throws `VaultException.NotFound` when there is none;
     * read `Vault.undoState()` for the buttons.
     */
    suspend fun undo(): EditOutcome

    /** Repeats what was undone last and saves. */
    suspend fun redo(): EditOutcome

    /** Tries again after [SaveState.Pending]. */
    suspend fun save(): SaveOutcome

    /** Looks at the file and merges what changed elsewhere. True when something did. */
    suspend fun refresh(): Boolean

    /**
     * Merges another copy of this database, which is only read, and saves when something came
     * in; [saveState] tells how that went. It must open with this database's key. Cannot be
     * undone. Throws [StorageException], and then nothing changed: WRONG_CREDENTIALS for
     * another key, CONFLICT for another database or changes that do not fit together.
     */
    suspend fun merge(from: Uri): MergeReport

    /**
     * The change on screen that is not made yet, asked for when the database locks: what [edit]
     * would get, or null when there is nothing to keep. It goes into an encrypted private copy,
     * never into the file by itself (D43).
     */
    var unfinished: (() -> ((Vault) -> List<Command>)?)?

    /** Keeps the [unfinished] edit like a lock does, while the form stays: the app may be ended in the background. */
    fun keepAside()

    /** The form is in front again: what [keepAside] kept goes. */
    fun dropAside()

    /** A lock cut a change off, and it can still be made with [restoreDraft]. */
    val hasDraft: Boolean

    /** Makes that change now and saves it. False: it could not be made, and still waits. */
    suspend fun restoreDraft(): Boolean

    /** The user does not want it. */
    suspend fun dropDraft()
}

/** The time commands take, in Unix seconds. */
fun now(): Long = System.currentTimeMillis() / 1000

data class EditOutcome(val createdId: String?, val save: SaveOutcome)

sealed interface SaveOutcome {
    /** The provider gave the same bytes back. It may still be uploading them. */
    data class Saved(val merged: Boolean) : SaveOutcome
    data class Kept(val reason: Failure) : SaveOutcome
}

sealed interface SaveState {
    data object Clean : SaveState
    data object Saving : SaveState
    data class Pending(val reason: Failure) : SaveState
}

/**
 * Unlocking with a strong biometric (D20, D34): the material is wrapped by a Keystore key
 * that needs the biometric for each use and dies when biometrics change.
 */
interface QuickUnlock {
    fun isAvailable(): Boolean
    /** The user turned it on for this database. */
    fun isEnabled(databaseId: String): Boolean

    /** On, and the prompt can open the database now: not expired, the key is there. */
    fun isReady(databaseId: String): Boolean

    /** Shows the system prompt. False when the user cancelled or it failed. */
    suspend fun enable(activity: Activity, session: Session): Boolean

    /** Shows the system prompt. Null: cancelled, expired or the key is gone; ask for the password. */
    suspend fun unwrap(activity: Activity, databaseId: String): ByteArray?
    fun disable(databaseId: String)
}

data class Settings(
    /** Seconds in the background until the lock; 0 is at once. The screen going off always locks. */
    val lockAfterSeconds: Int = 60,
    /** Minutes without a touch while our screens are open; 0 is never. */
    val idleLockMinutes: Int = 5,
    val clipboardSeconds: Int = 30,
    val rememberDatabases: Boolean = true,
    /** Days until quick unlock asks for the password again. */
    val quickUnlockDays: Int = 7,
    val blockScreenshots: Boolean = true,
    val backupCount: Int = 10,
    /** Entry lists show the latest change first, not the titles in order. */
    val newestFirst: Boolean = false,
)

interface SettingsStore {
    val current: StateFlow<Settings>
    fun update(change: (Settings) -> Settings)
}

/** [unsaved]: changes the file never received; kept until a save holds them. */
data class Backup(val id: String, val time: Long, val size: Long, val unsaved: Boolean = false)

/** A file could not be read or written. */
class StorageException(val reason: Failure) : Exception()

/**
 * Encrypted versions of each file, in the app's private storage, newest first. The newest is
 * usually the file as it is now. Reading and exporting throw [StorageException].
 */
interface Backups {
    suspend fun list(databaseId: String): List<Backup>
    suspend fun read(databaseId: String, backup: Backup): ByteArray

    /** Writes a backup to a new file the user picked. */
    suspend fun export(databaseId: String, backup: Backup, to: Uri)
}

interface SecretClipboard {
    /**
     * Marked sensitive; cleared after the set time (0: never) if it is still ours. Android
     * lets nobody look at the clipboard from the background, so there it is cleared without
     * looking: a password left behind is worse than a later copy lost. Does not wipe [value].
     */
    fun copy(value: ByteArray)
    fun clearIfOurs()
}
