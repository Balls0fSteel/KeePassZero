package app.vaultbadger.core

import app.vaultbadger.ffi.SearchOptions
import android.net.Uri
import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import app.vaultbadger.core.Bench.Companion.changedElsewhere
import app.vaultbadger.core.Bench.Companion.fixture
import app.vaultbadger.core.Bench.Companion.small
import app.vaultbadger.core.Bench.Companion.titles
import app.vaultbadger.ffi.Command
import app.vaultbadger.ffi.Credentials
import app.vaultbadger.ffi.EntryEdit
import app.vaultbadger.ffi.SaveOptions
import app.vaultbadger.ffi.VaultException
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import org.junit.runner.RunWith

/** Saving through providers that behave and that do not. */
@RunWith(AndroidJUnit4::class)
class SaveTest {
    private val bench = Bench()
    // Its own name: work an earlier test left running must not reach this one's file.
    private val file = MisbehavingProvider.put("db-${System.nanoTime()}.kdbx", small)

    @After
    fun clean() {
        bench.folder.deleteRecursively()
        bench.costs.forgetAll()
        MisbehavingProvider.files.clear()
    }

    private val saved = SaveOutcome.Saved(merged = false)
    private fun kept(reason: Failure) = SaveOutcome.Kept(reason)
    private suspend fun id() = bench.recents.add(file.uri).id
    private suspend fun waiting() = bench.copies.unsaved(id())

    @Test
    fun localFileRoundTrip() = runBlocking {
        val local = File(Bench.context.cacheDir, "local.kdbx").apply { writeBytes(small) }
        val session = bench.open(Uri.fromFile(local))
        assertEquals(saved, session.add("New").save)
        assertEquals(SaveState.Clean, session.saveState.value)
        assertTrue("New" in titles(local.readBytes()))
        assertTrue(titles(small).all { it in titles(local.readBytes()) })
        assertEquals("local.kdbx", session.database.name)
        local.delete()
        Unit
    }

    @Test
    fun providerRoundTrip() = runBlocking {
        val session = bench.open(file.uri)
        assertEquals(saved, session.add("One").save)
        assertEquals(saved, session.add("Two").save)
        assertTrue(titles(file.bytes).containsAll(listOf("One", "Two")))
        assertTrue(file.refreshes > 0)
        assertTrue(waiting().isEmpty())
        assertEquals(file.name, session.database.name)
    }

    /** Until the copy is there; the lock does not wait for it. */
    private suspend fun waitForDraft() = withTimeout(10_000) { while (drafts() == 0) delay(20) }

    private suspend fun drafts() = bench.copies.drafts(id()).size

    /** The app goes to the background with a form open: the process may end without a lock. */
    @Test
    fun anEditIsKeptAsideWithoutTouchingTheDatabase() = runBlocking {
        val session = bench.open(file.uri)
        val before = file.bytes
        val revision = session.revision.value
        session.unfinished = { { vault -> vault.add("Draft"); emptyList() } }
        session.keepAside()
        waitForDraft()
        assertFalse("Draft" in session.read { titles(it) })
        assertEquals(revision, session.revision.value)
        assertTrue(before.contentEquals(file.bytes))

        // Back at the form: the copy goes.
        session.dropAside()
        withTimeout(10_000) { while (drafts() != 0) delay(20) }

        // A lock that follows keeps the edit once, not twice.
        session.keepAside()
        waitForDraft()
        val aside = bench.copies.drafts(id()).single().file
        bench.sessions.lock()
        withTimeout(10_000) { while (aside.exists()) delay(20) }
        assertEquals(1, drafts())
        val again = bench.restart().open(file.uri)
        assertTrue(again.restoreDraft())
        assertEquals(1, again.read { vault -> vault.entries("", SearchOptions()).count { it.title == "Draft" } })
    }

    /** Any app can send a file: only the newest that was never unlocked is listed. */
    @Test
    fun filesNeverUnlockedDoNotPileUp() = runBlocking {
        val opened = bench.open(file.uri).database.id
        val first = MisbehavingProvider.put("first-${System.nanoTime()}.kdbx", small)
        val second = MisbehavingProvider.put("second-${System.nanoTime()}.kdbx", small)
        bench.recents.add(first.uri)
        val last = bench.recents.add(second.uri).id
        assertEquals(setOf(opened, last), bench.recents.items.value.map { it.id }.toSet())
    }

    @Test
    fun anEditALockCutOffWaitsApartFromTheFile() = runBlocking {
        val session = bench.open(file.uri)
        val before = file.bytes
        session.unfinished = { { vault -> vault.add("Draft"); emptyList() } }
        bench.sessions.lock()
        waitForDraft()
        assertTrue(runCatching { session.read { it.info() } }.isFailure)
        assertTrue(before.contentEquals(file.bytes))
        assertTrue(waiting().isEmpty())
        assertTrue(bench.copies.list(id()).none { "draft" in it.id })

        // Also when the file was changed elsewhere meanwhile, and after a restart.
        file.bytes = changedElsewhere(file.bytes, "Theirs")
        val later = bench.restart()
        val again = later.open(file.uri)
        assertTrue(again.hasDraft)
        assertFalse("Draft" in again.read { titles(it) })
        assertTrue(again.restoreDraft())
        assertFalse(again.hasDraft)
        assertTrue(titles(file.bytes).containsAll(listOf("Draft", "Theirs")))
    }

    @Test
    fun aDraftStaysUntilItIsKeptOrDropped() = runBlocking {
        val session = bench.open(file.uri)
        session.unfinished = { { vault -> vault.add("Draft"); emptyList() } }
        bench.sessions.lock()
        waitForDraft()
        bench.open(file.uri)
        bench.sessions.lock()
        val again = bench.open(file.uri)
        assertTrue(again.hasDraft)
        again.dropDraft()
        assertFalse(again.hasDraft)
        assertFalse("Draft" in titles(file.bytes))
        // Nothing to keep, nothing kept.
        again.unfinished = { null }
        bench.sessions.lock()
        delay(300)
        assertFalse(bench.open(file.uri).hasDraft)
    }

    /** A session with an edit that a lock cut off. */
    private suspend fun withDraft(): Session {
        bench.open(file.uri).unfinished = { { vault -> vault.add("Draft"); emptyList() } }
        bench.sessions.lock()
        waitForDraft()
        return bench.open(file.uri)
    }

    @Test
    fun aDraftThatALockSavesIsNotOfferedAgain() = runBlocking {
        val session = withDraft()
        file.onWrite = { file.onWrite = null; bench.sessions.lock() }
        assertTrue(session.restoreDraft())
        assertTrue("Draft" in titles(file.bytes))
        assertFalse(bench.open(file.uri).hasDraft)
    }

    /** The save goes on with its copy; the edit is in the draft only, and there for the next unlock. */
    @Test
    fun aDraftDoesNotWaitForASlowSaveNorGetIntoIt() = runBlocking {
        val session = bench.open(file.uri)
        session.unfinished = { { vault -> vault.add("Draft"); emptyList() } }
        file.slow = 4_000
        val save = async(Dispatchers.IO) { session.add("Saved") }
        withTimeout(5_000) { while (waiting().isEmpty()) delay(20) }
        // Merged by the save when it was still open, refused to it now.
        file.bytes = changedElsewhere(file.bytes, "Theirs")
        bench.sessions.lock()
        waitForDraft()
        assertTrue(save.isActive)
        file.slow = 0
        save.await()
        assertFalse("Draft" in titles(file.bytes))
        val again = bench.open(file.uri)
        again.settled()
        assertTrue(again.restoreDraft())
        assertTrue(titles(file.bytes).containsAll(listOf("Saved", "Theirs", "Draft")))
    }

    @Test
    fun aDraftGoesOnlyWhenACopyOnTheDeviceHasIt() = runBlocking {
        val session = withDraft()
        file.offline = true
        assertTrue(session.restoreDraft())
        assertFalse(session.hasDraft)
        assertEquals(1, waiting().size)
        file.offline = false
        assertEquals(saved, session.save())
        assertTrue("Draft" in titles(file.bytes))
    }

    /** The first edit was not made yet, so the second does not have it. */
    @Test
    fun aDraftNotMadeYetOutlivesTheNextOne() = runBlocking {
        val session = withDraft()
        session.unfinished = { { vault -> vault.add("Second"); emptyList() } }
        bench.sessions.lock()
        withTimeout(5_000) { while (drafts() < 2) delay(20) }
        val again = bench.open(file.uri)
        assertTrue(again.restoreDraft())
        assertFalse(again.hasDraft)
        assertTrue(titles(file.bytes).containsAll(listOf("Draft", "Second")))
    }

    /** Once made, it is in the next one as well: only that is offered. */
    @Test
    fun aDraftThatWasMadeIsPartOfTheNextOne() = runBlocking {
        val session = withDraft()
        file.offline = true
        // Made, but there is no room for a copy: it stays a draft as well.
        val dir = File(bench.folder, "copies/${id()}")
        assertTrue(dir.setWritable(false))
        try {
            assertFalse(session.restoreDraft())
        } finally {
            dir.setWritable(true)
        }
        val first = bench.copies.drafts(id()).single().file
        session.unfinished = { { vault -> vault.add("Second"); emptyList() } }
        bench.sessions.lock()
        withTimeout(10_000) { while (first.exists()) delay(20) }
        assertEquals(1, drafts())
        file.offline = false
        val again = bench.open(file.uri)
        assertTrue(again.restoreDraft())
        assertTrue(titles(file.bytes).containsAll(listOf("Draft", "Second")))
    }

    // Providers that behave badly

    @Test
    fun truncatingModeRefused() = runBlocking {
        file.refuseModes = setOf("wt")
        val session = bench.open(file.uri)
        assertEquals(saved, session.add("New").save)
        assertEquals(listOf("wt", "rwt"), file.modes)
        file.refuseModes = setOf("wt", "rwt")
        // Shorter than before: the old tail must be cut off by us.
        file.bytes = file.bytes.copyOf()
        val id = session.read { v -> v.entries("", app.vaultbadger.ffi.SearchOptions()).first { it.title == "New" }.id }
        assertEquals(saved, session.edit { listOf(Command.DeleteEntry(id), Command.EmptyRecycleBin) }.save)
        assertEquals("rw", file.modes.last())
        titles(file.bytes)
        Unit
    }

    @Test
    fun modeAcceptedButNotTruncated() = runBlocking {
        val session = bench.open(file.uri)
        session.edit { v -> v.add("Big").let { listOf(Command.EditEntry(it, listOf(EntryEdit.SetAttachment("a", ByteArray(50_000) { i -> (i * 31 + i / 7).toByte() }, false)))) } }
        val size = file.bytes.size
        file.truncates = false
        val entry = session.read { v -> v.entries("", app.vaultbadger.ffi.SearchOptions()).first { it.title == "Big" }.id }
        assertEquals(saved, session.edit { listOf(Command.DeleteEntry(entry), Command.EmptyRecycleBin) }.save)
        assertTrue(file.bytes.size < size)
        assertFalse("Big" in titles(file.bytes))
    }

    @Test
    fun pipeThatDoesNotTruncateIsNoticed() = runBlocking {
        val session = bench.open(file.uri)
        session.edit { v -> v.add("Big").let { listOf(Command.EditEntry(it, listOf(EntryEdit.SetAttachment("a", ByteArray(50_000) { i -> (i * 31 + i / 7).toByte() }, false)))) } }
        file.pipe = true
        file.truncates = false
        val entry = session.read { v -> v.entries("", app.vaultbadger.ffi.SearchOptions()).first { it.title == "Big" }.id }
        val outcome = session.edit { listOf(Command.DeleteEntry(entry), Command.EmptyRecycleBin) }.save
        assertEquals(kept(Failure.WRITE_NOT_KEPT), outcome)
        assertEquals(1, waiting().size)
        file.truncates = true
        assertEquals(saved, session.save())
        assertFalse("Big" in titles(file.bytes))
        assertTrue(waiting().isEmpty())
    }

    @Test
    fun pipe() = runBlocking {
        file.pipe = true
        val session = bench.open(file.uri)
        assertEquals(saved, session.add("New").save)
        assertTrue("New" in titles(file.bytes))
    }

    @Test
    fun droppedWriteIsNoticedAndKept() = runBlocking {
        for (pipe in listOf(false, true)) {
            file.pipe = pipe
            file.dropWrites = true
            val session = bench.open(file.uri)
            assertEquals(kept(Failure.WRITE_NOT_KEPT), session.add("New $pipe").save)
            assertEquals(SaveState.Pending(Failure.WRITE_NOT_KEPT), session.saveState.value)
            assertEquals(1, waiting().size)
            assertTrue("New $pipe" in session.read { titles(it) })
            file.dropWrites = false
            assertEquals(saved, session.save())
            assertTrue("New $pipe" in titles(file.bytes))
            assertTrue(waiting().isEmpty())
        }
    }

    @Test
    fun staleReadAfterWriteBecomesRight() = runBlocking {
        val session = bench.open(file.uri)
        file.onWrite = { file.staleReads = 3 }
        assertEquals(saved, session.add("New").save)
        assertEquals(1, file.writes)
        assertTrue(waiting().isEmpty())
    }

    @Test
    fun staleForLongThenRight() = runBlocking {
        val session = bench.open(file.uri)
        file.onWrite = { file.staleReads = 100 }
        assertEquals(kept(Failure.WRITE_NOT_KEPT), session.add("New").save)
        file.staleReads = 0
        assertEquals(saved, session.save())
        // It had arrived: not written again.
        assertEquals(1, file.writes)
        assertTrue(waiting().isEmpty())
    }

    @Test
    fun writeCutShortIsRecoveredAtTheNextUnlock() = runBlocking {
        for (cut in listOf(0, 7, 200, 900)) {
            val now = bench.restart()
            val session = now.open(file.uri)
            file.cutAt = cut
            assertEquals(kept(Failure.WRITE_NOT_KEPT), session.add("Cut $cut").save)
            assertEquals(cut, file.bytes.size)
            now.sessions.lock()
            file.cutAt = null

            val later = now.restart()
            val outcome = later.unlock(file.uri) as UnlockOutcome.Opened
            assertTrue(outcome.recovered)
            assertTrue("Cut $cut" in outcome.session.read { titles(it) })
            assertEquals(SaveState.Clean, outcome.session.settled())
            assertTrue("Cut $cut" in titles(file.bytes))
            assertTrue(later.copies.unsaved(id()).isEmpty())
            later.sessions.lock()
        }
    }

    @Test
    fun writeCutShortIsRepairedInTheSameSession() = runBlocking {
        val session = bench.open(file.uri)
        file.cutAt = 300
        session.add("One")
        file.cutAt = 500
        session.add("Two")
        file.cutAt = null
        assertEquals(saved, session.add("Three").save)
        assertTrue(titles(file.bytes).containsAll(listOf("One", "Two", "Three")))
        assertTrue(waiting().isEmpty())
    }

    @Test
    fun emptyFileOpensFromTheBackupAndIsNotWrittenUnasked() = runBlocking {
        bench.open(file.uri).add("Kept")
        bench.sessions.lock()
        file.bytes = ByteArray(0)
        val writes = file.writes
        val outcome = bench.restart().unlock(file.uri) as UnlockOutcome.Opened
        assertTrue(outcome.recovered)
        assertTrue("Kept" in outcome.session.read { titles(it) })
        assertEquals(SaveState.Pending(Failure.DAMAGED), outcome.session.saveState.value)
        delay(500)
        assertEquals(writes, file.writes)
        assertEquals(saved, outcome.session.save())
        assertTrue("Kept" in titles(file.bytes))
    }

    @Test
    fun emptyForAMomentIsWaitedFor() = runBlocking {
        val whole = file.bytes
        file.bytes = ByteArray(0)
        var reads = 0
        file.onRead = { if (++reads == 2) file.bytes = whole }
        val outcome = bench.unlock(file.uri) as UnlockOutcome.Opened
        assertFalse(outcome.recovered)
    }

    @Test
    fun emptyFileNeverSeenIsNoDatabase() = runBlocking {
        file.bytes = ByteArray(0)
        assertEquals(UnlockOutcome.Failed(Failure.NOT_A_DATABASE), bench.unlock(file.uri))
        file.bytes = "not a database, only text".toByteArray()
        assertEquals(UnlockOutcome.Failed(Failure.NOT_A_DATABASE), bench.unlock(file.uri))
        file.bytes = small.copyOf(small.size - 40)
        assertEquals(UnlockOutcome.Failed(Failure.DAMAGED), bench.unlock(file.uri))
    }

    // Stopped in the middle

    @Test
    fun killedBetweenTheCopyAndTheWrite() = runBlocking {
        val session = bench.open(file.uri)
        file.offline = true
        session.add("Unsaved")
        file.offline = false
        // The next process finds the old file and the copy.
        bench.kill()
        assertFalse("Unsaved" in titles(file.bytes))
        val later = bench.restart()
        val outcome = later.unlock(file.uri) as UnlockOutcome.Opened
        assertTrue(outcome.recovered)
        assertEquals(SaveState.Clean, outcome.session.settled())
        assertTrue("Unsaved" in titles(file.bytes))
        assertTrue(waiting().isEmpty())
    }

    @Test
    fun killedAfterTheWriteBeforeTheCopyIsDropped() = runBlocking {
        val session = bench.open(file.uri)
        file.onWrite = { file.staleReads = 100 }
        session.add("Arrived")
        file.staleReads = 0
        bench.kill()
        val writes = file.writes
        val outcome = bench.restart().unlock(file.uri) as UnlockOutcome.Opened
        assertFalse(outcome.recovered)
        assertTrue("Arrived" in outcome.session.read { titles(it) })
        assertTrue(waiting().isEmpty())
        assertEquals(writes, file.writes)
    }

    @Test
    fun copyIsMergedWithAChangeMadeElsewhere() = runBlocking {
        val session = bench.open(file.uri)
        file.offline = true
        assertEquals(kept(Failure.OFFLINE), session.add("Mine").save)
        bench.sessions.lock()
        file.offline = false
        file.bytes = changedElsewhere(file.bytes, "Theirs")
        val outcome = bench.restart().unlock(file.uri) as UnlockOutcome.Opened
        assertTrue(outcome.recovered)
        assertEquals(SaveState.Clean, outcome.session.settled())
        assertTrue(titles(file.bytes).containsAll(listOf("Mine", "Theirs")))
        assertTrue(waiting().isEmpty())
    }

    @Test
    fun copyOfOtherCredentialsStays() = runBlocking {
        bench.copies.keepUnsaved(id(), fixture("gen_k41_chacha20_argon2id_pw_otp_refs.kdbx"), "0".repeat(64))
        val outcome = bench.unlock(file.uri) as UnlockOutcome.Opened
        assertFalse(outcome.recovered)
        assertEquals(1, waiting().size)
        assertEquals(saved, outcome.session.add("New").save)
        assertEquals(1, waiting().size)
        assertTrue(bench.copies.list(id()).first().unsaved)
    }

    @Test
    fun newCredentialsThatNeverArrived() = runBlocking {
        val session = bench.open(file.uri)
        file.offline = true
        session.edit { listOf(Command.ChangeCredentials(Credentials("newpass".toByteArray(), null))) }
        bench.sessions.lock()
        file.offline = false
        // The old password still opens the file, and the change is not lost by that.
        val old = bench.restart()
        assertFalse((old.unlock(file.uri) as UnlockOutcome.Opened).recovered)
        assertEquals(1, waiting().size)
        old.sessions.lock()
        val outcome = bench.restart().unlock(file.uri, "newpass") as UnlockOutcome.Opened
        assertTrue(outcome.recovered)
        assertEquals(SaveState.Clean, outcome.session.settled())
        titles(file.bytes, "newpass")
        assertTrue(waiting().isEmpty())
    }

    @Test
    fun newCredentialsMergeAVersionWithTheOldOnes() = runBlocking {
        val session = bench.open(file.uri)
        file.bytes = changedElsewhere(file.bytes, "Theirs")
        val change = session.edit { listOf(Command.ChangeCredentials(Credentials("newpass".toByteArray(), null))) }
        assertEquals(SaveOutcome.Saved(merged = true), change.save)
        assertTrue("Theirs" in titles(file.bytes, "newpass"))
        assertTrue(waiting().isEmpty())
    }

    // Changed elsewhere

    @Test
    fun changeElsewhereIsMergedBeforeSaving() = runBlocking {
        val session = bench.open(file.uri)
        file.bytes = changedElsewhere(file.bytes, "Theirs")
        assertEquals(SaveOutcome.Saved(merged = true), session.add("Mine").save)
        assertTrue(titles(file.bytes).containsAll(listOf("Mine", "Theirs")))
        assertTrue("Theirs" in session.read { titles(it) })
        assertTrue(waiting().isEmpty())
    }

    @Test
    fun refreshBringsInChanges() = runBlocking {
        val session = bench.open(file.uri)
        assertFalse(session.refresh())
        val before = session.revision.value
        file.bytes = changedElsewhere(file.bytes, "Theirs")
        assertTrue(session.refresh())
        assertTrue(session.revision.value > before)
        assertEquals(0, file.writes)
        assertEquals(SaveState.Clean, session.saveState.value)
        // An older version put back in place: ours is written again.
        session.add("Mine")
        file.bytes = small
        assertFalse(session.refresh())
        assertTrue(titles(file.bytes).containsAll(listOf("Mine", "Theirs")))
    }

    @Test
    fun anotherCopyIsMergedInAndSaved() = runBlocking {
        val session = bench.open(file.uri)
        session.add("Mine")
        val theirs = changedElsewhere(small, "Theirs")
        val copy = MisbehavingProvider.put("copy-${System.nanoTime()}.kdbx", theirs)
        val report = session.merge(copy.uri)
        assertEquals(1uL, report.entriesAdded)
        assertEquals(SaveState.Clean, session.saveState.value)
        assertTrue(titles(file.bytes).containsAll(listOf("Mine", "Theirs")))
        assertTrue(waiting().isEmpty())
        // The other file is only read, and a second time brings nothing, so nothing is written.
        assertEquals(0, copy.writes)
        val writes = file.writes
        assertFalse(session.merge(copy.uri).changed)
        assertEquals(writes, file.writes)
    }

    @Test
    fun aMergeThatCannotBeSavedIsKept() = runBlocking {
        val session = bench.open(file.uri)
        val copy = MisbehavingProvider.put("copy-${System.nanoTime()}.kdbx", changedElsewhere(small, "Theirs"))
        file.refuseModes = setOf("wt", "rwt", "rw")
        assertTrue(session.merge(copy.uri).changed)
        assertTrue(session.saveState.value is SaveState.Pending)
        assertEquals(1, waiting().size)
        file.refuseModes = emptySet()
        assertEquals(saved, session.save())
        assertTrue("Theirs" in titles(file.bytes))
    }

    @Test
    fun whatIsNoCopyIsNotMerged() = runBlocking {
        val session = bench.open(file.uri)
        val revision = session.revision.value
        val otherKey = Bench.vault(small).run {
            apply(Command.ChangeCredentials(Credentials("other".toByteArray(), null)), now())
            save(SaveOptions(true, true), null)
        }
        val cases = listOf(
            otherKey to Failure.WRONG_CREDENTIALS,
            fixture("k40_argon2d_aes_pw_recyclebin.kdbx") to Failure.CONFLICT,
            "only text".toByteArray() to Failure.NOT_A_DATABASE,
        )
        for ((bytes, reason) in cases) {
            val copy = MisbehavingProvider.put("copy-${System.nanoTime()}.kdbx", bytes)
            try {
                session.merge(copy.uri)
                fail("merged: $reason")
            } catch (e: StorageException) {
                assertEquals(reason, e.reason)
            }
        }
        assertEquals(revision, session.revision.value)
        assertEquals(SaveState.Clean, session.saveState.value)
        assertEquals(0, file.writes)
        bench.sessions.lock()
        try {
            session.merge(file.uri)
            fail("merged when locked")
        } catch (e: StorageException) {
            assertEquals(Failure.LOCKED, e.reason)
        }
    }

    @Test
    fun refreshFinishesWhatWaited() = runBlocking {
        val session = bench.open(file.uri)
        file.offline = true
        session.add("Mine")
        assertFalse(session.refresh())
        assertEquals(SaveState.Pending(Failure.OFFLINE), session.saveState.value)
        file.offline = false
        assertFalse(session.refresh())
        assertEquals(SaveState.Clean, session.saveState.value)
        assertTrue("Mine" in titles(file.bytes))
        // Emptied by another app, then right again.
        val whole = file.bytes
        file.bytes = ByteArray(0)
        assertFalse(session.refresh())
        assertEquals(SaveState.Pending(Failure.DAMAGED), session.saveState.value)
        file.bytes = whole
        session.refresh()
        assertEquals(SaveState.Clean, session.saveState.value)
    }

    @Test
    fun anotherDatabaseInPlaceIsNeverOverwritten() = runBlocking {
        val session = bench.open(file.uri)
        for (other in listOf("k40_argon2d_aes_pw_recyclebin.kdbx", "gen_k41_aes_aeskdf100_nocomp_pw_empty.kdbx", "MANIFEST.md")) {
            file.bytes = fixture(other)
            assertEquals(kept(Failure.CONFLICT), session.add("Mine").save)
            assertArrayEquals(fixture(other), file.bytes)
            assertEquals(0, file.writes)
            assertEquals(1, waiting().size)
        }
        assertTrue("Mine" in session.read { titles(it) })
        file.bytes = small
        assertEquals(saved, session.save())
        assertTrue("Mine" in titles(file.bytes))
    }

    @Test
    fun credentialsChangedElsewhere() = runBlocking {
        val session = bench.open(file.uri)
        val theirs = Bench.vault(file.bytes).run {
            apply(Command.ChangeCredentials(Credentials("other".toByteArray(), null)), now())
            save(SaveOptions(true, true), null)
        }
        file.bytes = theirs
        assertFalse(session.refresh())
        assertEquals(SaveState.Pending(Failure.CONFLICT), session.saveState.value)
        assertEquals(kept(Failure.CONFLICT), session.save())
        assertEquals(kept(Failure.CONFLICT), session.add("Mine").save)
        assertArrayEquals(theirs, file.bytes)
        bench.sessions.lock()
        // With the old password the kept changes can still be looked at, not written over it.
        val outcome = bench.restart().unlock(file.uri) as UnlockOutcome.Opened
        assertTrue("Mine" in outcome.session.read { titles(it) })
        assertEquals(kept(Failure.CONFLICT), outcome.session.save())
        assertArrayEquals(theirs, file.bytes)
        assertEquals(1, waiting().size)
    }

    // Refused

    @Test
    fun readOnly() = runBlocking {
        file.refuseModes = setOf("wt", "rwt", "rw")
        file.flags = 0
        val session = bench.open(file.uri)
        assertEquals(kept(Failure.READ_ONLY), session.add("New").save)
        assertEquals(1, waiting().size)
        assertArrayEquals(small, file.bytes)
    }

    @Test
    fun revokedGoneAndOffline() = runBlocking {
        val session = bench.open(file.uri)
        file.revoked = true
        assertEquals(kept(Failure.NO_ACCESS), session.add("One").save)
        file.revoked = false
        file.gone = true
        assertEquals(kept(Failure.FILE_MISSING), session.add("Two").save)
        file.gone = false
        file.offline = true
        assertEquals(kept(Failure.OFFLINE), session.add("Three").save)
        // Each copy holds everything: only the last is needed.
        assertEquals(1, waiting().size)
        bench.sessions.lock()
        assertEquals(UnlockOutcome.Failed(Failure.OFFLINE), bench.unlock(file.uri))
        file.offline = false
        file.gone = true
        assertEquals(UnlockOutcome.Failed(Failure.FILE_MISSING), bench.unlock(file.uri))
        file.gone = false
        file.revoked = true
        val ref = bench.recents.items.value.first()
        val outcome = bench.sessions.unlock(ref, UnlockInput(Bench.PASSWORD.toByteArray(), null))
        assertEquals(UnlockOutcome.Failed(Failure.NO_ACCESS), outcome)
    }

    /** Opened from a file app, which lends the file under another address and for reading only. */
    @Test
    fun aLentFileIsThePickedOneWhenItsBytesAreTheSame() = runBlocking {
        val lent = MisbehavingProvider.put("lent-${System.nanoTime()}.kdbx", small)
        // As the file app names both.
        lent.shownAs = file.name
        bench.recents.canWrite = { it != lent.uri }
        val alone = bench.recents.add(lent.uri)
        assertEquals(lent.uri, alone.uri)
        assertTrue(bench.recents.isLent(alone))
        assertEquals(null, bench.recents.lastUsed())

        // Picked now: it takes the place of the lent one.
        val picked = bench.recents.add(file.uri)
        assertFalse(bench.recents.isLent(picked))
        assertEquals(listOf(file.uri), bench.recents.items.value.map { it.uri })
        assertEquals(file.uri, bench.recents.add(lent.uri).uri)
        assertEquals(listOf(file.uri), bench.recents.items.value.map { it.uri })

        // The same name in another folder is another database.
        lent.bytes = changedElsewhere(small, "Elsewhere")
        assertEquals(lent.uri, bench.recents.add(lent.uri).uri)
        // And one that cannot be read now is not taken for it.
        lent.bytes = small
        file.offline = true
        assertEquals(lent.uri, bench.recents.add(lent.uri).uri)
    }

    @Test
    fun aLentFileWithWaitingChangesStaysListed() = runBlocking {
        val lent = MisbehavingProvider.put("lent-${System.nanoTime()}.kdbx", small)
        lent.shownAs = file.name
        lent.refuseModes = setOf("w", "wt", "rw", "rwt")
        bench.recents.canWrite = { it != lent.uri }
        assertTrue(bench.open(lent.uri).add("New").save is SaveOutcome.Kept)
        bench.recents.add(file.uri)
        assertTrue(bench.recents.items.value.any { it.uri == lent.uri })
    }

    @Test
    fun providerWithoutSpace() = runBlocking {
        val session = bench.open(file.uri)
        file.diskFull = true
        val outcome = session.add("New").save
        assertEquals(kept(Failure.NO_SPACE), outcome)
        // The provider emptied it before it ran out: the copy brings it back.
        assertEquals(0, file.bytes.size)
        file.diskFull = false
        assertEquals(saved, session.save())
        assertTrue("New" in titles(file.bytes))
    }

    @Test
    fun privateStorageRefuses() = runBlocking {
        val session = bench.open(file.uri)
        val dir = File(bench.folder, "copies/${id()}")
        assertTrue(dir.setWritable(false))
        try {
            file.offline = true
            session.add("New")
            assertTrue(waiting().single().inMemory)
            file.offline = false
        } finally {
            dir.setWritable(true)
        }
        // Kept in memory after the lock, and used by the next unlock.
        bench.sessions.lock()
        val outcome = bench.unlock(file.uri) as UnlockOutcome.Opened
        assertTrue(outcome.recovered)
        assertEquals(SaveState.Clean, outcome.session.settled())
        assertTrue("New" in titles(file.bytes))
    }

    @Test
    fun withoutABackupTheFileIsNotTouched() = runBlocking {
        val session = bench.open(file.uri)
        file.bytes = changedElsewhere(file.bytes, "Theirs")
        session.refresh()
        val before = file.bytes
        val dir = File(bench.folder, "copies/${id()}")
        dir.setWritable(false)
        assertTrue(session.add("New").save is SaveOutcome.Kept)
        assertArrayEquals(before, file.bytes)
        dir.setWritable(true)
        assertEquals(saved, session.save())
    }

    @Test
    fun nullColumnsAndUnknownFlags() = runBlocking {
        file.nullColumns = true
        val session = bench.open(file.uri)
        assertEquals(file.name, session.database.name)
        assertEquals(saved, session.add("New").save)
    }

    // The format

    @Test
    fun oldFormatAsksBeforeItIsConverted() = runBlocking {
        val old = fixture("k3_aeskdf6000_salsa20_pw.kdbx")
        file.bytes = old
        val session = bench.open(file.uri)
        assertEquals(kept(Failure.UPGRADE_NEEDED), session.add("New").save)
        assertArrayEquals(old, file.bytes)
        bench.sessions.lock()
        val outcome = bench.restart().unlock(file.uri) as UnlockOutcome.Opened
        assertTrue(outcome.recovered)
        assertEquals(SaveState.Pending(Failure.UPGRADE_NEEDED), outcome.session.settled())
        assertArrayEquals(old, file.bytes)
        outcome.session.allowUpgrade = true
        assertEquals(saved, outcome.session.save())
        assertEquals(4, kdbxMajor(file.bytes))
        assertTrue("New" in titles(file.bytes))
        assertTrue(titles(file.bytes).containsAll(titles(old)))
        assertEquals(saved, outcome.session.add("Again").save)
    }

    @Test
    fun wrongCredentialsAndKeyFiles() = runBlocking {
        assertEquals(UnlockOutcome.Failed(Failure.WRONG_CREDENTIALS), bench.unlock(file.uri, "wrong"))
        file.bytes = fixture("k40_argon2d_aes_pw_keyfile_xmlv2.kdbx")
        val right = MisbehavingProvider.put("a.keyx", fixture("keyfile_xmlv2_a.keyx"))
        val wrong = MisbehavingProvider.put("b.keyx", fixture("keyfile_xmlv2_b_tabs.keyx"))
        assertEquals(UnlockOutcome.Failed(Failure.WRONG_CREDENTIALS), bench.unlock(file.uri))
        assertEquals(UnlockOutcome.Failed(Failure.WRONG_CREDENTIALS), bench.unlock(file.uri, keyFile = wrong.uri))
        wrong.gone = true
        assertEquals(UnlockOutcome.Failed(Failure.BAD_KEY_FILE), bench.unlock(file.uri, keyFile = wrong.uri))
        right.pipe = true
        val session = bench.open(file.uri, keyFile = right.uri)
        assertEquals(saved, session.add("New").save)
    }

    @Test
    fun absurdKeyDerivationIsRefused() = runBlocking {
        val hostile = fixture("k40_argon2id_aes_pw.kdbx")
        // The memory parameter of the header's variant map: "M", 8 bytes, 1 MiB.
        val at = (0 until hostile.size - 13).first {
            hostile[it] == 'M'.code.toByte() && hostile[it - 4] == 1.toByte() && hostile[it + 1] == 8.toByte()
        }
        val start = SystemClock.elapsedRealtime()
        // More than the core ever allows: a yes would not help.
        file.bytes = hostile.copyOf().also { it[at + 5 + 4] = 1 }
        assertEquals(UnlockOutcome.Failed(Failure.TOO_LARGE), bench.unlock(file.uri))
        file.bytes = hostile.copyOf().also { it[at + 5 + 3] = 0x80.toByte() } // 2 GiB
        assertEquals(UnlockOutcome.Failed(Failure.UNUSUAL_COST), bench.unlock(file.uri))
        // The yes lets it through; the changed header is then found out without any work.
        val yes = UnlockInput(Bench.PASSWORD.toByteArray(), null, allowUnusualCost = true)
        assertEquals(UnlockOutcome.Failed(Failure.DAMAGED), bench.sessions.unlock(bench.recents.add(file.uri), yes))
        assertTrue(SystemClock.elapsedRealtime() - start < 3000)
    }

    @Test
    fun unusualCostNeedsAYesForExactlyThatCost() = runBlocking {
        val ref = bench.recents.add(file.uri)
        fun input(yes: Boolean) = UnlockInput(Bench.PASSWORD.toByteArray(), null, yes)
        fun costly(rounds: Long) = Bench.vault(small).run {
            apply(Command.SetKdf(app.vaultbadger.ffi.KdfSettings.AesKdf(rounds.toULong())), now())
            add("Costly")
            save(SaveOptions(true, true), null)
        }
        val asking = UnlockOutcome.Failed(Failure.UNUSUAL_COST)
        val costly = costly(200_000_001)

        // In place of an open database: not merged, not written over.
        val session = bench.open(file.uri)
        file.bytes = costly
        assertFalse(session.refresh())
        assertEquals(SaveState.Pending(Failure.UNUSUAL_COST), session.saveState.value)
        assertEquals(kept(Failure.UNUSUAL_COST), session.add("Mine").save)
        assertArrayEquals(costly, file.bytes)
        bench.sessions.lock()

        assertEquals(asking, bench.sessions.unlock(ref, input(false)))
        val outcome = bench.sessions.unlock(ref, input(true)) as UnlockOutcome.Opened
        assertEquals(SaveState.Clean, outcome.session.settled())
        assertTrue(outcome.session.read { titles(it) }.containsAll(listOf("Costly", "Mine")))
        bench.sessions.lock()
        // Remembered, also by the next process, but only for this cost.
        val later = bench.restart()
        assertTrue(later.sessions.unlock(ref, input(false)) is UnlockOutcome.Opened)
        later.sessions.lock()
        file.bytes = costly(200_000_002)
        assertEquals(asking, later.sessions.unlock(ref, input(true)))

        // A costly copy is asked about as well.
        file.bytes = small
        later.copies.unsaved(ref.id).forEach { later.copies.remove(ref.id, it) }
        later.copies.keepUnsaved(ref.id, costly(200_000_003), "0".repeat(64))
        assertEquals(asking, later.sessions.unlock(ref, input(false)))
    }

    @Test
    fun wipesThePasswordItIsGiven() = runBlocking {
        val password = Bench.PASSWORD.toByteArray()
        bench.sessions.unlock(bench.recents.add(file.uri), UnlockInput(password, null))
        assertTrue(password.all { it == 0.toByte() })
    }

    @Test
    fun createsANewFileAndNeverReplacesOne() = runBlocking {
        val new = MisbehavingProvider.put("new.kdbx", ByteArray(0))
        val outcome = bench.sessions.create(new.uri, "Mine", UnlockInput("p".toByteArray(), null)) as UnlockOutcome.Opened
        assertEquals("Mine", outcome.session.read { it.info().name })
        assertEquals(saved, outcome.session.add("First").save)
        assertTrue("First" in titles(new.bytes, "p"))
        val refused = bench.sessions.create(file.uri, "Mine", UnlockInput("p".toByteArray(), null))
        assertEquals(UnlockOutcome.Failed(Failure.CONFLICT), refused)
        assertArrayEquals(small, file.bytes)
        val dead = MisbehavingProvider.put("dead.kdbx", ByteArray(0)).apply { dropWrites = true }
        assertEquals(
            UnlockOutcome.Failed(Failure.WRITE_NOT_KEPT),
            bench.sessions.create(dead.uri, "Mine", UnlockInput("p".toByteArray(), null)),
        )
        assertTrue(bench.recents.items.value.none { it.uri == dead.uri || it.uri == file.uri })
    }

    // Transactions

    @Test
    fun refusedEditLeavesNothing() = runBlocking {
        val session = bench.open(file.uri)
        val before = session.read { titles(it) }
        suspend fun refuse(build: (app.vaultbadger.ffi.Vault) -> List<Command>) {
            try {
                session.edit(build)
                fail()
            } catch (_: VaultException) {
            }
            assertEquals(before, session.read { titles(it) })
            assertEquals(saved, session.save())
            assertEquals(0, file.writes)
        }
        refuse { it.add("Half"); listOf(Command.DeleteEntry("no such id")) }
        refuse { it.add("Half"); throw VaultException.NotFound() }
        refuse { listOf(Command.AddEntry(it.info().rootGroupId), Command.SetCompression(app.vaultbadger.ffi.CompressionKind.UNCOMPRESSED)) }
        refuse { it.add("Half"); listOf(Command.SetCompression(app.vaultbadger.ffi.CompressionKind.UNCOMPRESSED)) }
        refuse { it.apply(Command.SetCompression(app.vaultbadger.ffi.CompressionKind.UNCOMPRESSED), now()); emptyList() }
        assertTrue(waiting().isEmpty())
        // A failed key change takes the new key derivation back too.
        val kdf = session.read { it.info().kdf }
        try {
            session.edit {
                listOf(
                    Command.ChangeCredentials(Credentials(null, null)),
                    Command.SetKdf(app.vaultbadger.ffi.KdfSettings.AesKdf(1000UL)),
                )
            }
            fail()
        } catch (_: VaultException) {
        }
        assertEquals(kdf, session.read { it.info().kdf })
    }

    @Test
    fun oneEditIsOneSaveAndTellsTheNewId() = runBlocking {
        val session = bench.open(file.uri)
        val group = session.read { it.info().rootGroupId }
        var made: String? = null
        val byLambda = session.edit { v -> made = v.add("Mine"); emptyList() }
        assertEquals(made, byLambda.createdId)
        assertEquals(1, file.writes)
        val byList = session.edit { listOf(Command.AddEntry(group)) }
        assertNotEquals(made, byList.createdId)
        assertEquals(2, file.writes)
        session.edit { emptyList() }
        assertEquals(2, file.writes)
    }

    @Test
    fun aNewEntryIsOneUndo() = runBlocking {
        val session = bench.open(file.uri)
        session.add("Before")
        val count = titles(file.bytes).size
        session.edit { v -> v.add("Mine"); emptyList() }
        session.undo()
        // Neither an empty entry stays, nor does the edit before it go.
        assertEquals(count, titles(file.bytes).size)
        assertTrue("Before" in titles(file.bytes))
        session.redo()
        assertTrue("Mine" in titles(file.bytes))
    }

    @Test
    fun undoAndRedoAreSaved() = runBlocking {
        val session = bench.open(file.uri)
        session.edit { v -> listOf(Command.AddGroup(v.info().rootGroupId, "Undone")) }
        assertTrue(session.read { it.undoState().canUndo })
        fun groups() = Bench.vault(file.bytes).groups().map { it.name }
        assertEquals(saved, session.undo().save)
        assertFalse("Undone" in groups())
        assertEquals(saved, session.redo().save)
        assertTrue("Undone" in groups())
        try {
            session.redo()
            fail()
        } catch (_: VaultException.NotFound) {
        }
    }

    // Locking

    @Test
    fun lockDuringTheWriteFinishesItAndWipes() = runBlocking {
        val session = bench.open(file.uri)
        file.onRead = { file.onRead = null; bench.sessions.lock() }
        val outcome = session.add("New").save
        assertEquals(saved, outcome)
        assertTrue("New" in titles(file.bytes))
        assertEquals(SessionState.None, bench.sessions.state.value)
        try {
            session.read { it.info() }
            fail()
        } catch (_: VaultException.Locked) {
        }
    }

    @Test
    fun lockBeforeTheChangeIsEncryptedLosesNothing() = runBlocking {
        val session = bench.open(file.uri)
        file.offline = true
        lateinit var inner: app.vaultbadger.ffi.Vault
        session.edit { v -> v.add("New"); inner = v; bench.sessions.lock(); emptyList() }
        assertEquals(1, waiting().size)
        file.offline = false
        val again = bench.open(file.uri)
        assertTrue("New" in again.read { titles(it) })
    }

    @Test
    fun lockDuringASaveThatMustMergeKeepsTheCopy() = runBlocking {
        val session = bench.open(file.uri)
        file.bytes = changedElsewhere(file.bytes, "Theirs")
        file.onRead = { file.onRead = null; bench.sessions.lock() }
        assertEquals(kept(Failure.LOCKED), session.add("Mine").save)
        assertEquals(1, waiting().size)
        val again = bench.open(file.uri)
        assertEquals(SaveState.Clean, again.settled())
        assertTrue(titles(file.bytes).containsAll(listOf("Mine", "Theirs")))
    }

    @Test
    fun cancelledUnlockEndsAtOnce() = runBlocking {
        file.slow = 3000
        val ref = bench.recents.add(file.uri)
        val start = SystemClock.elapsedRealtime()
        val waiting = async(Dispatchers.Default) { bench.sessions.unlock(ref, UnlockInput("demopass".toByteArray(), null)) }
        withTimeout(2000) { while (bench.sessions.state.value !is SessionState.Unlocking) delay(10) }
        bench.sessions.cancelUnlock()
        assertEquals(UnlockOutcome.Failed(Failure.CANCELLED), waiting.await())
        assertTrue(SystemClock.elapsedRealtime() - start < 2500)
        assertEquals(SessionState.None, bench.sessions.state.value)
        file.slow = 0
        delay(3500)
        assertEquals(SessionState.None, bench.sessions.state.value)
    }

    @Test
    fun editsAtTheSameTimeAllArrive() = runBlocking {
        val session = bench.open(file.uri)
        (1..12).map { async(Dispatchers.Default) { session.add("Entry $it") } }.forEach { it.await() }
        assertTrue(titles(file.bytes).containsAll((1..12).map { "Entry $it" }))
        assertTrue(waiting().isEmpty())
    }

    // The checkpoint: the provider goes back

    private fun checkpoint(of: Bench = bench) = of.copies.checkpoint(sha256(file.uri.toString().toByteArray()).take(32))

    @Test
    fun wentBackAfterAVerifiedSave() = runBlocking {
        val session = bench.open(file.uri)
        val first = file.bytes
        session.add("One")
        val second = file.bytes
        session.add("Two")
        for (older in listOf(first, second)) {
            bench.sessions.lock()
            file.bytes = older
            val later = bench.restart()
            val outcome = later.unlock(file.uri) as UnlockOutcome.Opened
            assertTrue(outcome.recovered)
            assertEquals(SaveState.Clean, outcome.session.settled())
            assertTrue(titles(file.bytes).containsAll(listOf("One", "Two")))
            // What was there is kept, and the list shows no checkpoint.
            assertTrue(later.copies.backups(id()).any { it.bytes().contentEquals(older) })
            assertTrue(later.copies.list(id()).none { it.id.startsWith("checkpoint") })
            assertArrayEquals(file.bytes, checkpoint()!!.bytes())
            later.sessions.lock()
        }
        // Forgotten with the database.
        bench.sessions.lock()
        assertEquals(1, File(bench.folder, "copies/${id()}").list()!!.count { it.startsWith("checkpoint") })
        bench.copies.removeCheckpoint(id())
        assertEquals(null, checkpoint())
    }

    @Test
    fun wentBackWhileOpen() = runBlocking {
        val session = bench.open(file.uri)
        val older = file.bytes
        session.add("New")
        file.bytes = older
        session.refresh()
        assertEquals(SaveState.Clean, session.saveState.value)
        assertTrue("New" in titles(file.bytes))
    }

    @Test
    fun wentBackBeforeAChangeOfTheKeyDerivation() = runBlocking {
        val session = bench.open(file.uri)
        val older = file.bytes
        val new = app.vaultbadger.ffi.KdfSettings.AesKdf(5000UL)
        session.edit { listOf(Command.SetKdf(new)) }
        bench.sessions.lock()
        file.bytes = older
        assertEquals(SaveState.Clean, bench.restart().open(file.uri).settled())
        assertEquals(new, Bench.vault(file.bytes).info().kdf)
    }

    @Test
    fun newerFileThatHoldsEverythingIsNotWritten() = runBlocking {
        val session = bench.open(file.uri)
        session.add("Mine")
        bench.sessions.lock()
        file.bytes = changedElsewhere(file.bytes, "Theirs")
        val writes = file.writes
        val outcome = bench.restart().unlock(file.uri) as UnlockOutcome.Opened
        assertFalse(outcome.recovered)
        delay(500)
        assertEquals(writes, file.writes)
        assertEquals(SaveState.Clean, outcome.session.saveState.value)
        assertArrayEquals(file.bytes, checkpoint()!!.bytes())
    }

    @Test
    fun newerFileMadeFromTheOlderOneIsMerged() = runBlocking {
        val session = bench.open(file.uri)
        val older = file.bytes
        session.add("Mine")
        bench.sessions.lock()
        file.bytes = changedElsewhere(older, "Theirs")
        val theirs = file.bytes
        val later = bench.restart()
        val outcome = later.unlock(file.uri) as UnlockOutcome.Opened
        assertTrue(outcome.recovered)
        assertEquals(SaveState.Clean, outcome.session.settled())
        assertTrue(titles(file.bytes).containsAll(listOf("Mine", "Theirs")))
        assertTrue(later.copies.backups(id()).any { it.bytes().contentEquals(theirs) })
    }

    @Test
    fun deletedStaysDeleted() = runBlocking {
        val session = bench.open(file.uri)
        val made = session.add("Gone").createdId!!
        val other = session.add("Gone elsewhere").createdId!!
        val before = file.bytes
        // Deleted here, then the provider goes back.
        session.edit { listOf(Command.DeleteEntry(made), Command.EmptyRecycleBin) }
        bench.sessions.lock()
        file.bytes = before
        val later = bench.restart()
        assertEquals(SaveState.Clean, later.open(file.uri).settled())
        assertFalse("Gone" in titles(file.bytes))
        later.sessions.lock()
        // Deleted elsewhere: the checkpoint does not bring it back.
        file.bytes = Bench.vault(file.bytes).run {
            apply(Command.DeleteEntry(other), now())
            apply(Command.EmptyRecycleBin, now())
            save(SaveOptions(true, true), null)
        }
        val writes = file.writes
        val outcome = later.restart().unlock(file.uri) as UnlockOutcome.Opened
        assertFalse(outcome.recovered)
        assertFalse("Gone elsewhere" in outcome.session.read { titles(it) })
        assertEquals(writes, file.writes)
    }

    @Test
    fun checkpointOfOldCredentialsIsIgnored() = runBlocking {
        val session = bench.open(file.uri)
        session.add("Mine")
        bench.sessions.lock()
        val old = checkpoint()!!.bytes()
        file.bytes = Bench.vault(small).run {
            apply(Command.ChangeCredentials(Credentials("other".toByteArray(), null)), now())
            save(SaveOptions(true, true), null)
        }
        // The old password opens nothing, and a failed unlock changes nothing.
        val later = bench.restart()
        assertEquals(UnlockOutcome.Failed(Failure.WRONG_CREDENTIALS), later.unlock(file.uri))
        assertArrayEquals(old, checkpoint()!!.bytes())
        val writes = file.writes
        val outcome = later.unlock(file.uri, "other") as UnlockOutcome.Opened
        assertFalse(outcome.recovered)
        assertEquals(writes, file.writes)
        assertArrayEquals(file.bytes, checkpoint()!!.bytes())
    }

    @Test
    fun wentBackBeforeAChangeOfThePassword() = runBlocking {
        val session = bench.open(file.uri)
        session.edit { listOf(Command.ChangeCredentials(Credentials("newpass".toByteArray(), null))) }
        session.add("Mine")
        bench.sessions.lock()
        file.bytes = small
        // The old password opens the old file and leaves the newer version alone.
        val old = bench.restart()
        assertFalse((old.unlock(file.uri) as UnlockOutcome.Opened).recovered)
        old.sessions.lock()
        // The new one still shows everything; a file it cannot merge is not written over.
        val outcome = bench.restart().unlock(file.uri, "newpass") as UnlockOutcome.Opened
        assertTrue("Mine" in outcome.session.read { titles(it) })
        assertEquals(SaveState.Pending(Failure.CONFLICT), outcome.session.saveState.value)
        assertArrayEquals(small, file.bytes)
    }

    // Copies

    @Test
    fun backupsRotateAndDoNotRepeat() = runBlocking {
        bench.settings.update { it.copy(backupCount = 3) }
        val session = bench.open(file.uri)
        assertEquals(1, bench.copies.list(id()).size)
        bench.sessions.lock()
        bench.open(file.uri)
        assertEquals(1, bench.copies.list(id()).size)
        val again = (bench.sessions.state.value as SessionState.Open).session
        val versions = mutableListOf(small)
        repeat(4) {
            again.add("Entry $it")
            versions += file.bytes
        }
        val list = bench.copies.list(id())
        assertEquals(3, list.size)
        list.zip(versions.reversed()).forEach { (backup, bytes) ->
            assertArrayEquals(bytes, bench.copies.read(id(), backup))
        }
        val target = MisbehavingProvider.put("export.kdbx", ByteArray(0))
        bench.copies.export(id(), list.last(), target.uri)
        assertArrayEquals(versions[2], target.bytes)
        try {
            bench.copies.export(id(), list.first(), target.uri)
            fail()
        } catch (e: StorageException) {
            assertEquals(Failure.CONFLICT, e.reason)
        }
        assertFalse(session === again)
    }

    @Test
    fun withoutBackupsSavingWorks() = runBlocking {
        bench.settings.update { it.copy(backupCount = 0) }
        val session = bench.open(file.uri)
        assertEquals(saved, session.add("New").save)
        assertTrue(bench.copies.list(id()).isEmpty())
    }

    // Size

    @Test
    fun twoThousandEntries() = runBlocking {
        val new = MisbehavingProvider.put("big.kdbx", ByteArray(0))
        val outcome = bench.sessions.create(new.uri, "Big", UnlockInput("p".toByteArray(), null)) as UnlockOutcome.Opened
        val session = outcome.session
        fun ms(from: Long) = SystemClock.elapsedRealtime() - from
        var start = SystemClock.elapsedRealtime()
        session.edit { v -> repeat(2000) { v.add("Entry $it") }; emptyList() }
        val made = ms(start)
        bench.sessions.lock()
        start = SystemClock.elapsedRealtime()
        val again = bench.open(new.uri, "p")
        val opened = ms(start)
        start = SystemClock.elapsedRealtime()
        assertEquals(2000, again.read { it.entries("", app.vaultbadger.ffi.SearchOptions()).size })
        val listed = ms(start)
        start = SystemClock.elapsedRealtime()
        again.add("One more")
        android.util.Log.i("KpzTimes", "made $made ms, opened $opened ms, listed $listed ms, edited and saved ${ms(start)} ms")
        assertEquals(2001, titles(new.bytes, "p").size)
    }
}
