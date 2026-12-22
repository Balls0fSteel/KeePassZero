package app.keepasszero.core

import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntryEdit
import app.keepasszero.ffi.SearchOptions
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The phone's part in `tools/android-relay.py`: opens the file other apps edited, checks what
 * must be in it, edits it and saves. Its private storage stays between rounds, as on a phone.
 */
@RunWith(AndroidJUnit4::class)
class RelayTest {
    @Test
    fun takeTurn() = runBlocking {
        val arguments = InstrumentationRegistry.getArguments()
        val round = arguments.getString("relay")
        assumeTrue("only for the relay", round != null)
        val file = File(Bench.context.filesDir, "relay.kdbx")
        val session = Bench(File(Bench.context.noBackupFilesDir, "relay")).open(Uri.fromFile(file))
        val expected = arguments.getString("expected").orEmpty().split(',').filter { it.isNotEmpty() }
        val found = session.read { Bench.titles(it) }
        assertTrue("missing: ${expected - found}", found.containsAll(expected))
        val outcome = session.edit { vault ->
            val shared = vault.entries("", SearchOptions()).single { it.title == "Shared" }.id
            listOf(
                Command.EditEntry(shared, listOf(EntryEdit.SetField("Android$round", "from the phone $round", false))),
                Command.EditEntry(
                    vault.add("Android-$round"),
                    listOf(
                        EntryEdit.SetField("Password", "árvíztűrő $round", true),
                        EntryEdit.SetAttachment("note.txt", "attached $round".toByteArray(), false),
                    ),
                ),
            )
        }
        assertTrue(outcome.save is SaveOutcome.Saved)
        assertEquals(SaveState.Clean, session.saveState.value)
    }
}
