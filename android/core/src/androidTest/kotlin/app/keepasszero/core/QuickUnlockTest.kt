package app.keepasszero.core

import android.app.Activity
import android.content.Intent
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.keepasszero.core.Bench.Companion.changedElsewhere
import app.keepasszero.core.Bench.Companion.small
import app.keepasszero.core.Bench.Companion.titles
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.Credentials
import app.keepasszero.ffi.UnlockPath
import java.security.GeneralSecurityException
import java.security.KeyStore
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/** The real Keystore with a prompt that always says yes, and once the real prompt. */
@RunWith(AndroidJUnit4::class)
class QuickUnlockTest {
    private val bench = Bench()
    private val file = MisbehavingProvider.put("quick.kdbx", small)
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val activity: Activity by lazy {
        instrumentation.startActivitySync(
            Intent(Bench.context, EmptyActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
    }

    @After
    fun clean() {
        activity.finish()
        bench.quick.disableAll()
        bench.folder.deleteRecursively()
        MisbehavingProvider.files.clear()
    }

    @Test
    fun opensWithoutTheKeyDerivationAlsoAfterSaves() = runBlocking {
        val session = bench.open(file.uri)
        val id = session.database.id
        assertFalse(bench.quick.isEnabled(id))
        assertTrue(bench.quick.enable(activity, session))
        assertTrue(bench.quick.isReady(id))
        // The save draws a new seed; the material follows without a prompt.
        session.add("New")
        bench.sessions.lock()
        val later = bench.restart()
        val material = later.quick.unwrap(activity, id)!!
        val outcome = later.sessions.unlock(session.database, material) as UnlockOutcome.Opened
        assertEquals(UnlockPath.QUICK_UNLOCK_WITHOUT_KDF, outcome.session.read { it.unlockPath() })
        assertTrue(material.all { it == 0.toByte() })
        assertEquals(SaveOutcome.Saved(false), outcome.session.add("Newer").save)
        assertTrue(titles(file.bytes).containsAll(listOf("New", "Newer")))
        later.sessions.lock()
    }

    @Test
    fun aNewDatabaseInThePlaceOfADeletedOneInheritsNothing() = runBlocking {
        val key = MisbehavingProvider.put("old.keyx", ByteArray(32) { 7 })
        val session = bench.open(file.uri)
        val id = session.database.id
        bench.recents.setKeyFile(id, key.uri)
        assertTrue(bench.quick.enable(activity, session))
        bench.sessions.lock()
        file.bytes = ByteArray(0)
        val made = bench.sessions.create(file.uri, "New", UnlockInput("p".toByteArray(), null)) as UnlockOutcome.Opened
        assertEquals(id, made.session.database.id)
        assertFalse(bench.quick.isEnabled(id))
        assertEquals(null, bench.recents.items.value.single().keyFile)
        // And the key file of a new one is the one that opens it.
        bench.sessions.lock()
        file.bytes = ByteArray(0)
        assertTrue(bench.sessions.create(file.uri, "Newer", UnlockInput(null, key.uri)) is UnlockOutcome.Opened)
        assertEquals(key.uri, bench.recents.items.value.single().keyFile)
        bench.sessions.lock()
    }

    @Test
    fun followsAFileSavedElsewhere() = runBlocking {
        val session = bench.open(file.uri)
        val id = session.database.id
        bench.quick.enable(activity, session)
        bench.sessions.lock()
        file.bytes = changedElsewhere(file.bytes, "Theirs")
        val typed = bench.quick.typedAt(id)
        suspend fun path(): UnlockPath {
            val outcome = bench.sessions.unlock(session.database, bench.quick.unwrap(activity, id)!!)
            return (outcome as UnlockOutcome.Opened).session.read { it.unlockPath() }.also { bench.sessions.lock() }
        }
        assertEquals(UnlockPath.QUICK_UNLOCK_WITH_KDF, path())
        assertEquals(UnlockPath.QUICK_UNLOCK_WITHOUT_KDF, path())
        // Only typing the password moves the date.
        assertEquals(typed, bench.quick.typedAt(id))
    }

    @Test
    fun changedCredentialsRetireIt() = runBlocking {
        val session = bench.open(file.uri)
        val id = session.database.id
        bench.quick.enable(activity, session)
        bench.sessions.lock()
        file.bytes = Bench.vault(file.bytes).run {
            apply(Command.ChangeCredentials(Credentials("other".toByteArray(), null)), now())
            save(app.keepasszero.ffi.SaveOptions(true, true), null)
        }
        val outcome = bench.sessions.unlock(session.database, bench.quick.unwrap(activity, id)!!)
        assertEquals(UnlockOutcome.Failed(Failure.WRONG_CREDENTIALS), outcome)
        assertFalse(bench.quick.isReady(id))
        assertNull(bench.quick.unwrap(activity, id))
        // Typing the new password makes it work again.
        bench.open(file.uri, "other")
        assertTrue(bench.quick.isReady(id))
    }

    @Test
    fun expires() = runBlocking {
        val session = bench.open(file.uri)
        val id = session.database.id
        bench.quick.enable(activity, session)
        val material = session.read { it.quickUnlockMaterial() }
        bench.quick.keep(id, material, System.currentTimeMillis() - 8 * 86_400_000L)
        assertFalse(bench.quick.isReady(id))
        assertNull(bench.quick.unwrap(activity, id))
        // A clock set back does not extend it.
        bench.quick.keep(id, material, System.currentTimeMillis() + 86_400_000L)
        assertFalse(bench.quick.isReady(id))
        assertTrue(bench.quick.isEnabled(id))
    }

    @Test
    fun goneWithTheKeyOrTheSwitch() = runBlocking {
        val session = bench.open(file.uri)
        val id = session.database.id
        bench.quick.enable(activity, session)
        KeyStore.getInstance("AndroidKeyStore").apply { load(null) }.deleteEntry("quick-$id")
        assertNull(bench.quick.unwrap(activity, id))
        assertTrue(bench.quick.enable(activity, session))
        bench.quick.disable(id)
        assertFalse(bench.quick.isEnabled(id))
        assertNull(bench.quick.unwrap(activity, id))
        bench.settings.update { it.copy(rememberDatabases = false) }
        assertFalse(bench.quick.enable(activity, session))
    }

    @Test
    fun theRealKeyNeedsTheUser() {
        val keys = KeystoreKeys()
        // Without an enrolled biometric no key can be made; with one it does not open unasked.
        try {
            keys.create("quick-real")
        } catch (_: GeneralSecurityException) {
            assertFalse(SystemPrompt.isAvailable(Bench.context))
            return
        }
        val sealed = keys.seal("quick-real", ByteArray(105) { it.toByte() })
        val opened = runCatching { keys.opener("quick-real").doFinal(sealed) }
        keys.delete("quick-real")
        assertTrue(opened.isFailure)
    }

    /** Needs an enrolled fingerprint and someone to touch the sensor (see the test runner). */
    @Test
    fun realPromptWithAFingerprint() = runBlocking {
        assumeTrue(InstrumentationRegistry.getArguments().getString("finger") == "yes")
        val quick = KeystoreQuickUnlock(Bench.context, bench.settings)
        assertTrue(quick.isAvailable())
        val session = bench.open(file.uri)
        val id = session.database.id
        assertTrue(quick.enable(activity, session))
        delay(500)
        val material = async { quick.unwrap(activity, id) }.await()
        assertNotNull(material)
        // The next save seals new material without asking.
        val fresh = session.read { it.quickUnlockMaterial() }
        assertTrue(quick.keep(id, fresh, System.currentTimeMillis()))
        quick.disable(id)
    }
}
