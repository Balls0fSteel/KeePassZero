package app.vaultbadger

import androidx.compose.foundation.ScrollState
import androidx.compose.runtime.Composable
import app.vaultbadger.core.Session
import app.vaultbadger.ffi.Vault
import app.vaultbadger.ffi.VaultException
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.cancel
import kotlin.random.Random

/**
 * One screen and its state. Pages live in [AppModel.pages], so they survive a rotation, and
 * nothing of them goes into the saved instance state.
 */
abstract class Page(val app: AppModel) {
    val key: Int = made++
    val scope = MainScope()

    /** Kept here, so that coming back to a long page finds it where it was left. */
    val scroll = ScrollState(0)

    /** True while Back has something to do on this page, such as asking about unsaved text. */
    open val interceptsBack: Boolean get() = false
    open fun onBack() = Unit

    /** Forgets everything shown. Called when the page goes away and at once on a lock. */
    open fun close() = scope.cancel()

    @Composable
    abstract fun Content()

    private companion object {
        // Not from 0: after the process ended, Android would give what it saved for a page, such as an
        // open question to delete, to another page of the same number.
        var made = Random.nextInt()
    }
}

/** A page over the open database; it goes away with the lock. */
abstract class VaultPage(app: AppModel, val session: Session) : Page(app) {
    /** Null when the database is locked or the thing asked for is gone. */
    suspend fun <T> read(block: (Vault) -> T): T? =
        try {
            session.read(block)
        } catch (_: VaultException) {
            null
        }
}
