package app.keepasszero.core

import android.net.Uri
import android.os.CancellationSignal
import app.keepasszero.ffi.CancelToken
import app.keepasszero.ffi.Credentials
import app.keepasszero.ffi.NewVaultSettings
import app.keepasszero.ffi.UnlockPath
import app.keepasszero.ffi.Vault
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

internal class SessionManager(
    private val documents: Documents,
    private val copies: CopyStore,
    private val recents: RecentDatabases,
    private val quickUnlock: KeystoreQuickUnlock,
    private val costs: CostApprovals,
    private val scope: kotlinx.coroutines.CoroutineScope,
    private val watch: LockWatch,
    private val onLock: () -> Unit,
) : Sessions {
    private val _state = MutableStateFlow<SessionState>(SessionState.None)

    /** Reading it locks first when it is time to, also after the process had slept. */
    override val state: StateFlow<SessionState>
        get() {
            watch.enforce()
            return _state
        }

    private val parts = SessionParts(documents, copies, quickUnlock, costs, scope, { watch.enforce() }, ::keepKeyFile)
    private val fileLocks = mutableMapOf<String, Mutex>()

    private class Attempt {
        val token = CancelToken()
        val signal = CancellationSignal()
        val outcome = CompletableDeferred<UnlockOutcome>()
    }

    private var attempt: Attempt? = null

    init {
        watch.isOpen = { _state.value !is SessionState.None }
        watch.lock = ::lock
    }

    /** Only while it is open: a change of the key may end after the lock. */
    private fun keepKeyFile(session: DatabaseSession) = synchronized(this) {
        if ((_state.value as? SessionState.Open)?.session === session) recents.use(session.keyFile)
    }

    private fun filesOf(id: String) = synchronized(fileLocks) { fileLocks.getOrPut(id) { Mutex() } }

    @Volatile
    private var keeping: Job? = null

    override suspend fun unlock(database: DatabaseRef, input: UnlockInput) =
        attempt(database, input.password) { attempt ->
            if (input.allowUnusualCost) costs.approveAsked(database.id)
            val credentials = readCredentials(input, attempt)
            try {
                open(database, attempt, System.currentTimeMillis(), input.keyFile) { Vault.open(it, credentials, attempt.token) }
            } finally {
                credentials.wipe()
            }
        }

    override suspend fun unlock(
        database: DatabaseRef, quick: ByteArray, allowUnusualCost: Boolean,
    ): UnlockOutcome {
        val typedAt = quickUnlock.typedAt(database.id)
        val outcome = attempt(database, quick) { attempt ->
            if (allowUnusualCost) costs.approveAsked(database.id)
            open(database, attempt, typedAt, database.keyFile, database.keyFile != null) { Vault.openWithQuickUnlock(it, quick, attempt.token) }
        }
        // The credentials changed since: only typing the new ones helps.
        if (outcome is UnlockOutcome.Failed && outcome.reason == Failure.WRONG_CREDENTIALS) {
            quickUnlock.forgetMaterial(database.id)
        }
        return outcome
    }

    override suspend fun create(uri: Uri, name: String, input: UnlockInput): UnlockOutcome {
        val known = recents.items.value.any { it.uri == uri }
        val database = try {
            recents.add(uri)
        } catch (e: Exception) {
            input.password?.fill(0)
            if (e is CancellationException) throw e
            return UnlockOutcome.Failed(e.reason())
        }
        val outcome = attempt(database, input.password) { attempt ->
            // The picker can also give an existing file. It is never replaced here.
            if (documents.read(uri, attempt.signal).isNotEmpty()) throw StorageException(Failure.CONFLICT)
            // The place may be that of a database that was deleted elsewhere.
            quickUnlock.disable(database.id)
            val credentials = readCredentials(input, attempt)
            val vault = try {
                Vault.create(NewVaultSettings(name), credentials, now())
            } finally {
                credentials.wipe()
            }
            val before = copies.unsaved(database.id).map { it.file }
            val session = DatabaseSession(
                database, OpenedFile(vault, sha256(ByteArray(0)), null, emptyList(), recovered = true, hold = null),
                filesOf(database.id), parts, System.currentTimeMillis(), input.keyFile,
            )
            val saved = session.saveNew()
            if (saved is SaveOutcome.Kept) {
                session.close()
                // Nothing of the user's is in it.
                copies.unsaved(database.id).filter { it.file !in before }.forEach { copies.remove(database.id, it) }
                throw StorageException(saved.reason)
            }
            recents.setKeyFile(database.id, input.keyFile)
            session to false
        }
        if (outcome is UnlockOutcome.Failed && !known) recents.forget(database.id)
        return outcome
    }

    private suspend fun readCredentials(input: UnlockInput, attempt: Attempt): Credentials {
        val key = input.keyFile?.let {
            try {
                documents.read(it, attempt.signal, MAX_KEY_FILE)
            } catch (_: StorageException) {
                throw StorageException(Failure.BAD_KEY_FILE)
            }
        }
        // An empty field beside a key file means "no password".
        return Credentials(input.password?.copyOf()?.takeIf { it.isNotEmpty() || key == null }, key)
    }

    private fun Credentials.wipe() {
        password?.fill(0)
        keyFile?.fill(0)
    }

    private suspend fun open(
        database: DatabaseRef, attempt: Attempt, typedAt: Long, keyFile: Uri?, knowsKeyFile: Boolean = true,
        opener: (ByteArray) -> Vault,
    ): Pair<DatabaseSession, Boolean> {
        val file = documents.readSettled(database.uri, attempt.signal)
        val opened = CopyOpener(file, copies, database.id, { costs.check(database.id, it) }, opener).run()
        val session = DatabaseSession(database, opened, filesOf(database.id), parts, typedAt, keyFile, knowsKeyFile)
        if (opened.hold == null && opened.own == null) {
            // A good copy of what is there now, for when a later write by anyone breaks it.
            runCatching { copies.backUp(database.id, file) }
        }
        // The file holds everything. After a recovery the save that follows does this.
        if (!opened.recovered && !opened.checkpointStays) copies.setCheckpoint(database.id, file)
        if (opened.vault.unlockPath() != UnlockPath.QUICK_UNLOCK_WITHOUT_KDF) {
            quickUnlock.materialToKeep(database.id, opened.vault)?.let {
                quickUnlock.keep(database.id, it, typedAt)
                it.fill(0)
            }
        }
        return session to opened.recovered
    }

    /** Runs one unlock at a time; [work] can be abandoned at any point. Wipes [secret]. */
    private suspend fun attempt(
        database: DatabaseRef, secret: ByteArray?,
        work: suspend (Attempt) -> Pair<DatabaseSession, Boolean>,
    ): UnlockOutcome {
        lock()
        watch.touched()
        val attempt = Attempt()
        synchronized(this) {
            this.attempt = attempt
            _state.value = SessionState.Unlocking(database)
        }
        scope.launch(Dispatchers.IO) {
            val outcome = try {
                // An edit that the last lock cut off is offered after this unlock.
                keeping?.join()
                // A save of the session before may still be writing this file.
                val (session, recovered) = filesOf(database.id).withLock { work(attempt) }
                publish(attempt, session, recovered)
            } catch (e: Throwable) {
                ended(attempt)
                UnlockOutcome.Failed(e.reason())
            } finally {
                secret?.fill(0)
            }
            attempt.outcome.complete(outcome)
        }
        return try {
            attempt.outcome.await()
        } catch (e: CancellationException) {
            cancel(attempt)
            throw e
        }
    }

    private fun publish(attempt: Attempt, session: DatabaseSession, recovered: Boolean): UnlockOutcome {
        val current = synchronized(this) {
            (this.attempt === attempt).also {
                if (it) {
                    this.attempt = null
                    recents.use(session.keyFile)
                    _state.value = SessionState.Open(session)
                }
            }
        }
        if (!current) {
            session.close()
            return UnlockOutcome.Failed(Failure.CANCELLED)
        }
        watch.opened()
        recents.opened(session.database.id)
        // Bring the file up to date with what was recovered, unless it needs the user first.
        if (recovered && session.saveState.value !is SaveState.Pending) scope.launch { session.save() }
        return UnlockOutcome.Opened(session, recovered)
    }

    private fun ended(attempt: Attempt) = synchronized(this) {
        if (this.attempt === attempt) {
            this.attempt = null
            _state.value = SessionState.None
        }
    }

    private fun cancel(attempt: Attempt) {
        ended(attempt)
        attempt.outcome.complete(UnlockOutcome.Failed(Failure.CANCELLED))
        attempt.token.cancel()
        attempt.signal.cancel()
    }

    override fun cancelUnlock() {
        synchronized(this) { attempt }?.let(::cancel)
    }

    override fun lock() {
        cancelUnlock()
        ((_state.value as? SessionState.Open)?.session as? DatabaseSession)?.closing()
        val open = synchronized(this) {
            (_state.value as? SessionState.Open).also {
                if (it != null) {
                    _state.value = SessionState.None
                    recents.use(null)
                }
            }
        } ?: return
        (open.session as DatabaseSession).let {
            it.close()
            keeping = it.keeping
        }
        watch.closed()
        onLock()
    }

    override fun userActive() = watch.touched()

    override fun expectReturn() = watch.expectReturn()

    /** Waits until no save of this database runs. */
    suspend fun <T> withFile(id: String, block: suspend () -> T): T {
        // An unfinished edit that a lock keeps is stored without that turn.
        keeping?.join()
        return filesOf(id).withLock { block() }
    }
}
