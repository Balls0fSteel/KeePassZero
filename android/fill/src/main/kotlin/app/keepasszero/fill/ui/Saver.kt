package app.keepasszero.fill.ui

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.keepasszero.core.EditOutcome
import app.keepasszero.core.Failure
import app.keepasszero.core.SaveOutcome
import app.keepasszero.core.Session
import app.keepasszero.ffi.VaultException

/** One change and its save, which can be tried again without making the change twice. */
internal class Saver(private val session: Session) {
    sealed interface State {
        data object Ready : State
        data object Saving : State

        /** The change is in memory and in a pending copy, but not in the file. */
        data class Kept(val reason: Failure) : State

        /** The core refused the change: nothing changed. */
        data object Refused : State
        data object Saved : State
    }

    var state by mutableStateOf<State>(State.Ready)
        private set

    /** The change was made; only the file may still lack it. */
    var changed = false
        private set

    val busy get() = state == State.Saving

    /** True when the file has the change. */
    suspend fun run(change: suspend Session.() -> EditOutcome): Boolean {
        if (busy) return false
        state = State.Saving
        state = try {
            val outcome = if (changed) session.save() else session.change().also { changed = true }.save
            when (outcome) {
                is SaveOutcome.Saved -> State.Saved
                is SaveOutcome.Kept -> State.Kept(outcome.reason)
            }
        } catch (_: VaultException.Locked) {
            State.Kept(Failure.LOCKED)
        } catch (_: VaultException) {
            State.Refused
        }
        return state == State.Saved
    }

    /** The change is known to be in the database already, from before it was locked. */
    fun resume() {
        changed = true
    }
}
