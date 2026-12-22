package app.keepasszero.core

import android.content.Intent
import android.net.Uri
import android.os.CancellationSignal
import kotlinx.coroutines.flow.StateFlow

/** Someone signed in to a cloud service. [label] is for the screen only. */
data class CloudAccount(val id: String, val label: String)

/** [place]: the folder it is in, where the service says so. */
data class CloudItem(
    val id: String, val name: String, val isFolder: Boolean, val size: Long, val changed: Long?, val place: String? = null,
)

/** Where the bytes of the last read came from. */
enum class CloudState { FRESH, OFFLINE, SIGN_IN }

sealed interface SignInState {
    data object Idle : SignInState
    data object Running : SignInState
    /** [picked]: the address of the file the user chose on the service's page, if any. */
    data class Done(val account: CloudAccount, val picked: Uri? = null) : SignInState
    /** Null: the user turned back. */
    data class Failed(val reason: Failure?) : SignInState
}

/** Someone else wrote the file after we read it. It is still theirs: read and merge again. */
class ChangedMeanwhile : Exception()

/**
 * A cloud service this app reaches itself, over the internet (D35). Its files have addresses of
 * the form `kpz-cloud://<service>/<account>/<file>`, which work wherever a picked file does.
 * What goes wrong comes as a [StorageException].
 */
interface Cloud {
    /** The host of its addresses. */
    val id: String
    val name: String
    val accounts: StateFlow<List<CloudAccount>>
    val signIn: StateFlow<SignInState>

    /**
     * The user chooses each file for the app on the service's own page, and the app sees no
     * others: its top lists only those, without folders.
     */
    val picks: Boolean get() = false

    /**
     * Opens the service's own page in the browser; the app never sees the password. [picking]:
     * to choose a file there as well, where the service [picks]. [account]: who is asked for.
     */
    fun startSignIn(picking: Boolean = false, account: CloudAccount? = null): Intent

    /** The screen has dealt with the last result. */
    fun signInSeen()

    /** Forgets the account here. Files of it that are still listed ask to sign in again. */
    suspend fun signOut(account: CloudAccount)

    /** Folders first, then files, each once. [folder] null is the top. */
    suspend fun list(account: CloudAccount, folder: String?): List<CloudItem>

    /** The databases of the whole account, each once, as far as the service's search knows them. */
    suspend fun databases(account: CloudAccount): List<CloudItem>

    /** An empty file for a new database. An existing one of that name is never replaced. */
    suspend fun create(account: CloudAccount, folder: String?, name: String): Uri

    fun address(account: CloudAccount, item: CloudItem): Uri

    /** The name and size, also without a connection when the file was read before. */
    suspend fun about(uri: Uri): CloudItem

    /**
     * The newest version. Without a connection, or when the service wants a new sign-in, the
     * last version seen: the way back into the account may be in this very database.
     */
    suspend fun read(uri: Uri, signal: CancellationSignal?, limit: Int): ByteArray

    /** Of the last [read]. */
    fun state(uri: Uri): CloudState

    /** Replaces the version whose SHA-256 is [over], and no other: else [ChangedMeanwhile]. */
    suspend fun replace(uri: Uri, bytes: ByteArray, over: String)

    /** The file is no longer listed: removes what was kept of it here. */
    fun forget(uri: Uri)

    /** The user wants no trace of databases on this phone. */
    fun forgetFiles()

    companion object {
        const val SCHEME = "kpz-cloud"
    }
}
