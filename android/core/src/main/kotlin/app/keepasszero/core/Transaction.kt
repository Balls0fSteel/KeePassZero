package app.keepasszero.core

import app.keepasszero.ffi.ApplyResult
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.ImportFile
import app.keepasszero.ffi.KdfSettings
import app.keepasszero.ffi.UniffiWithHandle
import app.keepasszero.ffi.Vault
import app.keepasszero.ffi.VaultException

/** Commands that change the file's outside. They cannot be undone and end the undo history. */
internal fun Command.changesHeader() = this is Command.SetKdf || this is Command.SetCipher ||
    this is Command.SetCompression || this is Command.ChangeCredentials

/**
 * An order in which a refused header command can be taken back: a new key derivation can be
 * set back, credentials cannot, and the other two are never refused.
 */
internal fun headerOrder(commands: List<Command>): List<Command> = commands.sortedBy {
    when (it) {
        is Command.SetKdf -> 0
        is Command.ChangeCredentials -> 1
        else -> 2
    }
}

/** The same open database, noting what an edit's lambda applies itself. */
private class RecordingVault(vault: Vault) : Vault(UniffiWithHandle, vault.uniffiCloneHandle()) {
    var createdId: String? = null
    var steps = 0

    override fun apply(command: Command, nowUnix: Long): ApplyResult {
        // Not undoable, so it could not be rolled back here.
        if (command.changesHeader()) throw VaultException.InvalidArgument()
        val result = super.apply(command, nowUnix)
        steps++
        result.createdId?.let { createdId = it }
        return result
    }

    override fun importEntries(
        file: ImportFile, parentId: String?, groupName: String, skipExisting: Boolean, nowUnix: Long,
    ): ApplyResult {
        val result = super.importEntries(file, parentId, groupName, skipExisting, nowUnix)
        // Without a new group nothing was new: no change and no undo step.
        result.createdId?.let {
            steps++
            createdId = it
        }
        return result
    }
}

/** What a transaction did: the last created id, and whether the file's outside changed. */
internal class Applied(val createdId: String?, val header: Boolean)

/**
 * Runs [build] and applies the commands it returns, all or nothing, as one step to undo: a
 * new entry is made and filled in by two commands. The core keeps 50 undo
 * steps, so of a longer edit that is refused the earliest steps may stay.
 */
internal fun Vault.transact(now: Long, build: (Vault) -> List<Command>): Applied = RecordingVault(this).use { work ->
    var oldKdf: KdfSettings? = null
    try {
        val commands = build(work)
        val header = commands.count { it.changesHeader() }
        if (header == 0) {
            commands.forEach { work.apply(it, now) }
            if (work.steps > 1) joinUndo(work.steps.toUInt())
        } else {
            val mixed = header != commands.size || work.steps > 0
            if (mixed || commands.count { it is Command.ChangeCredentials } > 1) throw VaultException.InvalidArgument()
            for (command in headerOrder(commands)) {
                val kdf = if (command is Command.SetKdf && oldKdf == null) info().kdf else null
                apply(command, now)
                if (kdf != null) oldKdf = kdf
            }
        }
        Applied(work.createdId, header > 0)
    } catch (refused: Throwable) {
        repeat(work.steps) { if (undoState().canUndo) undo() }
        oldKdf?.let { apply(Command.SetKdf(it), now) }
        throw refused
    }
}
