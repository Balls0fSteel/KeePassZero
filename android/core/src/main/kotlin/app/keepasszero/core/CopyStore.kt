package app.keepasszero.core

import android.system.Os
import java.io.File
import java.util.UUID

/**
 * An encrypted copy of a database in private storage. [base] is the hash of the file version
 * an unsaved copy was made from. [memory] holds the bytes when storage could not take them.
 */
internal class Copy(
    val file: File,
    val time: Long,
    val kind: Kind,
    val base: String?,
    private val memory: ByteArray? = null,
) {
    enum class Kind { BACKUP, UNSAVED, CHECKPOINT, DRAFT }

    val unsaved get() = kind == Kind.UNSAVED

    /** The provider's file may hold a part of this copy: a write with it has begun. */
    var attempted = false
    val inMemory get() = memory != null
    fun bytes(): ByteArray = memory ?: file.readBytes()
}

/**
 * Earlier versions and unsaved changes of each database (`<root>/<id>/`), encrypted as they
 * are. Nothing secret is in the names: a time, and hashes of encrypted bytes.
 * `draft-<time>.kdbx` is a change that a lock cut off. There are more of them only while an
 * earlier one could not be made.
 * `backup-<time>.kdbx` rotate; `unsaved-<time>-<base>-<random>.kdbx` never do;
 * `checkpoint-<time>-<random>.kdbx` is the last version saved or wholly read, so that a
 * provider that later goes back to an older one is noticed.
 */
internal class CopyStore(private val root: File, private val keep: () -> Int) : Backups {
    private val memory = mutableMapOf<String, List<Copy>>()

    private fun dir(id: String) = File(root, id)

    private fun files(id: String): List<Copy> = dir(id).listFiles().orEmpty().mapNotNull { file ->
        val parts = file.name.removeSuffix(SUFFIX).split('-')
        if (!file.name.endsWith(SUFFIX)) return@mapNotNull null
        val time = parts.getOrNull(1)?.toLongOrNull() ?: return@mapNotNull null
        when (parts[0]) {
            BACKUP -> Copy(file, time, Copy.Kind.BACKUP, null)
            CHECKPOINT -> Copy(file, time, Copy.Kind.CHECKPOINT, null)
            DRAFT -> Copy(file, time, Copy.Kind.DRAFT, null)
            // Whether an earlier process began to write it is not known.
            UNSAVED -> Copy(file, time, Copy.Kind.UNSAVED, parts.getOrNull(2)).apply { attempted = true }
            else -> null
        }
    }.sortedByDescending { it.time }

    @Synchronized
    fun backups(id: String) = files(id).filter { it.kind == Copy.Kind.BACKUP }

    /** Newest first. */
    @Synchronized
    fun unsaved(id: String) =
        (memory[id].orEmpty() + files(id).filter { it.unsaved }).sortedByDescending { it.time }

    /** Later than every copy there is, also when the clock was set back. */
    private fun nextTime(id: String): Long {
        val newest = (files(id) + memory[id].orEmpty()).maxOfOrNull { it.time } ?: 0
        return maxOf(System.currentTimeMillis(), newest + 1)
    }

    /** Keeps [bytes] until a save is verified. When storage refuses, memory holds them. */
    @Synchronized
    fun keepUnsaved(id: String, bytes: ByteArray, base: String?): Copy {
        dir(id).listFiles { file -> file.name.endsWith(PART) }?.forEach { it.delete() }
        val time = nextTime(id)
        val name = "$UNSAVED-$time-${base ?: "none"}-${UUID.randomUUID().toString().take(8)}$SUFFIX"
        val file = File(dir(id), name)
        return try {
            writeDurably(file, bytes)
            Copy(file, time, Copy.Kind.UNSAVED, base)
        } catch (_: Exception) {
            Copy(file, time, Copy.Kind.UNSAVED, base, bytes).also { memory[id] = memory[id].orEmpty() + it }
        }
    }

    /** Writes copies to storage that only memory holds, once there is room again. */
    @Synchronized
    fun flushMemory(id: String) {
        for (copy in memory[id].orEmpty()) {
            try {
                writeDurably(copy.file, copy.bytes())
            } catch (_: Exception) {
                return
            }
            memory[id] = memory[id].orEmpty() - copy
        }
    }

    @Synchronized
    fun remove(id: String, copy: Copy) {
        memory[id] = memory[id].orEmpty().filter { it.file != copy.file }
        copy.file.delete()
    }

    @Synchronized
    fun checkpoint(id: String): Copy? = files(id).firstOrNull { it.kind == Copy.Kind.CHECKPOINT }

    /**
     * The file holds all of [bytes] now. The older checkpoint goes only when the new one is on
     * disk; without space the older one stays, which can only bring back what it holds.
     */
    @Synchronized
    fun setCheckpoint(id: String, bytes: ByteArray) {
        val older = files(id).filter { it.kind == Copy.Kind.CHECKPOINT }
        val same = older.firstOrNull { runCatching { it.bytes().contentEquals(bytes) }.getOrDefault(false) }
        if (same == null) {
            val random = UUID.randomUUID().toString().take(8)
            val file = File(dir(id), "$CHECKPOINT-${nextTime(id)}-$random$SUFFIX")
            if (runCatching { writeDurably(file, bytes) }.isFailure) return
        }
        older.filter { it !== same }.forEach { it.file.delete() }
    }

    @Synchronized
    fun removeCheckpoint(id: String) =
        files(id).filter { it.kind == Copy.Kind.CHECKPOINT }.forEach { it.file.delete() }

    @Synchronized
    /** Oldest first. */
    fun drafts(id: String): List<Copy> = files(id).filter { it.kind == Copy.Kind.DRAFT }.reversed()

    /** Throws when storage refuses. The drafts [within] this one go when it is on disk. */
    @Synchronized
    fun keepDraft(id: String, bytes: ByteArray, within: List<Copy>): Copy {
        val time = nextTime(id)
        val file = File(dir(id), "$DRAFT-$time$SUFFIX")
        writeDurably(file, bytes)
        within.forEach { it.file.delete() }
        return Copy(file, time, Copy.Kind.DRAFT, null)
    }

    @Synchronized
    fun dropDraft(id: String) = files(id).filter { it.kind == Copy.Kind.DRAFT }.forEach { it.file.delete() }

    /** Throws when the copy could not be made: the caller must not touch the original then. */
    @Synchronized
    fun backUp(id: String, bytes: ByteArray) {
        if (keep() <= 0 || isNewestBackup(id, bytes)) return
        val file = File(dir(id), "$BACKUP-${nextTime(id)}$SUFFIX")
        writeDurably(file, bytes)
        rotate(id)
    }

    /** The provider holds exactly [copy] now: it becomes the checkpoint and the newest backup. */
    @Synchronized
    fun saved(id: String, copy: Copy) {
        val bytes = copy.bytes()
        setCheckpoint(id, bytes)
        if (keep() <= 0 || copy.inMemory || isNewestBackup(id, bytes)) {
            if (copy.inMemory) runCatching { backUp(id, bytes) }
            remove(id, copy)
            return
        }
        val target = File(dir(id), "$BACKUP-${nextTime(id)}$SUFFIX")
        runCatching { Os.rename(copy.file.path, target.path) }
        syncDirectory(dir(id))
        rotate(id)
    }

    private fun isNewestBackup(id: String, bytes: ByteArray): Boolean {
        val newest = backups(id).firstOrNull() ?: return false
        return newest.file.length() == bytes.size.toLong() &&
            runCatching { newest.bytes().contentEquals(bytes) }.getOrDefault(false)
    }

    private fun rotate(id: String) = backups(id).drop(keep().coerceAtLeast(1)).forEach { it.file.delete() }

    // Backups, for the screens

    override suspend fun list(databaseId: String): List<Backup> = onIo {
        (unsaved(databaseId) + backups(databaseId)).map {
            Backup(it.file.name, it.time, if (it.inMemory) it.bytes().size.toLong() else it.file.length(), it.unsaved)
        }
    }

    override suspend fun read(databaseId: String, backup: Backup): ByteArray = onIo {
        val copy = (unsaved(databaseId) + backups(databaseId)).firstOrNull { it.file.name == backup.id }
            ?: throw StorageException(Failure.FILE_MISSING)
        copy.bytes()
    }

    /** Set by [Core]: writes to a file the user picked and checks it. */
    lateinit var exporter: suspend (android.net.Uri, ByteArray) -> Unit

    override suspend fun export(databaseId: String, backup: Backup, to: android.net.Uri) =
        exporter(to, read(databaseId, backup))

    private companion object {
        const val SUFFIX = ".kdbx"
        const val BACKUP = "backup"
        const val UNSAVED = "unsaved"
        const val CHECKPOINT = "checkpoint"
        const val DRAFT = "draft"
    }
}
