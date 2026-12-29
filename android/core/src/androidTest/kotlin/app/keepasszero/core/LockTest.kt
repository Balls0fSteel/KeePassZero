package app.keepasszero.core

import androidx.test.runner.lifecycle.Stage
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import android.app.Activity
import android.content.Intent
import android.content.pm.ActivityInfo
import android.os.ParcelFileDescriptor
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.keepasszero.core.Bench.Companion.small
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Locking by itself, the clipboard, the list and the settings, on the real [Core]. */
@RunWith(AndroidJUnit4::class)
class LockTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val core = Core.start(Bench.context)
    private val file = MisbehavingProvider.put("lock.kdbx", small)

    @After
    fun clean() = runBlocking {
        core.sessions.lock()
        core.settings.update { Settings() }
        core.recents.items.value.forEach { core.recents.forget(it.id) }
        MisbehavingProvider.files.clear()
    }

    private suspend fun open(): Session {
        val input = UnlockInput(Bench.PASSWORD.toByteArray(), null)
        return (core.sessions.unlock(core.recents.add(file.uri), input) as UnlockOutcome.Opened).session
    }

    private fun isOpen() = core.sessions.state.value is SessionState.Open

    /** By itself, and soon; a busy computer runs the emulator late. */
    private suspend fun assertLocks() {
        val locked = withTimeoutOrNull(10_000) { core.sessions.state.first { it !is SessionState.Open } }
        assertTrue("still open", locked != null)
    }

    private fun start(which: Class<out Activity>): Activity =
        instrumentation.startActivitySync(Intent(Bench.context, which).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))

    private fun shell(command: String) =
        ParcelFileDescriptor.AutoCloseInputStream(instrumentation.uiAutomation.executeShellCommand(command))
            .use { it.readBytes() }

    private fun isInFront(): Boolean {
        var front = false
        instrumentation.runOnMainSync {
            front = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(Stage.RESUMED).isNotEmpty()
        }
        return front
    }

    private fun home() = shell("input keyevent KEYCODE_HOME")

    @Test
    fun startIsHarmlessTwice() {
        val sessions = Core.sessions
        assertSame(Core, Core.start(Bench.context))
        assertSame(sessions, Core.sessions)
    }

    @Test
    fun atOnceInTheBackgroundUnlessWeComeBack() = runBlocking {
        core.settings.update { it.copy(lockAfterSeconds = 0) }
        val activity = start(EmptyActivity::class.java)
        open()
        // Another screen of ours and a rotation are not leaving.
        val other = start(OtherActivity::class.java)
        delay(500)
        assertTrue(isOpen())
        instrumentation.runOnMainSync { other.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE }
        delay(1500)
        assertTrue(isOpen())

        core.sessions.expectReturn()
        home()
        delay(2000)
        assertTrue(isOpen())
        // Brings the task back as it was.
        Bench.context.startActivity(Intent(Bench.context, EmptyActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        // Android 9 holds back a start for a few seconds after Home.
        withTimeout(15_000) { while (!isInFront()) delay(100) }
        assertTrue(isOpen())
        // Used up by the return.
        home()
        assertLocks()
        activity.finish()
        other.finish()
    }

    @Test
    fun afterTheSetTimeInTheBackground() = runBlocking {
        core.settings.update { it.copy(lockAfterSeconds = 4) }
        val activity = start(EmptyActivity::class.java)
        val session = open()
        home()
        delay(1500)
        assertTrue(isOpen())
        assertLocks()
        assertTrue(runCatching { session.read { it.info() } }.isFailure)
        activity.finish()
    }

    @Test
    fun screenOffLocksAlsoWhenAReturnIsExpected() = runBlocking {
        core.settings.update { it.copy(lockAfterSeconds = 600) }
        val activity = start(EmptyActivity::class.java)
        open()
        core.sessions.expectReturn()
        shell("input keyevent KEYCODE_SLEEP")
        try {
            assertLocks()
        } finally {
            shell("input keyevent KEYCODE_WAKEUP")
            shell("wm dismiss-keyguard")
        }
        activity.finish()
    }

    @Test
    fun clipboardIsMarkedAndCleared() = runBlocking {
        core.settings.update { it.copy(clipboardSeconds = 3) }
        val activity = start(EmptyActivity::class.java)
        delay(1000)
        val board = Bench.context.getSystemService(android.content.ClipboardManager::class.java)
        core.clipboard.copy("secret value".toByteArray())
        assertTrue(board.primaryClipDescription!!.extras.getBoolean("android.content.extra.IS_SENSITIVE"))
        assertEquals("secret value", board.primaryClip!!.getItemAt(0).text.toString())
        delay(4000)
        assertNull(board.primaryClip)

        // Somebody else's text stays.
        core.clipboard.copy("secret value".toByteArray())
        board.setPrimaryClip(android.content.ClipData.newPlainText("", "theirs"))
        delay(4000)
        assertEquals("theirs", board.primaryClip!!.getItemAt(0).text.toString())

        // From the background it goes too.
        core.clipboard.copy("secret value".toByteArray())
        home()
        delay(5000)
        start(OtherActivity::class.java).also { delay(1000); assertNull(board.primaryClip); it.finish() }
        activity.finish()
    }

    @Test
    fun theJobClearsTheClipboardWhenOurTimersStandStill() = runBlocking {
        core.settings.update { it.copy(clipboardSeconds = 600) }
        val activity = start(EmptyActivity::class.java)
        delay(1000)
        core.clipboard.copy("secret value".toByteArray())
        val board = Bench.context.getSystemService(android.content.ClipboardManager::class.java)
        assertTrue(board.hasPrimaryClip())
        shell("cmd jobscheduler run -f ${Bench.context.packageName} ${Wakeups.CLIPBOARD}")
        delay(2000)
        assertFalse(board.hasPrimaryClip())
        activity.finish()
    }

    @Test
    fun listAndSettingsSurviveARestart() = runBlocking {
        val key = MisbehavingProvider.put("k.keyx", ByteArray(4))
        val session = open()
        val id = session.database.id
        core.recents.setKeyFile(id, key.uri)
        val bench = Bench()
        val other = MisbehavingProvider.put("other.kdbx", small)
        bench.recents.opened(bench.recents.add(file.uri).id)
        bench.recents.opened(bench.recents.add(other.uri).id)
        bench.recents.setKeyFile(id, key.uri)
        assertEquals(id, bench.recents.add(file.uri).id)
        val again = bench.restart()
        assertEquals(listOf(file.uri, other.uri), again.recents.items.value.map { it.uri })
        assertEquals(key.uri, again.recents.items.value.first().keyFile)
        again.settings.update { it.copy(rememberDatabases = false, quickUnlockDays = 3) }
        again.recents.add(other.uri)
        assertEquals(3, PrefsSettings(Bench.context).current.value.quickUnlockDays)
        val last = again.restart()
        assertTrue(last.recents.items.value.isEmpty())
        bench.folder.deleteRecursively()
        Unit
    }

    @Test
    fun accessIsGivenUpOnlyWhenTheListIsKnown() = runBlocking {
        val key = MisbehavingProvider.put("k.keyx", ByteArray(4)).uri
        val stray = MisbehavingProvider.put("stray.keyx", ByteArray(4)).uri
        val bench = Bench()
        bench.recents.add(file.uri)
        val granted = listOf(file.uri, key, stray)
        // A first start, or a list that is gone.
        assertTrue(bench.recents.unlisted(granted).isEmpty())
        bench.recents.setKeyFile(bench.recents.items.value.single().id, key)
        val again = bench.restart().recents
        assertEquals(listOf(stray), again.unlisted(granted))
        again.use(stray)
        assertTrue(again.unlisted(granted).isEmpty())
        java.io.File(bench.folder, "recents.json").writeText("[{")
        val broken = bench.restart()
        assertTrue(broken.recents.items.value.isEmpty())
        assertTrue(broken.recents.unlisted(granted).isEmpty())
        broken.settings.update { it.copy(rememberDatabases = false) }
        assertEquals(granted, broken.recents.unlisted(granted))
        broken.settings.update { it.copy(rememberDatabases = true) }
        bench.folder.deleteRecursively()
        Unit
    }

    @Test
    fun notRememberingForgetsTheListAndForgettingKeepsWhatIsUnsaved() = runBlocking {
        val session = open()
        val id = session.database.id
        file.offline = true
        session.add("Unsaved")
        core.recents.forget(id)
        assertFalse(isOpen())
        assertTrue(core.backups.list(id).any { it.unsaved })
        assertTrue(core.recents.items.value.isEmpty())
        file.offline = false
        // Picked again, it is found.
        val again = open()
        assertTrue("Unsaved" in again.read { Bench.titles(it) })
        again.settled()
        val folder = java.io.File(Bench.context.noBackupFilesDir, "copies/$id")
        fun checkpoints() = folder.list()!!.count { it.startsWith("checkpoint") }
        assertEquals(1, checkpoints())
        core.settings.update { it.copy(rememberDatabases = false) }
        assertTrue(core.recents.items.value.isEmpty())
        assertTrue(isOpen())
        core.settings.update { it.copy(rememberDatabases = true) }
        core.sessions.lock()
        core.recents.add(file.uri)
        core.recents.forget(id)
        assertEquals(0, checkpoints())
        Unit
    }
}
