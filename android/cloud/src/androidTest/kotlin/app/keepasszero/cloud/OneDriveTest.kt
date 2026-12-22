package app.keepasszero.cloud

import android.content.Context
import android.net.Uri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.keepasszero.core.Cloud
import app.keepasszero.core.CloudState
import app.keepasszero.core.Core
import app.keepasszero.core.Failure
import app.keepasszero.core.SaveOutcome
import app.keepasszero.core.SaveState
import app.keepasszero.core.Session
import app.keepasszero.core.SignInState
import app.keepasszero.core.UnlockInput
import app.keepasszero.core.UnlockOutcome
import app.keepasszero.core.now
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.Credentials
import app.keepasszero.ffi.EntryEdit
import app.keepasszero.ffi.SaveOptions
import app.keepasszero.ffi.SearchOptions
import app.keepasszero.ffi.Vault
import java.io.File
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** The app's own saving, merging and copies, on a simulated OneDrive. */
@RunWith(AndroidJUnit4::class)
class OneDriveTest {
    private val drive get() = service
    private val account get() = drive.accounts.value.single()

    @Before
    fun signIn() = runBlocking {
        web.offline = false
        web.signedOut = false
        web.losesLastAnswer = false
        if (drive.accounts.value.isEmpty()) signInByHand()
    }

    @After
    fun forget() = runBlocking {
        web.offline = false
        Core.sessions.lock()
        Core.recents.items.value.forEach { Core.recents.forget(it.id) }
    }

    private suspend fun signInByHand() {
        val page = drive.startSignIn()
        drive.answered(Uri.parse(web.approve(page.dataString!!)))
        assertTrue(drive.signIn.value is SignInState.Done)
        drive.signInSeen()
    }

    private fun put(name: String = "db-${System.nanoTime()}.kdbx") = web.put(name, small)
    private suspend fun address(node: FakeGraph.Node) =
        drive.address(account, drive.list(account, null).first { it.id == node.id })

    private suspend fun open(uri: Uri): Session =
        (Core.sessions.unlock(Core.recents.add(uri), UnlockInput("demopass".toByteArray(), null)) as UnlockOutcome.Opened).session

    private suspend fun Session.add(title: String) = edit { vault ->
        val id = vault.apply(Command.AddEntry(vault.info().rootGroupId), now()).createdId!!
        listOf(Command.EditEntry(id, listOf(EntryEdit.SetField("Title", title, null))))
    }.save

    private fun vault(bytes: ByteArray) = Vault.open(bytes, Credentials("demopass".toByteArray(), null), null)
    private fun titles(bytes: ByteArray) = vault(bytes).entries("", SearchOptions()).map { it.title }.toSet()
    private fun elsewhere(bytes: ByteArray, title: String) = vault(bytes).run {
        val id = apply(Command.AddEntry(info().rootGroupId), now()).createdId!!
        apply(Command.EditEntry(id, listOf(EntryEdit.SetField("Title", title, null))), now())
        save(SaveOptions(true, true), null)
    }

    @Test
    fun opensSavesAndIsListed() = runBlocking {
        val file = put()
        val session = open(address(file))
        assertEquals("OneDrive", session.database.provider)
        assertEquals(file.name, session.database.name)
        assertEquals(SaveOutcome.Saved(false), session.add("From phone"))
        assertTrue("From phone" in titles(file.bytes!!))
        assertTrue(titles(small).all { it in titles(file.bytes!!) })
        assertEquals(session.database.uri, Core.recents.lastUsed()?.uri)
        assertFalse(Core.recents.isLent(session.database))
        assertTrue(drive.databases(account).any { it.id == file.id })
    }

    /** The case where the OneDrive app makes a second file: here both changes end in the one file. */
    @Test
    fun opensAndSavesWhatSomeoneElseShares() = runBlocking {
        val node = web.share("shared-${System.nanoTime()}.kdbx", small)
        val session = open(drive.address(account, drive.databases(account).first { it.name == node.name }))
        assertEquals(SaveOutcome.Saved(false), session.add("Into theirs"))
        assertTrue("Into theirs" in titles(node.bytes!!))
        Core.sessions.lock()
        // The address in the list of databases still leads there.
        open(Core.recents.items.value.first { it.name == node.name }.uri)
        Unit
    }

    @Test
    fun aChangeInTheLastMomentIsMergedAndNeverReplaced() = runBlocking {
        val file = put()
        val session = open(address(file))
        web.change(file.id, elsewhere(file.bytes!!, "Before"))
        assertEquals(SaveOutcome.Saved(true), session.add("Mine"))
        assertTrue(titles(file.bytes!!).containsAll(setOf("Before", "Mine")))
        // After our look at the file and before our upload begins.
        val uploads = web.log.count { "createUploadSession" in it }
        web.beforeUpload = { web.change(file.id, elsewhere(file.bytes!!, "Between")) }
        assertEquals(SaveOutcome.Saved(true), session.add("Mine too"))
        assertEquals(uploads + 2, web.log.count { "createUploadSession" in it })
        assertTrue(titles(file.bytes!!).containsAll(setOf("Before", "Mine", "Between", "Mine too")))
        assertTrue(session.read { it.entries("", SearchOptions()).any { entry -> entry.title == "Between" } })
        assertEquals(1, web.nodes.values.count { it.name == file.name })
    }

    @Test
    fun opensAndKeepsChangesWithoutAConnection() = runBlocking {
        val file = put()
        val uri = address(file)
        open(uri)
        Core.sessions.lock()
        web.offline = true
        val session = open(uri)
        assertEquals(CloudState.OFFLINE, drive.state(uri))
        assertEquals(SaveOutcome.Kept(Failure.OFFLINE), session.add("On the train"))
        Core.sessions.lock()
        web.offline = false
        web.change(file.id, elsewhere(file.bytes!!, "At home"))
        val again = open(uri)
        withTimeout(20_000) { while (again.saveState.value != SaveState.Clean || "On the train" !in titles(file.bytes!!)) delay(50) }
        assertEquals(CloudState.FRESH, drive.state(uri))
        assertTrue(titles(file.bytes!!).containsAll(setOf("On the train", "At home")))
    }

    /** The way back into the account may be in the database itself. */
    @Test
    fun opensAlsoWhenOneDriveWantsANewSignIn() = runBlocking {
        val file = put()
        val uri = address(file)
        open(uri)
        Core.sessions.lock()
        web.signedOut = true
        web.expireAccess()
        val session = open(uri)
        assertEquals(CloudState.SIGN_IN, drive.state(uri))
        assertEquals(SaveOutcome.Kept(Failure.SIGN_IN), session.add("While out"))
        signInByHand()
        assertEquals(1, drive.accounts.value.size)
        assertTrue(session.save() is SaveOutcome.Saved)
        assertTrue("While out" in titles(file.bytes!!))
    }

    @Test
    fun aLostLastAnswerIsStillASave() = runBlocking {
        val file = put()
        val session = open(address(file))
        web.losesLastAnswer = true
        assertEquals(SaveOutcome.Saved(false), session.add("Once"))
        assertEquals(1, vault(file.bytes!!).entries("", SearchOptions()).count { it.title == "Once" })
    }

    @Test
    fun makesANewDatabaseAndReplacesNone() = runBlocking {
        val uri = drive.create(account, null, "New-${System.nanoTime()}.kdbx")
        val made = Core.sessions.create(uri, "Mine", UnlockInput("demopass".toByteArray(), null)) as UnlockOutcome.Opened
        assertEquals(SaveOutcome.Saved(false), made.session.add("First"))
        assertTrue("First" in titles(web.nodes.getValue(uri.lastPathSegment!!).bytes!!))
        val file = put()
        val refused = Core.sessions.create(address(file), "Mine", UnlockInput("demopass".toByteArray(), null))
        assertEquals(UnlockOutcome.Failed(Failure.CONFLICT), refused)
        assertEquals(1, file.version)
    }

    @Test
    fun forgettingLeavesNothingAndTokensAreSealed() = runBlocking {
        val uri = address(put())
        open(uri)
        val files = File(folder, "files")
        assertNotEquals(0, files.list()!!.size)
        val accounts = File(folder, "accounts").readBytes().toString(Charsets.ISO_8859_1)
        assertFalse("refresh" in accounts || "Test Person" in accounts)
        // A new process reads the same accounts.
        val again = OneDrive(folder, KeystoreSealer("cloud-test"), web, login())
        assertEquals(drive.accounts.value, again.accounts.value)
        Core.sessions.lock()
        Core.recents.forget(Core.recents.items.value.single().id)
        assertEquals(0, files.list()!!.size)
        drive.signOut(account)
        assertFalse(File(folder, "accounts").exists())
    }

    @Test
    fun anAnswerNobodyAskedForChangesNothing() = runBlocking {
        val before = drive.accounts.value
        drive.answered(Uri.parse("msauth://app.test/x?code=the-code&state=made-up"))
        drive.answered(Uri.parse("msauth://app.test/x"))
        assertEquals(before, drive.accounts.value)
        assertEquals(SignInState.Idle, drive.signIn.value)
        assertTrue(drive.startSignIn().dataString!!.startsWith("https://login.microsoftonline.com/"))
        drive.signInSeen()
    }

    private companion object {
        val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
        val folder = File(context.noBackupFilesDir, "test-onedrive").apply { deleteRecursively() }
        val web = FakeGraph()
        val small = InstrumentationRegistry.getInstrumentation().context.assets
            .open("k40_aeskdf10_aes_pw.kdbx").use { it.readBytes() }

        fun login() = MicrosoftSignIn(web, "client", "msauth://app.test/hash")
        val service = OneDrive(folder, KeystoreSealer("cloud-test"), web, login()).also { Core.start(context, listOf<Cloud>(it)) }
    }
}
