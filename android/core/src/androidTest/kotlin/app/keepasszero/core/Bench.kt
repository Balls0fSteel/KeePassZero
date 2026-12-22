package app.keepasszero.core

import android.app.Activity
import android.content.Context
import android.net.Uri
import androidx.test.platform.app.InstrumentationRegistry
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.Credentials
import app.keepasszero.ffi.EntryEdit
import app.keepasszero.ffi.SaveOptions
import app.keepasszero.ffi.SearchOptions
import app.keepasszero.ffi.Vault
import java.io.File
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.withTimeout

class EmptyActivity : Activity()
class OtherActivity : Activity()

/** The core's parts in a folder of their own; [Bench.restart] is a new process on the same data. */
internal class Bench(val folder: File = File(context.noBackupFilesDir, "test-${UUID.randomUUID()}")) {
    val settings = PrefsSettings(context).apply { update { Settings() } }
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    val documents = Documents(context, scope)
    val copies = CopyStore(File(folder, "copies")) { settings.current.value.backupCount }
        .also { it.exporter = documents::writeNew }
    val recents = RecentDatabases(context, File(folder, "recents.json"), documents, settings)
        .also { it.hasUnsaved = { database -> copies.unsaved(database.id).isNotEmpty() } }
    val quick = KeystoreQuickUnlock(context, settings, KeystoreKeys(askUser = false), AlwaysYes)
    val costs = CostApprovals(context, settings)
    val watch = LockWatch(context, settings)
    val sessions = SessionManager(documents, copies, recents, quick, costs, scope, watch) {}

    fun restart() = Bench(folder)

    suspend fun unlock(uri: Uri, password: String = PASSWORD, keyFile: Uri? = null): UnlockOutcome =
        sessions.unlock(recents.add(uri), UnlockInput(password.toByteArray(), keyFile))

    suspend fun open(uri: Uri, password: String = PASSWORD, keyFile: Uri? = null): Session =
        (unlock(uri, password, keyFile) as UnlockOutcome.Opened).session

    /** Stops as a killed process would: what runs is cut off where it waits next. */
    fun kill() = scope.coroutineContext[kotlinx.coroutines.Job]!!.cancel()

    companion object {
        const val PASSWORD = "demopass"
        val context: Context get() = InstrumentationRegistry.getInstrumentation().targetContext

        fun fixture(name: String) =
            InstrumentationRegistry.getInstrumentation().context.assets.open(name).use { it.readBytes() }

        val small get() = fixture("k40_aeskdf10_aes_pw.kdbx")

        fun vault(bytes: ByteArray, password: String = PASSWORD) =
            Vault.open(bytes, Credentials(password.toByteArray(), null), null)

        fun titles(vault: Vault) = vault.entries("", SearchOptions()).map { it.title }.toSet()
        fun titles(bytes: ByteArray, password: String = PASSWORD) = titles(vault(bytes, password))

        /** The same database after another app added an entry. */
        fun changedElsewhere(bytes: ByteArray, title: String): ByteArray = vault(bytes).run {
            add(title)
            save(SaveOptions(true, true), null)
        }
    }
}

internal object AlwaysYes : BiometricCheck {
    override fun isAvailable(context: Context) = true
    override suspend fun ask(activity: Activity, cipher: javax.crypto.Cipher, title: Int) = cipher
}

fun Vault.add(title: String): String {
    val id = apply(Command.AddEntry(info().rootGroupId), now()).createdId!!
    apply(Command.EditEntry(id, listOf(EntryEdit.SetField("Title", title, null))), now())
    return id
}

suspend fun Session.add(title: String): EditOutcome = edit { it.add(title); emptyList() }

suspend fun Session.settled(): SaveState = withTimeout(30_000) {
    save()
    while (saveState.value is SaveState.Saving) delay(20)
    saveState.value
}
