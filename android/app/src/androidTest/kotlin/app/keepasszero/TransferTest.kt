package app.keepasszero

import android.net.Uri
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import app.keepasszero.core.Core
import app.keepasszero.core.CoreServices
import app.keepasszero.core.Failure
import app.keepasszero.core.Session
import app.keepasszero.core.SessionState
import app.keepasszero.core.Sessions
import app.keepasszero.core.StorageException
import app.keepasszero.ffi.EntryEdit
import app.keepasszero.ffi.MergeReport
import app.keepasszero.ffi.SearchOptions
import app.keepasszero.ffi.Vault
import app.keepasszero.pages.BrowsePage
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.util.regex.Pattern

/** Password health, import, and the CSV export. Made-up data only. */
class TransferTest {
    private val phone = Phone()

    @Before
    fun fresh() {
        phone.reset()
        removeExports()
    }

    @After
    fun tidy() {
        phone.reset()
        removeExports()
    }

    private fun removeExports() = phone.shell("find /sdcard/Download -name KeePassZero*.csv -delete")

    private fun exports() = phone.shell("find /sdcard/Download -name KeePassZero*.csv").trim()

    private fun create(fill: (Vault, String) -> Unit) = phone.create("Transfer", "pw") { fill(it, it.info().rootGroupId) }

    private fun Vault.login(root: String, title: String, password: String, vararg more: EntryEdit) =
        addEntry(root, mapOf("Title" to title, "UserName" to "ann", "Password" to password), *more)

    private fun line(section: String, title: String): BySelector = By.res("health:$section").hasDescendant(By.text(title))

    private val saveButton = By.pkg(Pattern.compile(".*documentsui.*")).text(Pattern.compile("save", Pattern.CASE_INSENSITIVE))

    @Test
    fun healthShowsWhatIsWrongAndAnEntryCanBeLeftOut() = with(phone) {
        val file = create { vault, root ->
            vault.login(root, "Mail", STRONG)
            vault.login(root, "Shop", STRONG)
            vault.login(root, "Router", "qwerty")
            vault.login(root, "Library", "vK7#qLz9!mWx2\$RtB4", EntryEdit.SetExpiry(AT))
            vault.login(root, "Ticket", "Jh3?pWs8!cNd5\$YfG6", EntryEdit.SetExpiry(System.currentTimeMillis() / 1000 + 10 * 86_400))
        }
        open(file, "pw")
        menu(R.string.health)
        find(line("reused", "Mail"))
        find(line("reused", "Shop"))
        find(By.text(text(R.string.health_local)))
        scrollTo(line("weak", "Router"))
        scrollTo(line("expired", "Library"))
        scrollTo(line("soon", "Ticket"))

        // There and back again: the page is where it was.
        tap(line("soon", "Ticket"))
        find(By.res("entry_page"))
        press(R.string.back)
        find(line("soon", "Ticket"))

        device.findObject(By.res("health")).scroll(androidx.test.uiautomator.Direction.UP, 5f)
        press(By.desc(text(R.string.more_for, "Mail")), R.string.health_leave_out)
        // Shop shares its password with no checked entry any more.
        assertTrue(gone(By.res("health:reused")))
        scrollTo(line("off", "Mail"))
        waitSaved()
        inFile(file, "pw") {
            val report = it.health(AT, 30u)
            assertEquals(listOf("Mail"), report.excluded.map { left -> left.title })
        }
        press(By.desc(text(R.string.more_for, "Mail")), R.string.health_take_back)
        assertTrue(gone(By.res("health:off")))
        waitSaved()
        inFile(file, "pw") { assertTrue(it.health(AT, 30u).excluded.isEmpty()) }
    }

    private fun press(button: BySelector, item: Int) = with(phone) {
        scrollAndTap(button)
        tap(item)
    }

    @Test
    fun expiringListsTheNextThirtyDays() = with(phone) {
        val now = System.currentTimeMillis() / 1000
        open(create { vault, root ->
            vault.login(root, "Ticket", STRONG, EntryEdit.SetExpiry(now + 25 * 86_400))
            vault.login(root, "Permit", STRONG, EntryEdit.SetExpiry(now + 40 * 86_400))
        }, "pw")
        find(By.text(text(R.string.favorites)))
        repeat(4) {
            if (!has(By.text(text(R.string.expiring)), 500)) {
                val chip = find(By.text(text(R.string.one_time_codes))).visibleCenter
                device.swipe(chip.x, chip.y, 50, chip.y, 30)
            }
        }
        // The row still glides after the swipe.
        device.waitForIdle()
        Thread.sleep(500)
        tap(R.string.expiring)
        find(By.res("entry").hasDescendant(By.text("Ticket")))
        assertTrue(gone(By.res("entry").hasDescendant(By.text("Permit"))))
    }

    @Test
    fun healthWithoutProblemsSaysSo() = with(phone) {
        open(create { vault, root -> vault.login(root, "Mail", STRONG) }, "pw")
        menu(R.string.health)
        find(By.text(text(R.string.health_none)))
        find(By.text(context.resources.getQuantityString(R.plurals.health_checked, 1, 1)))
        Unit
    }

    @Test
    fun anImportShowsWhatItDoesAndSkipsWhatIsHere() = with(phone) {
        fun counted(id: Int, count: Int) = By.text(context.resources.getQuantityString(id, count, count))
        val file = create { vault, root -> vault.login(root, "Mail", STRONG) }
        val csv = file("passwords.csv").apply { writeText(CSV) }
        open(file, "pw")
        choosing(csv) { databaseMenu(R.string.import_file) }
        find(counted(R.plurals.import_entries, 2))
        find(counted(R.plurals.import_codes, 1))
        // Nothing has changed yet, and leaving here changes nothing.
        press(R.string.cancel)
        find(By.res("entries"))
        inFile(file, "pw") { assertEquals(1, it.entries("", SearchOptions()).size) }

        choosing(csv) { databaseMenu(R.string.import_file) }
        tap(By.res("import"))
        find(counted(R.plurals.import_done, 2), Phone.LONG)
        find(By.text(text(R.string.import_delete_file)))
        waitSaved()
        inFile(file, "pw") {
            assertEquals("Imported", it.entry(it.titled("Forum").id).groupPath.last())
            assertEquals("secret, with a comma", it.reveal(it.titled("Forum").id, "Password").decodeToString())
            assertTrue(it.titled("Cinema").hasOtp)
        }
        tap(R.string.done)
        find(By.text("Imported"))

        // The same file again: all of it is here.
        choosing(csv) { databaseMenu(R.string.import_file) }
        find(By.text(text(R.string.import_all_here)))
        assertFalse(find(By.res("import")).isEnabled)
        press(R.string.cancel)

        // And one new entry beside the known ones.
        csv.appendText("Station,https://station.example,ann,third secret,\n")
        choosing(csv) { databaseMenu(R.string.import_file) }
        find(counted(R.plurals.import_here, 2))
        tap(By.res("import"))
        find(counted(R.plurals.import_done, 1), Phone.LONG)
        waitSaved()
        tap(R.string.done)
        // One step takes the whole import back.
        menu(R.string.undo)
        device.waitForIdle()
        Thread.sleep(500)
        waitSaved()
        inFile(file, "pw") { assertEquals(3, it.entries("", SearchOptions()).size) }
    }

    @Test
    fun aFileThatIsNoExportIsRefused() = with(phone) {
        val file = create { vault, root -> vault.login(root, "Mail", STRONG) }
        open(file, "pw")
        choosing(file("letter.txt").apply { writeText("Dear reader,\nnothing to see here.\n") }) { databaseMenu(R.string.import_file) }
        find(By.text(text(R.string.import_not_recognized)))
        tap(R.string.ok)
        find(By.res("entries"))
        choosing(file("locked.json").apply { writeText("{\"encrypted\": true}") }) { databaseMenu(R.string.import_file) }
        find(By.text(text(R.string.import_encrypted)))
        tap(R.string.ok)
        choosing(file("gone.csv")) { databaseMenu(R.string.import_file) }
        find(By.text(text(R.string.import_unreadable)))
        Unit
    }

    @Test
    fun aLockEndsAnImport() = with(phone) {
        val file = create { vault, root -> vault.login(root, "Mail", STRONG) }
        open(file, "pw")
        choosing(file("passwords.csv").apply { writeText(CSV) }) { databaseMenu(R.string.import_file) }
        find(By.res("import"))
        press(R.string.lock)
        find(field(R.string.master_password))
        assertTrue(isLocked)
        assertNull(device.findObject(By.res("import_page")))
        inFile(file, "pw") { assertEquals(1, it.entries("", SearchOptions()).size) }
    }

    @Test
    fun anotherCopyIsMergedAfterAQuestion() = with(phone) {
        val file = create { vault, root -> vault.login(root, "Mail", STRONG) }
        val copy = file("Copy.kdbx")
        inFile(file, "pw") {
            it.addEntry(it.info().rootGroupId, mapOf("Title" to "From the laptop"))
            copy.writeBytes(it.save(app.keepasszero.ffi.SaveOptions(), null))
        }
        val theirs = copy.readBytes()
        open(file, "pw")
        databaseMenu(R.string.merge_file)
        find(By.text(text(R.string.merge_text)))
        tap(R.string.cancel)
        press(R.string.back)
        fun merge(from: java.io.File) {
            databaseMenu(R.string.merge_file)
            choosing(from) { tap(R.string.merge_choose) }
        }
        merge(copy)
        find(By.text(text(R.string.merge_done, 1, 0, 0, 0)), Phone.LONG)
        find(By.res("entry").hasDescendant(By.text("From the laptop")))
        waitSaved()
        inFile(file, "pw") { it.titled("From the laptop") }
        assertTrue(theirs.contentEquals(copy.readBytes()))

        merge(copy)
        find(By.text(text(R.string.merge_nothing)), Phone.LONG)

        val before = file.readBytes()
        merge(phone.create("Other key", "another") { })
        find(By.text(text(R.string.merge_other_key)), Phone.LONG)
        tap(R.string.ok)
        merge(phone.create("Other database", "pw") { })
        find(By.text(text(R.string.merge_refused)), Phone.LONG)
        tap(R.string.ok)
        assertTrue(before.contentEquals(file.readBytes()))
    }

    @Test
    fun aRecoveredDatabaseIsNotMerged() = with(phone) {
        val file = create { vault, root -> vault.login(root, "Mail", STRONG) }
        open(file, "pw")
        press(R.string.lock)
        file.writeBytes(file.readBytes().let { it.copyOf(it.size / 2) })
        find(field(R.string.master_password))
        unlock("pw")
        find(By.text(text(R.string.save_repairs)), Phone.LONG)
        menu(R.string.database)
        scrollTo(By.text(text(R.string.merge_file)))
        assertFalse(find(By.clickable(true).hasDescendant(By.text(text(R.string.merge_file)))).isEnabled)
    }

    /** The clipboard of the app in front can be read, so this sees what another app would get. */
    @Test
    fun theGeneratorCopiesWithoutAnEntry() = with(phone) {
        val file = create { vault, root -> vault.login(root, "Mail", STRONG) }
        val before = file.readBytes()
        Core.settings.update { it.copy(clipboardSeconds = 5) }
        open(file, "pw")
        menu(R.string.password_generator)
        val made = find(By.res("generated")).text
        scrollAndTap(By.text(text(R.string.copy_password)))
        find(By.res("entries"))
        val clipboard = context.getSystemService(android.content.ClipboardManager::class.java)
        val clip = clipboard.primaryClip
        assertTrue(clip?.getItemAt(0)?.text?.toString() == made)
        assertTrue(clip!!.description.extras.getBoolean("android.content.extra.IS_SENSITIVE"))
        Thread.sleep(7_000)
        assertFalse(clipboard.hasPrimaryClip())
        assertTrue(before.contentEquals(file.readBytes()))

        menu(R.string.password_generator)
        find(By.res("generated"))
        instrumentationLock()
        assertTrue(gone(By.res("generated")))
        assertTrue(isLocked)
    }

    /** The answer of a slow provider that comes after a lock is nothing for the next database. */
    @Test
    fun aLateMergeSaysNothingOverAnotherDatabase() = with(phone) {
        open(create { vault, root -> vault.login(root, "Mail", STRONG) }, "pw")
        val real = session()
        val answer = CompletableDeferred<MergeReport>()
        val first = object : Session by real {
            override suspend fun merge(from: Uri) = answer.await()
        }
        val second = object : Session by real {}
        val states = MutableStateFlow<SessionState>(SessionState.Open(first))
        val core = object : CoreServices by Core {
            override val sessions = object : Sessions by Core.sessions {
                override val state = states
            }
        }
        fun <T> onMain(block: () -> T): T {
            var result: Result<T>? = null
            InstrumentationRegistry.getInstrumentation().runOnMainSync { result = runCatching(block) }
            return result!!.getOrThrow()
        }
        val app = onMain { AppModel(core, CoroutineScope(Dispatchers.Default)) }
        fun waitFor(shown: Session) {
            val end = System.currentTimeMillis() + Phone.WAIT
            while (onMain { app.session } !== shown) check(System.currentTimeMillis() < end)
        }
        waitFor(first)
        onMain { (app.pages.first() as BrowsePage).merge(Uri.EMPTY) }
        states.value = SessionState.Open(second)
        waitFor(second)
        answer.completeExceptionally(StorageException(Failure.OFFLINE))
        Thread.sleep(500)
        assertNull(onMain { app.problem })
    }

    private fun instrumentationLock() = InstrumentationRegistry.getInstrumentation()
        .runOnMainSync { Core.sessions.lock() }

    /** Through the system's own file windows, out and in again. */
    @Test
    fun anExportIsWrittenOnlyAfterTheWarning() = with(phone) {
        open(create { vault, root -> vault.login(root, "Mail", "secret, with a comma") }, "pw")
        databaseMenu(R.string.export_csv)
        find(By.text(text(R.string.export_text)))
        tap(R.string.cancel)
        assertTrue(gone(By.text(text(R.string.export_text))))
        assertFalse(has(saveButton, 1_000))
        press(R.string.back)
        find(By.res("entries"))
        assertEquals("", exports())

        databaseMenu(R.string.export_csv)
        tap(R.string.export_confirm)
        tap(saveButton)
        find(By.text(text(R.string.export_done)), Phone.LONG)
        assertFalse(isLocked)
        assertTrue(exports().endsWith("/KeePassZero export.csv"))
        val csv = shell("find /sdcard/Download -name KeePassZero*.csv -exec cat {} ;")
        assertTrue("Mail" in csv && "ann" in csv && "\"secret, with a comma\"" in csv)

        databaseMenu(R.string.import_file)
        tap(By.textStartsWith("KeePassZero export").pkg(Pattern.compile(".*documentsui.*")))
        find(By.text(text(R.string.import_all_here)), Phone.LONG)
        assertFalse(isLocked)
    }

    /** The menu of a list with an entry beside it, on a tablet that is then turned. */
    @Test
    fun anExportSurvivesATurnFromTwoPanesToOne() = with(phone) {
        shell("wm size 1600x2560")
        shell("wm density 400")
        // A turn can get lost while the new screen size settles.
        repeat(5) {
            if (device.displayWidth < device.displayHeight) device.setOrientationLeft()
            Thread.sleep(1_000)
        }
        open(create { vault, root -> vault.login(root, "Mail", STRONG) }, "pw")
        openEntry("Mail")
        // The list is still there: two panes.
        find(By.res("entries"))
        device.waitForIdle()
        device.findObjects(By.desc(text(R.string.more))).minBy { it.visibleCenter.x }.click()
        scrollAndTap(By.text(text(R.string.database)))
        scrollAndTap(By.text(text(R.string.export_csv)))
        tap(R.string.export_confirm)
        find(saveButton)
        device.setOrientationNatural()
        device.waitForIdle()
        tap(saveButton)
        find(By.text(text(R.string.export_done)), Phone.LONG)
        assertTrue(exports().endsWith("/KeePassZero export.csv"))
    }

    private companion object {
        const val STRONG = "Zr4!nTq8?bXe6\$LmP2"
        const val CSV = "name,url,username,password,totp\n" +
            "Forum,https://forum.example,ann,\"secret, with a comma\",\n" +
            "Cinema,https://cinema.example,ann,another secret,GEZDGNBVGY3TQOJQ\n"
    }
}
