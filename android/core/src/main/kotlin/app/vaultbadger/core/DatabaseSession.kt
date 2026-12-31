package app.vaultbadger.core

import android.net.Uri
import app.vaultbadger.ffi.Command
import app.vaultbadger.ffi.MergeReport
import app.vaultbadger.ffi.SaveOptions
import app.vaultbadger.ffi.Vault
import app.vaultbadger.ffi.VaultException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** What a session needs from the rest of the core. */
internal class SessionParts(
    val documents: Documents,
    val copies: CopyStore,
    val quickUnlock: KeystoreQuickUnlock,
    val costs: CostApprovals,
    /** Outlives every screen, so a save is never cut off by one closing. */
    val scope: CoroutineScope,
    /** Locks first when it is time to; called before the vault is used. */
    val enforceLock: () -> Unit,
    /** The key file of this session is another one now. */
    val onKeyFile: (DatabaseSession) -> Unit,
)

/**
 * The open database. Everything that touches the file runs one at a time under [files], which
 * also a later session of the same database waits for.
 *
 * A save (docs/work/android.md, "Safe saving through a provider"): encrypt, verify, keep an
 * unsaved copy in private storage; look at the file, merging what changed and starting again;
 * back up its bytes; write; read back; only then drop the unsaved copy.
 */
internal class DatabaseSession(
    override val database: DatabaseRef,
    opened: OpenedFile,
    private val files: Mutex,
    private val parts: SessionParts,
    /** When the user last typed the credentials; quick unlock expires from here. */
    val fullUnlockAt: Long,
    keyFile: Uri?,
    knowsKeyFile: Boolean = true,
) : Session {
    @Volatile
    override var keyFile = keyFile
        private set

    @Volatile
    override var knowsKeyFile = knowsKeyFile
        private set

    override fun usesKeyFile(file: Uri?) {
        keyFile = file
        knowsKeyFile = true
        parts.onKeyFile(this)
    }

    private val vault: Vault = opened.vault
    private val id = database.id

    private val _revision = MutableStateFlow(vault.revision().toLong())
    override val revision: StateFlow<Long> = _revision.asStateFlow()
    private val _saveState = MutableStateFlow(
        opened.hold?.let { SaveState.Pending(it) } ?: SaveState.Clean,
    )
    override val saveState: StateFlow<SaveState> = _saveState.asStateFlow()

    @Volatile
    override var allowUpgrade = false

    // Guarded by [files].

    /** Hash of the file as last read or written. */
    private var base = opened.base

    /** The encrypted copy of the vault at [revision], waiting for the file to take it. */
    private class Own(val copy: Copy, val revision: Long)

    private var own = opened.own?.let { Own(it, vault.revision().toLong()) }
    private var absorbed = opened.absorbed

    /** The revision the file holds; null when it must be written in any case. */
    @Volatile
    private var savedRevision: Long? =
        if (opened.recovered) null else vault.revision().toLong()

    /** The key, cipher or key derivation changed, which a merge does not see. */
    private var headerChanged = opened.headerChanged

    // Lock: changes that are only in memory hold the wiping back until they are encrypted.
    private val gate = Any()
    private var closed = false
    private var unkept = 0

    /** Held by what uses the vault once a lock may have come: a save after [saveNow]'s copy, and the draft. */
    private val late = Any()

    // Reading

    override suspend fun <T> read(block: (Vault) -> T): T {
        parts.enforceLock()
        if (synchronized(gate) { closed }) throw VaultException.Locked()
        return withContext(Dispatchers.Default) { block(vault) }
    }

    @Volatile
    override var unfinished: (() -> ((Vault) -> List<Command>)?)? = null
    private var draft: ((Vault) -> List<Command>)? = null

    /** Drafts of earlier sessions that the vault holds now. */
    @Volatile
    private var restored: List<Copy> = emptyList()

    /** Asks the form for its text, before anybody hears of the lock and the form is gone. */
    fun closing() {
        draft = runCatching { unfinished?.invoke() }.getOrNull()
    }

    /**
     * No call gets in any more, and the vault is wiped: now, or when a change that is only in
     * memory has been encrypted, usually within a second. A write that runs goes on with the
     * encrypted bytes.
     */
    fun close() {
        val build = draft
        draft = null
        unfinished = null
        synchronized(gate) {
            if (closed) return
            closed = true
            if (build != null) unkept++
            if (unkept == 0) vault.lock()
        }
        if (build != null) keeping = parts.scope.launch(Dispatchers.IO) { try { keepDraft(build) } finally { leave() } }
    }

    /** Runs while an unfinished edit is being kept, usually for less than a second after a lock. */
    @Volatile
    var keeping: Job? = null
        private set

    /**
     * Waits for changes that are only in memory, not for a save that waits for its service: that one
     * has its copy, and [ifOpen] keeps it from the vault, so the edit is in no file but the draft.
     * The vault cannot be wiped before those changes are encrypted anyway.
     */
    private suspend fun keepDraft(build: (Vault) -> List<Command>) {
        val until = System.nanoTime() + DRAFT_WAIT
        while (synchronized(gate) { unkept > 1 }) {
            if (System.nanoTime() > until) return
            delay(50)
        }
        try {
            synchronized(late) {
                vault.transact(now(), build)
                // The same key as the file has: deriving another one would hold the lock up.
                val bytes = vault.save(SaveOptions(allowUpgrade = true, renewKdfSeed = false), null)
                parts.copies.keepDraft(id, bytes, restored + listOfNotNull(aside?.first))
                aside = null
            }
        } catch (_: Exception) {
            // Refused, or no room: lost, and said so after the next unlock.
        } catch (_: OutOfMemoryError) {
        }
    }

    // The edit that was kept while the form stays open, and the call that asked for it. Guarded by [late].
    private var aside: Pair<Copy, Int>? = null

    /** Counts [keepAside] and [dropAside]; odd: the app is away. */
    @Volatile
    private var asides = 0

    /**
     * The edit goes into a second vault opened from the bytes of this one: the open database is
     * not touched, so nothing of an unsaved edit can reach the file.
     */
    @Synchronized
    override fun keepAside() {
        val build = runCatching { unfinished?.invoke() }.getOrNull() ?: return
        if (asides % 2 == 0) asides++ else asides += 2
        val asked = asides
        parts.scope.launch(Dispatchers.IO) {
            synchronized(late) {
                if (asked != asides || synchronized(gate) { closed }) return@synchronized
                try {
                    val options = SaveOptions(allowUpgrade = true, renewKdfSeed = false)
                    val material = vault.quickUnlockMaterial()
                    val bytes = try {
                        Vault.openWithQuickUnlock(vault.save(options, null), material, null).use { other ->
                            try {
                                other.transact(now(), build)
                                other.save(options, null)
                            } finally {
                                other.lock()
                            }
                        }
                    } finally {
                        material.fill(0)
                    }
                    aside = parts.copies.keepDraft(id, bytes, listOfNotNull(aside?.first)) to asked
                } catch (_: Exception) {
                    // No room, or the form changed under us: a lock still asks for the text.
                } catch (_: OutOfMemoryError) {
                }
            }
        }
    }

    @Synchronized
    override fun dropAside() {
        if (asides % 2 == 0) return
        val asked = ++asides
        parts.scope.launch(Dispatchers.IO) {
            synchronized(late) {
                // A later keepAside may have run first.
                aside?.takeIf { it.second < asked }?.let {
                    parts.copies.remove(id, it.first)
                    aside = null
                }
            }
        }
    }

    /** For a save that has its copy already: once locked, the vault is as good as wiped for it. */
    private fun <T> ifOpen(use: () -> T): T = synchronized(late) {
        if (synchronized(gate) { closed }) throw VaultException.Locked()
        use()
    }

    override val hasDraft: Boolean get() = parts.copies.drafts(id).isNotEmpty()

    override suspend fun restoreDraft(): Boolean = try {
        detached {
            holdingLock { kept ->
                val copies = parts.copies.drafts(id)
                // One that does not go in, such as under a password changed since, stays for itself.
                val made = copies.filter { copy ->
                    try {
                        if (vault.reconcileFile(copy.bytes(), now()).changed) published()
                        restored = restored + copy
                        true
                    } catch (_: Exception) {
                        false
                    }
                }
                if (made.isEmpty()) return@holdingLock false
                val with = vault.revision().toLong()
                val outcome = saveNow(kept)
                // A lock may have wiped the vault by now. The file has the edit, or a copy on this
                // device that is written later. Else the draft stays.
                val isKept = outcome is SaveOutcome.Saved || own?.let { it.revision >= with && !it.copy.inMemory } == true
                if (isKept) made.forEach { parts.copies.remove(id, it) }
                isKept && made.size == copies.size
            }
        }
    } catch (e: Exception) {
        if (e is kotlinx.coroutines.CancellationException) throw e
        false
    } catch (_: OutOfMemoryError) {
        false
    }

    override suspend fun dropDraft() = withContext(Dispatchers.IO) { parts.copies.dropDraft(id) }

    private fun enter() = synchronized(gate) {
        if (closed) throw VaultException.Locked()
        unkept++
    }

    private fun leave() = synchronized(gate) {
        unkept--
        if (closed && unkept == 0) vault.lock()
    }

    /** Holds the wiping back until [kept] is called or the block ends. */
    private inline fun <T> holdingLock(block: (kept: () -> Unit) -> T): T {
        enter()
        var held = true
        val release = { if (held) { held = false; leave() } }
        try {
            return block(release)
        } finally {
            release()
        }
    }

    private suspend fun <T> detached(block: suspend () -> T): T {
        parts.enforceLock()
        return parts.scope.async(Dispatchers.IO) { files.withLock { block() } }.await()
    }

    // Changing

    override suspend fun edit(build: (Vault) -> List<Command>): EditOutcome =
        change { vault.transact(now(), build) }

    override suspend fun undo(): EditOutcome = change { vault.undo(); Applied(null, false) }

    override suspend fun redo(): EditOutcome = change { vault.redo(); Applied(null, false) }

    private suspend fun change(work: () -> Applied): EditOutcome = detached {
        holdingLock { kept ->
            val before = vault.revision().toLong()
            val applied = try {
                work()
            } catch (refused: Throwable) {
                rolledBack(before)
                throw refused
            }
            if (applied.header) headerChanged = true
            published()
            EditOutcome(applied.createdId, saveNow(kept))
        }
    }

    /** Undoing moves the revision on; the content is what it was at [before]. */
    private fun rolledBack(before: Long) {
        val after = vault.revision().toLong()
        if (after == before) return
        if (savedRevision == before) savedRevision = after
        own?.let { if (it.revision == before) own = Own(it.copy, after) }
        published()
    }

    private fun published() {
        _revision.value = vault.revision().toLong()
    }

    override suspend fun save(): SaveOutcome = try {
        detached { holdingLock { kept -> saveNow(kept) } }
    } catch (e: VaultException) {
        SaveOutcome.Kept(e.failure())
    }

    /** The first save of a new database; the caller holds [files]. */
    suspend fun saveNew(): SaveOutcome = holdingLock { kept -> saveNow(kept) }

    override suspend fun refresh(): Boolean = try {
        detached {
            val file = readFile()
            when {
                sha256(file) == base -> {
                    // Something still waits, and the file can be read again: try now.
                    if (savedRevision != vault.revision().toLong()) holdingLock { kept -> saveNow(kept) }
                    false
                }
                isHalfWritten(file, parts.copies, id) -> {
                    savedRevision = null
                    _saveState.value = SaveState.Pending(Failure.DAMAGED)
                    false
                }
                else -> holdingLock { kept ->
                    val changed = mergeFile(file)
                    // Writes when the file lacks something, else only says that all is well.
                    saveNow(kept)
                    changed
                }
            }
        }
    } catch (e: Exception) {
        if (e is kotlinx.coroutines.CancellationException) throw e
        if (e.reason() == Failure.CONFLICT || e.reason() == Failure.UNUSUAL_COST) {
            // What we hold is nowhere in the file now, also when it had been saved.
            savedRevision = null
            _saveState.value = SaveState.Pending(e.reason())
        }
        false
    } catch (_: OutOfMemoryError) {
        false
    }

    override suspend fun merge(from: Uri): MergeReport = try {
        parts.enforceLock()
        val file = parts.documents.read(from)
        detached {
            holdingLock { kept ->
                parts.costs.check(id, file, asks = false)
                val report = vault.reconcileFile(file, now())
                if (report.changed) {
                    published()
                    saveNow(kept)
                }
                report
            }
        }
    } catch (e: Exception) {
        if (e is kotlinx.coroutines.CancellationException) throw e
        throw StorageException(e.reason())
    } catch (e: OutOfMemoryError) {
        throw StorageException(e.reason())
    }

    // Saving, all under [files]

    private suspend fun saveNow(kept: () -> Unit): SaveOutcome {
        if (savedRevision == vault.revision().toLong()) {
            _saveState.value = SaveState.Clean
            return SaveOutcome.Saved(merged = false)
        }
        _saveState.value = SaveState.Saving
        val outcome = try {
            SaveOutcome.Saved(writeUntilHeld(kept))
        } catch (e: Exception) {
            if (e is kotlinx.coroutines.CancellationException) throw e
            SaveOutcome.Kept(e.reason())
        } catch (e: OutOfMemoryError) {
            SaveOutcome.Kept(e.reason())
        }
        _saveState.value =
            if (outcome is SaveOutcome.Kept) SaveState.Pending(outcome.reason) else SaveState.Clean
        return outcome
    }

    /** Returns whether something from the file was merged in; throws when it is not saved. */
    private suspend fun writeUntilHeld(kept: () -> Unit): Boolean {
        var merged = false
        repeat(ATTEMPTS) { attempt ->
            val copy = if (attempt == 0) keepOwn() else ifOpen { keepOwn() }
            kept()
            val bytes = copy.bytes()
            val material = parts.quickUnlock.materialToKeep(id, vault)
            try {
                val file = readFile()
                val hash = sha256(file)
                if (hash == sha256(bytes)) {
                    base = hash
                    saved(material)
                    return merged
                }
                if (kdbxMajor(file) == 3 && !allowUpgrade) throw StorageException(Failure.UPGRADE_NEEDED)
                val broken = hash != base && isHalfWritten(file, parts.copies, id)
                if (hash != base && !broken) {
                    val isSaved = ifOpen {
                        merged = mergeFile(file) || merged
                        savedRevision == vault.revision().toLong()
                    }
                    if (isSaved) {
                        own = null
                        parts.copies.remove(id, copy)
                        dropAbsorbed()
                        refreshQuickUnlock(material = null)
                        return merged
                    }
                    return@repeat
                }
                // Only a version that is backed up may be written over.
                if (!broken && file.isNotEmpty()) parts.copies.backUp(id, file)
                copy.attempted = true
                try {
                    parts.documents.replace(database.uri, bytes, hash)
                } catch (_: ChangedMeanwhile) {
                    // Nothing was replaced. Merge what is there now, then try again.
                    return@repeat
                }
                base = sha256(bytes)
                saved(material)
                return merged
            } finally {
                material?.fill(0)
            }
        }
        // The file changed again and again while we merged.
        throw StorageException(Failure.CONFLICT)
    }

    /** The vault as it is now, encrypted, checked and in private storage. */
    private fun keepOwn(): Copy {
        parts.copies.flushMemory(id)
        val revision = vault.revision().toLong()
        own?.let { if (it.revision == revision) return it.copy }
        // Whether the user agreed to convert a KDBX 3.1 file is asked before the file is written.
        val bytes = vault.save(SaveOptions(allowUpgrade = true, renewKdfSeed = true), null)
        vault.verifySaved(bytes, null)
        val copy = parts.copies.keepUnsaved(id, bytes, base)
        own?.copy?.let {
            // The file may hold a part of the older copy; it is needed to recognise that.
            if (it.attempted) absorbed = absorbed + it else parts.copies.remove(id, it)
        }
        own = Own(copy, revision)
        return copy
    }

    private fun saved(material: ByteArray?) {
        val written = own ?: return
        // Locked meanwhile: there is no key left to forget.
        try {
            vault.fileWritten()
        } catch (_: VaultException) {
        }
        savedRevision = written.revision
        headerChanged = false
        own = null
        parts.copies.saved(id, written.copy)
        dropAbsorbed()
        refreshQuickUnlock(material)
    }

    private fun dropAbsorbed() {
        absorbed.forEach { parts.copies.remove(id, it) }
        absorbed = emptyList()
    }

    /** Every save draws a new KDF seed (D18), so the stored transformed key is refreshed. */
    private fun refreshQuickUnlock(material: ByteArray?) {
        if (material != null) parts.quickUnlock.keep(id, material, fullUnlockAt)
    }

    private suspend fun readFile(): ByteArray =
        if (base == EMPTY) parts.documents.read(database.uri) else parts.documents.readSettled(database.uri)

    /** Merges another version of this database into the vault, or throws CONFLICT or UNUSUAL_COST. */
    private fun mergeFile(file: ByteArray): Boolean {
        val report = try {
            parts.costs.check(id, file)
            vault.reconcileFile(file, now())
        } catch (e: VaultException) {
            throw if (e is VaultException.Locked) e else StorageException(Failure.CONFLICT)
        }
        base = sha256(file)
        published()
        // The file holds everything: ours is saved. Otherwise ours must still be written, also
        // when it had been saved before and the provider put another version in its place.
        savedRevision = if (!report.needsWriteBack && !headerChanged) report.revision.toLong() else null
        if (savedRevision != null) parts.copies.setCheckpoint(id, file)
        return report.changed
    }

    private companion object {
        const val ATTEMPTS = 4
        const val DRAFT_WAIT = 60_000_000_000L
        val EMPTY = sha256(ByteArray(0))
    }
}
