// The contract between the core module and the parts that use it (screens, autofill,
// passkeys). One process, one open database at a time, shared by all of them.
//
// Nothing here logs. No name, path, URL or value may go into an exception message.

package app.keepasszero.core

import android.app.Activity
import android.net.Uri
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.Vault
import app.keepasszero.ffi.VaultException
import kotlinx.coroutines.flow.StateFlow

/** Everything the app keeps for its whole life. `Core.start(context)` in `Application.onCreate`. */
interface CoreServices {
    val settings: SettingsStore
    val recents: Recents
    val sessions: Sessions
    val quickUnlock: QuickUnlock
    val backups: Backups
    val clipboard: SecretClipboard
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
)

interface Recents {
    val items: StateFlow<List<DatabaseRef>>

    /** Keeps read and write access to a picked file across restarts and puts it first. */
    suspend fun add(uri: Uri): DatabaseRef

    fun setKeyFile(id: String, keyFile: Uri?)

    /** Also removes its quick unlock, its pending copy if it holds nothing new, and the access grant. */
    suspend fun forget(id: String)
}

/** Password bytes and key file for one unlock. The callee wipes [password]. */
class UnlockInput(val password: ByteArray?, val keyFile: Uri?)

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

    /** With the material [QuickUnlock.unwrap] gave. */
    suspend fun unlock(database: DatabaseRef, quick: ByteArray): UnlockOutcome

    /** Creates a file the user picked with `ACTION_CREATE_DOCUMENT` and opens it. */
    suspend fun create(uri: Uri, name: String, input: UnlockInput): UnlockOutcome

    fun cancelUnlock()

    /** Wipes the decrypted database at once. A save that runs keeps its pending copy. */
    fun lock()

    /** Any touch or key in our screens: restarts the idle timer. */
    fun userActive()
}

sealed interface UnlockOutcome {
    data class Opened(val session: Session, val recovered: Boolean) : UnlockOutcome
    data class Failed(val reason: Failure) : UnlockOutcome
}

/** Why something did not work, for the screens to word. */
enum class Failure {
    WRONG_CREDENTIALS, NOT_A_DATABASE, DAMAGED, UNSUPPORTED, TOO_LARGE, BAD_KEY_FILE,
    /** The access grant is gone or the provider refuses: pick the file again. */
    NO_ACCESS,
    FILE_MISSING, OFFLINE, READ_ONLY, NO_SPACE,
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

    /** The user agreed to convert a KDBX 3.1 file. */
    var allowUpgrade: Boolean

    /** Reads off the main thread. Throws [VaultException]. */
    suspend fun <T> read(block: (Vault) -> T): T

    /**
     * Applies the commands as one step and saves. When a command is refused nothing changes
     * and the exception comes out. When the save fails the change stays in memory and in an
     * encrypted pending copy, and [SaveOutcome.Kept] says why.
     * Returns the id the last creating command made.
     */
    suspend fun edit(build: (Vault) -> List<Command>): EditOutcome

    /** Tries again after [SaveState.Pending]. */
    suspend fun save(): SaveOutcome

    /** Looks at the file and merges what changed elsewhere. True when something did. */
    suspend fun refresh(): Boolean
}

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
    fun isEnabled(databaseId: String): Boolean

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
)

interface SettingsStore {
    val current: StateFlow<Settings>
    fun update(change: (Settings) -> Settings)
}

data class Backup(val id: String, val time: Long, val size: Long)

/** Encrypted earlier versions of each file, in the app's private storage. */
interface Backups {
    suspend fun list(databaseId: String): List<Backup>
    suspend fun read(databaseId: String, backup: Backup): ByteArray

    /** Writes a backup to a new file the user picked. */
    suspend fun export(databaseId: String, backup: Backup, to: Uri)
}

interface SecretClipboard {
    /** Marked sensitive; cleared after the set time if it is still ours. */
    fun copy(value: ByteArray)
    fun clearIfOurs()
}
