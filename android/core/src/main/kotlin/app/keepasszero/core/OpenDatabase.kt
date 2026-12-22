package app.keepasszero.core

import app.keepasszero.ffi.Vault
import app.keepasszero.ffi.VaultException

/** A database as opened from its file and the copies kept of it. */
internal class OpenedFile(
    val vault: Vault,
    /** Hash of the file version the vault builds on; null when the file is unusable. */
    val base: String?,
    /** The unsaved copy the vault was opened from, ready to be written as it is. */
    val own: Copy?,
    /** Copies the vault now holds: removed once a save is verified. */
    val absorbed: List<Copy>,
    val recovered: Boolean,
    /** A reason not to write without being asked. */
    val hold: Failure?,
    /** The vault's key, cipher or key derivation may differ from the file's. */
    val headerChanged: Boolean = own != null,
    /** The checkpoint holds something these credentials could not bring back. */
    val checkpointStays: Boolean = false,
)

/**
 * Opens [file] with [open] and brings in what the file lacks:
 * - an unsaved copy made from exactly this version replaces it;
 * - a half-written file is replaced by the newest unsaved copy, else by the checkpoint or the
 *   newest backup;
 * - any other unsaved copy is merged in, and so is the checkpoint, for a provider that went
 *   back to an older version;
 * - a copy these credentials do not open stays where it is, or is ignored if a checkpoint.
 *
 * [open] refuses an unusual key derivation cost; [allowCost] does so before a merge.
 */
internal class CopyOpener(
    private val file: ByteArray,
    private val copies: CopyStore,
    private val id: String,
    private val allowCost: (ByteArray) -> Unit,
    private val open: (ByteArray) -> Vault,
) {
    private val hash = sha256(file)
    private var wrongKey = false
    private val absorbed = mutableListOf<Copy>()
    private var merged = false

    /** Every vault opened on the way, to wipe the ones that are not used. */
    private val vaults = mutableListOf<Vault>()

    private fun opened(bytes: ByteArray): Vault {
        allowCost(bytes)
        return open(bytes).also { vaults += it }
    }

    fun run(): OpenedFile {
        var result: OpenedFile? = null
        try {
            return find().also { result = it }
        } finally {
            vaults.filter { it !== result?.vault }.forEach { it.lock() }
        }
    }

    /** Null when a copy is of no use: other credentials, or damaged. */
    private fun <T> tryCopy(copy: Copy, use: (ByteArray) -> T): T? = try {
        use(copy.bytes())
    } catch (e: VaultException) {
        if (e is VaultException.Cancelled || e is VaultException.Locked) throw e
        wrongKey = wrongKey || e is VaultException.WrongKey
        null
    } catch (_: java.io.IOException) {
        null
    }

    private fun firstOf(list: List<Copy>): Pair<Copy, Vault>? {
        for (copy in list) tryCopy(copy, ::opened)?.let { return copy to it }
        return null
    }

    /** Null when the copy could not be merged, else whether it held something new. */
    private fun merge(vault: Vault, copy: Copy): Boolean? = tryCopy(copy) { bytes ->
        allowCost(bytes)
        vault.reconcileFile(bytes, now()).changed
    }

    private fun find(): OpenedFile {
        val waiting = copies.unsaved(id).toMutableList()
        // The last write did arrive, only its proof was missing.
        waiting.filter { sha256(it.bytes()) == hash }.forEach {
            copies.saved(id, it)
            waiting -= it
        }
        val checkpoint = copies.checkpoint(id)
        if (isHalfWritten(file, copies, id)) return fromCopies(waiting, checkpoint)

        val direct = firstOf(waiting.filter { it.base == hash })
        if (direct != null) {
            val (own, vault) = direct
            mergeWaiting(vault, waiting - own, fileHasAll = false)
            mergeCheckpoint(vault, checkpoint, own.base)
            return OpenedFile(vault, hash, own, absorbed, recovered = true, hold = null)
        }
        val vault = try {
            opened(file)
        } catch (e: VaultException) {
            if (e is VaultException.Cancelled) throw e
            return withOtherCredentials(e, waiting, checkpoint)
        }
        // An exact version from before the checkpoint: take the checkpoint whole, with its
        // key derivation settings, which a merge would not bring back.
        val wentBack = isEarlierVersion(checkpoint)
        val whole = if (wentBack && checkpoint != null) newerThan(checkpoint) else null
        val base = whole ?: vault
        if (whole != null) merged = true
        val unopened = whole == null && mergeCheckpoint(base, checkpoint, null) == null
        mergeWaiting(base, waiting, fileHasAll = !merged)
        return OpenedFile(
            base, hash, null, absorbed, merged, null,
            headerChanged = whole != null, checkpointStays = wentBack && unopened,
        )
    }

    private fun isEarlierVersion(checkpoint: Copy?) =
        checkpoint != null && sha256(checkpoint.bytes()) != hash &&
            copies.backups(id).any { it.file.length() == file.size.toLong() && sha256(it.bytes()) == hash }

    /** The checkpoint, opened, once merging has shown that it is the same database. */
    private fun newerThan(checkpoint: Copy): Vault? {
        val vault = tryCopy(checkpoint, ::opened) ?: return null
        return try {
            vault.apply { reconcileFile(file, now()) }
        } catch (_: VaultException) {
            null
        }
    }

    /** Whether it held something new; null when it could not be merged. */
    private fun mergeCheckpoint(vault: Vault, checkpoint: Copy?, base: String?): Boolean? {
        val own = checkpoint?.let { sha256(it.bytes()) } ?: return null
        if (own == hash || own == base) return false
        return merge(vault, checkpoint)?.also { merged = merged || it }
    }

    private fun mergeWaiting(vault: Vault, waiting: List<Copy>, fileHasAll: Boolean) {
        for (copy in waiting.asReversed()) {
            val changed = merge(vault, copy) ?: continue
            merged = merged || changed
            // The file has it all already.
            if (fileHasAll && !merged) copies.remove(id, copy) else absorbed += copy
        }
    }

    /** The file is empty or cut short: the best copy there is takes its place. */
    private fun fromCopies(waiting: List<Copy>, checkpoint: Copy?): OpenedFile {
        val own = firstOf(waiting)
        // Without an unsaved copy nothing says that the broken write was ours. It is not
        // repaired unasked: an empty file can also be a sync that is not finished.
        val vault = own?.second
            ?: firstOf(listOfNotNull(checkpoint) + copies.backups(id).take(3))?.second
            ?: throw when {
                wrongKey -> VaultException.WrongKey()
                file.isEmpty() -> VaultException.NotKdbx()
                else -> VaultException.Damaged()
            }
        mergeWaiting(vault, waiting.filter { it !== own?.first }, fileHasAll = false)
        if (own != null) mergeCheckpoint(vault, checkpoint, own.first.base)
        val hold = if (own == null) Failure.DAMAGED else null
        return OpenedFile(vault, null, own?.first, absorbed, recovered = true, hold = hold, headerChanged = true)
    }

    /**
     * The file does not open. The credentials may be those of changes it never received, or
     * lost again: then the copy opens, but is not written over a file nobody could merge. A
     * checkpoint counts only when the file is one of its earlier versions; otherwise the
     * credentials were changed elsewhere and the old ones must not open anything.
     */
    private fun withOtherCredentials(why: VaultException, waiting: List<Copy>, checkpoint: Copy?): OpenedFile {
        val own = firstOf(waiting)
        val lost = checkpoint?.takeIf { own == null && why is VaultException.WrongKey && isEarlierVersion(it) }
        val vault = own?.second ?: lost?.let { tryCopy(it, ::opened) } ?: throw why
        mergeWaiting(vault, waiting.filter { it !== own?.first }, fileHasAll = false)
        return OpenedFile(
            vault, own?.first?.base, own?.first, absorbed, recovered = true, hold = Failure.CONFLICT, headerChanged = true,
        )
    }
}

internal fun isHalfWritten(current: ByteArray, copies: CopyStore, id: String): Boolean {
    if (current.isEmpty()) return true
    val unsaved = copies.unsaved(id).map { it.bytes() }
    val kept = (listOfNotNull(copies.checkpoint(id)) + copies.backups(id).take(2)).map { it.bytes() }
    val old = kept + unsaved
    if (old.any { isHalfWritten(current, null, it) }) return true
    return unsaved.any { new -> isHalfWritten(current, new, null) || old.any { isHalfWritten(current, new, it) } }
}
