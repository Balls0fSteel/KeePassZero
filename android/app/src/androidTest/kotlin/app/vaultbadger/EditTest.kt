package app.vaultbadger

import app.keepasszero.MainActivity
import android.app.Activity
import android.content.Intent
import android.net.Uri
import androidx.lifecycle.ViewModelProvider
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.runner.lifecycle.ActivityLifecycleMonitorRegistry
import androidx.test.runner.lifecycle.Stage
import androidx.test.uiautomator.By
import androidx.test.uiautomator.Until
import app.vaultbadger.core.Core
import app.vaultbadger.core.SaveState
import app.vaultbadger.core.SessionState
import app.vaultbadger.ffi.CipherKind
import app.vaultbadger.ffi.Command
import app.vaultbadger.ffi.EntryEdit
import app.vaultbadger.ffi.KdfSettings
import app.vaultbadger.ffi.SearchOptions
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Changing a database through the screens, then reading the file without them. */
class EditTest {
    private val phone = Phone()

    @Before
    fun fresh() = phone.reset()

    @After
    fun tidy() = phone.reset()

    private fun simple(fill: (app.vaultbadger.ffi.Vault, String) -> Unit = { v, root ->
        v.addEntry(root, mapOf("Title" to "Mail", "UserName" to "ann", "Password" to "first"))
    }) = phone.create("Edits", "pw") { fill(it, it.info().rootGroupId) }

    @Test
    fun anEditIsSavedAndTheOldVersionKept() = with(phone) {
        val file = simple()
        open(file, "pw")
        openEntry("Mail")
        press(R.string.edit)
        type("edit_password", "second one")
        tap(R.string.save)
        find(By.res("entry_page"))
        find(By.textContains(text(R.string.saved)), Phone.LONG)
        waitSaved()
        inFile(file, "pw") {
            val entry = it.titled("Mail")
            assertEquals("second one", it.reveal(entry.id, "Password").decodeToString())
            assertEquals("ann", entry.userName)
            assertEquals("first", it.revealHistory(entry.id, 0u, "Password").decodeToString())
        }
        // And back again through the history page.
        scrollAndTap(By.text(text(R.string.history)))
        tap(By.res("version"))
        tap(R.string.restore_version)
        find(By.text(text(R.string.version_restored)))
        waitSaved()
        inFile(file, "pw") { assertEquals("first", it.reveal(it.titled("Mail").id, "Password").decodeToString()) }
    }

    @Test
    fun aPasswordInsideAnAddressSurvivesAnEdit() = with(phone) {
        val file = simple { v, root ->
            v.addEntry(root, mapOf("Title" to "Nas", "URL" to "https://bob:s3cret@nas.example/x")) // made up; privacy-check: allow
        }
        open(file, "pw")
        openEntry("Nas")
        press(R.string.edit)
        type("edit_url", "https://bob:s3cret@nas.example/x1") // made up; privacy-check: allow
        tap(R.string.save)
        find(By.res("entry_page"))
        waitSaved()
        inFile(file, "pw") {
            assertEquals("https://bob:s3cret@nas.example/x1", it.reveal(it.titled("Nas").id, "URL").decodeToString()) // made up; privacy-check: allow
        }
        press(R.string.edit)
        find(By.text("https://bob:s3cret@nas.example/x1")) // made up; privacy-check: allow
        Unit
    }

    /** As after the app was swiped away or ended behind another one: the activity is new, nothing locked. */
    @Test
    fun anEditSurvivesTheEndOfTheScreen() = with(phone) {
        val file = simple()
        open(file, "pw")
        openEntry("Mail")
        press(R.string.edit)
        type("edit_password", "typed only")
        home()
        val end = System.currentTimeMillis() + Phone.LONG
        while (!session().hasDraft) {
            check(System.currentTimeMillis() < end) { "no draft" }
            Thread.sleep(50)
        }
        start()
        find(By.text(text(R.string.edit_waits_title)))
        tap(R.string.edit_waits_save)
        waitSaved()
        inFile(file, "pw") { assertEquals("typed only", it.reveal(it.titled("Mail").id, "Password").decodeToString()) }
    }

    /** The app left while the save waited for its turn: what was kept aside is no unfinished edit after it. */
    @Test
    fun aSaveInTheBackgroundLeavesNoDraft() = with(phone) {
        val file = simple()
        open(file, "pw")
        openEntry("Mail")
        press(R.string.edit)
        type("edit_password", "saved behind")
        val turn = CountDownLatch(1)
        val busy = CoroutineScope(Dispatchers.IO).launch { session().edit { turn.await(60, TimeUnit.SECONDS); emptyList() } }
        try {
            tap(R.string.save)
            home()
            val end = System.currentTimeMillis() + Phone.LONG
            while (!session().hasDraft) {
                check(System.currentTimeMillis() < end) { "no draft" }
                Thread.sleep(50)
            }
        } finally {
            turn.countDown()
        }
        runBlocking { busy.join() }
        val end = System.currentTimeMillis() + Phone.LONG
        while (session().hasDraft && System.currentTimeMillis() < end) Thread.sleep(50)
        assertFalse(session().hasDraft)
        waitSaved()
        inFile(file, "pw") { assertEquals("saved behind", it.reveal(it.titled("Mail").id, "Password").decodeToString()) }
    }

    /** The database locked behind the file window: a file for an entry is not opened as a database. */
    @Test
    fun aFileChosenAfterALockIsNotTakenForADatabase() = with(phone) {
        open(simple(), "pw")
        openEntry("Mail")
        press(R.string.edit)
        find(By.res("edit_password"))
        val picture = file("picture.jpg").apply { writeText("no database") }
        // The window is asked for, then the lock comes, then its answer.
        InstrumentationRegistry.getInstrumentation().runOnMainSync {
            val activity = ActivityLifecycleMonitorRegistry.getInstance().getActivitiesInStage(Stage.RESUMED).first() as MainActivity
            val model = ViewModelProvider(activity)[AppModel::class.java]
            model.fileWindow = FileWindow(FileWindow.Kind.USE, model.pages.last())
            model.lock()
            MainActivity::class.java.getDeclaredMethod("onActivityResult", Int::class.java, Int::class.java, Intent::class.java)
                .apply { isAccessible = true }
                .invoke(activity, 1, Activity.RESULT_OK, Intent().setData(Uri.fromFile(picture)))
        }
        find(By.text(text(R.string.file_not_used)))
        assertTrue(Core.recents.items.value.none { it.uri == Uri.fromFile(picture) })
    }

    @Test
    fun turningThePhoneKeepsADialog() = with(phone) {
        open(simple(), "pw")
        menu(R.string.new_group)
        find(By.clazz("android.widget.EditText")).text = "Travel"
        device.setOrientationLeft()
        try {
            find(By.clazz("android.widget.EditText").text("Travel"))
        } finally {
            device.setOrientationNatural()
        }
        Unit
    }

    @Test
    fun anAddressOfAnAppNamesTheApp() = with(phone) {
        open(simple { v, root -> v.addEntry(root, mapOf("Title" to "Shop", "URL" to "androidapp://com.example.shop")) }, "pw")
        openEntry("Shop")
        find(By.text("com.example.shop"))
        find(By.text(text(R.string.app)))
        assertFalse(has(By.textContains("androidapp"), 500))
    }

    /** Save was tapped, but something else held the file: the edit was in nothing yet. */
    @Test
    fun aSaveThatALockOvertakesIsOfferedAfterUnlocking() = with(phone) {
        val file = simple()
        open(file, "pw")
        openEntry("Mail")
        press(R.string.edit)
        type("edit_password", "second one")
        val session = (Core.sessions.state.value as SessionState.Open).session
        CoroutineScope(Dispatchers.IO).launch { session.edit { Thread.sleep(2_500); emptyList() } }
        Thread.sleep(300)
        tap(R.string.save)
        InstrumentationRegistry.getInstrumentation().runOnMainSync { Core.sessions.lock() }
        find(By.text(text(R.string.edit_waits)))
        unlock("pw")
        find(By.text(text(R.string.edit_waits_title)), Phone.LONG)
        tap(R.string.edit_waits_save)
        waitSaved()
        inFile(file, "pw") { assertEquals("second one", it.reveal(it.titled("Mail").id, "Password").decodeToString()) }
    }

    @Test
    fun anEditCutOffByALockIsOfferedAfterUnlocking() = with(phone) {
        val file = simple()
        open(file, "pw")
        openEntry("Mail")
        press(R.string.edit)
        type("edit_password", "second one")
        InstrumentationRegistry.getInstrumentation().runOnMainSync { Core.sessions.lock() }
        find(By.text(text(R.string.edit_waits)))
        unlock("pw")
        find(By.text(text(R.string.edit_waits_title)), Phone.LONG)
        inFile(file, "pw") { assertEquals("first", it.reveal(it.titled("Mail").id, "Password").decodeToString()) }
        tap(R.string.edit_waits_save)
        val end = System.currentTimeMillis() + Phone.LONG
        while (session().hasDraft && System.currentTimeMillis() < end) Thread.sleep(50)
        waitSaved()
        inFile(file, "pw") { assertEquals("second one", it.reveal(it.titled("Mail").id, "Password").decodeToString()) }
    }

    @Test
    fun aNewEntryWithAFieldACodeAndAGeneratedPassword() = with(phone) {
        val file = simple()
        open(file, "pw")
        press(R.string.new_entry)
        type("edit_title", "Shop")
        press(R.string.generate_password)
        val made = find(By.res("generated")).text
        assertEquals(20, made.length)
        scrollAndTap(By.text(text(R.string.use_password)))
        scrollAndTap(By.text(text(R.string.code_type)))
        find(field(R.string.code_link_or_key)).text = "gezd gnbv gy3t qojq"
        tap(R.string.add)
        find(By.text(text(R.string.code_new)), Phone.LONG)
        scrollAndTap(By.text(text(R.string.add_field)))
        type(R.string.field_name, "Security PIN")
        type(R.string.field_value, "4711")
        tap(R.string.save)
        find(By.res("entry_page"), Phone.LONG)
        find(By.res("code"))
        waitSaved()
        inFile(file, "pw") {
            val entry = it.entry(it.titled("Shop").id)
            assertTrue(entry.hasOtp)
            assertEquals(made, it.reveal(entry.id, "Password").decodeToString())
            assertEquals("4711", it.reveal(entry.id, "Security PIN").decodeToString())
        }
    }

    @Test
    fun aReferenceIsShownResolvedAndEditedAsItIs() = with(phone) {
        var stored = ""
        val file = simple { v, root ->
            val mail = v.addEntry(root, mapOf("Title" to "Mail", "Password" to "the shared one"))
            stored = "{REF:P@I:${mail.replace("-", "").uppercase()}}"
            v.addEntry(root, mapOf("Title" to "Shop", "Password" to stored), EntryEdit.SetField("Second PIN", stored, true))
        }
        open(file, "pw")
        openEntry("Shop")
        press(By.desc(text(R.string.show_field, text(R.string.password))))
        find(By.text("the shared one"))
        press(By.desc(text(R.string.hide_field, text(R.string.password))))
        assertTrue(gone(By.text("the shared one")))
        press(By.desc(text(R.string.show_field, "Second PIN")))
        find(By.text("the shared one"))
        assertFalse(has(By.textStartsWith("{REF"), 300))
        press(R.string.edit)
        find(By.res("edit_title"))
        press(By.desc(text(R.string.show_field, text(R.string.password))))
        find(By.text(stored))
        Unit
    }

    private fun press(what: androidx.test.uiautomator.BySelector) = phone.scrollAndTap(what)

    @Test
    fun leavingAnEditAsksFirst() = with(phone) {
        val file = simple()
        open(file, "pw")
        openEntry("Mail")
        press(R.string.edit)
        type("edit_user", "bob")
        press(R.string.cancel)
        find(By.text(text(R.string.discard_title)))
        tap(R.string.keep_editing)
        find(By.text("bob"))
        press(R.string.cancel)
        tap(R.string.discard)
        find(By.text("ann"))
        inFile(file, "pw") { assertEquals("ann", it.titled("Mail").userName) }
    }

    @Test
    fun aFavoriteHasItsListAndKeepsTheOtherTags() = with(phone) {
        val file = simple { v, root ->
            v.addEntry(root, mapOf("Title" to "Mail"), EntryEdit.SetTags("work"))
            v.addEntry(root, mapOf("Title" to "Attic"))
        }
        open(file, "pw")
        openEntry("Mail")
        press(R.string.favorite_add)
        find(By.desc(text(R.string.favorite_remove)))
        waitSaved()
        inFile(file, "pw") { assertEquals(listOf("work", "Favorite"), it.titled("Mail").tags) }
        // The star says it; among the tags it would be said twice.
        find(By.text("work"))
        assertFalse(has(By.textContains("Favorite"), 500))
        press(R.string.back)
        tap(R.string.favorites)
        find(By.res("entry").hasDescendant(By.text("Mail")))
        assertTrue(gone(By.res("entry").hasDescendant(By.text("Attic"))))
        openEntry("Mail")
        press(R.string.favorite_remove)
        find(By.desc(text(R.string.favorite_add)))
        waitSaved()
        inFile(file, "pw") { assertEquals(listOf("work"), it.titled("Mail").tags) }
        press(R.string.back)
        find(By.text(text(R.string.empty_favorites)))
        Unit
    }

    /** The form does not show the tag that makes a favorite, and must not lose it. */
    @Test
    fun aFavoriteStaysOneWhenItsTagsAreEdited() = with(phone) {
        val file = simple { v, root -> v.addEntry(root, mapOf("Title" to "Mail"), EntryEdit.SetTags("work;Favorite")) }
        open(file, "pw")
        openEntry("Mail")
        press(R.string.edit)
        find(By.res("edit_title"))
        assertFalse(has(By.textContains("Favorite"), 500))
        type(R.string.tags, "work, post")
        tap(R.string.save)
        find(By.res("entry_page"), Phone.LONG)
        waitSaved()
        inFile(file, "pw") { assertEquals(setOf("work", "post", "Favorite"), it.titled("Mail").tags.toSet()) }
        find(By.desc(text(R.string.favorite_remove)))
        Unit
    }

    /** What lies in groups is one tap away, once: an entry the page lists anyway is not said again. */
    @Test
    fun theFirstPageShowsFavoritesAndRecentChangesOfTheGroups() = with(phone) {
        val file = simple { v, root ->
            val group = v.apply(Command.AddGroup(root, "Home"), AT).createdId!!
            v.addEntry(group, mapOf("Title" to "Router"), EntryEdit.SetTags("Favorite"))
            v.addEntry(group, mapOf("Title" to "Heating"))
            v.addEntry(root, mapOf("Title" to "Mail"), EntryEdit.SetTags("Favorite"))
        }
        open(file, "pw")
        find(By.text(text(R.string.recently_changed)))
        // A favorite is not among the recent changes too, and Mail has its line above.
        for ((title, kind) in listOf("Router" to "shortcut", "Heating" to "shortcut", "Mail" to "entry")) {
            find(By.res(kind).hasDescendant(By.text(title)))
            assertEquals(title, 1, device.findObjects(By.text(title)).size)
        }
        tap(By.res("shortcut").hasDescendant(By.text("Router")))
        find(By.res("entry_page"))
        press(R.string.back)
        tap(By.text("Home"))
        find(By.res("entry").hasDescendant(By.text("Heating")))
        assertTrue(gone(By.text(text(R.string.recently_changed))))
    }

    @Test
    fun aSaveIsSaidForAMomentAndThenThePageIsQuiet() = with(phone) {
        open(simple(), "pw")
        openEntry("Mail")
        assertFalse(has(By.textContains(text(R.string.saved)), 500))
        press(R.string.favorite_add)
        find(By.textContains(text(R.string.saved)), Phone.LONG)
        assertTrue(device.wait(Until.gone(By.textContains(text(R.string.saved))), 8_000) == true)
    }

    @Test
    fun theListIsSortedByNameOrByTheLastChange() = with(phone) {
        val file = simple { v, root ->
            v.addEntry(root, mapOf("Title" to "Attic"))
            val id = v.apply(Command.AddEntry(root), AT + 60).createdId!!
            v.apply(Command.EditEntry(id, listOf(EntryEdit.SetField("Title", "Zoo", null))), AT + 60)
        }
        fun top(first: String, second: String) {
            find(By.res("entry").hasDescendant(By.text(first)))
            val (a, b) = listOf(first, second).map { find(By.res("entry").hasDescendant(By.text(it))).visibleBounds.top }
            assertTrue("$first is above $second", a < b)
        }
        open(file, "pw")
        top("Attic", "Zoo")
        press(R.string.more)
        tap(R.string.sort_by_change)
        device.waitForIdle()
        Thread.sleep(500)
        top("Zoo", "Attic")
        press(R.string.more)
        tap(R.string.sort_by_name)
        device.waitForIdle()
        Thread.sleep(500)
        top("Attic", "Zoo")
    }

    @Test
    fun deleteThenRestoreFromTheBin() = with(phone) {
        val file = simple()
        open(file, "pw")
        openEntry("Mail")
        press(R.string.more)
        tap(R.string.delete)
        find(By.res("entries"))
        assertTrue(gone(By.res("entry").hasDescendant(By.text("Mail"))))
        waitSaved()
        inFile(file, "pw") { assertTrue(it.titled("Mail").inRecycleBin) }
        tap(R.string.recycle_bin)
        openEntry("Mail")
        press(R.string.more)
        tap(R.string.restore)
        find(By.text(text(R.string.restore_to)))
        tap(By.text("Edits"))
        device.waitForIdle()
        Thread.sleep(500)
        waitSaved()
        inFile(file, "pw") { assertFalse(it.titled("Mail").inRecycleBin) }
    }

    @Test
    fun aPasskeyIsShownAndSurvivesAnEdit() = with(phone) {
        val file = simple { vault, root ->
            vault.apply(Command.CreatePasskey(root, null, "example.com", "ann@example.com", byteArrayOf(1, 2, 3)), AT)
        }
        fun parts() = inFile(file, "pw") { vault ->
            val entry = vault.entry(vault.entries("", SearchOptions(hasPasskey = true)).single().id)
            entry.fields.filter { it.name.startsWith("KPEX_PASSKEY_") }.associate { it.name to vault.reveal(entry.id, it.name).decodeToString() }
        }
        val before = parts()
        open(file, "pw")
        tap(By.res("entry"))
        find(By.text(text(R.string.passkey_for, "ann@example.com", "example.com")))
        assertFalse(has(By.textContains("KPEX"), 300))
        press(R.string.edit)
        type("edit_title", "Renamed")
        tap(R.string.save)
        find(By.text("Renamed"))
        waitSaved()
        assertEquals(before, parts())
        inFile(file, "pw") { it.titled("Renamed") }
        Unit
    }

    @Test
    fun aPasskeyIsRemovedOnlyAfterSaving() = with(phone) {
        val file = simple { vault, root ->
            vault.apply(Command.CreatePasskey(root, null, "example.com", "ann@example.com", byteArrayOf(1, 2, 3)), AT)
        }
        fun passkeys() = inFile(file, "pw") { it.passkeys("example.com").size }
        open(file, "pw")
        tap(By.res("entry"))
        press(R.string.edit)
        find(By.res("edit_title"))
        scrollAndTap(By.desc(text(R.string.passkey_remove)))
        find(By.text(text(R.string.passkey_removed)))
        assertEquals(1, passkeys())
        tap(R.string.save)
        find(By.res("entry_page"), Phone.LONG)
        waitSaved()
        assertEquals(0, passkeys())
    }

    @Test
    fun aCodeIsChangedAndThenRemoved() = with(phone) {
        val file = simple { vault, root ->
            val mail = vault.addEntry(root, mapOf("Title" to "Mail"))
            vault.apply(Command.SetUpOneTimeCode(null, mail, "otpauth://totp/Mail:ann?secret=GEZDGNBVGY3TQOJQ&issuer=Mail"), AT)
        }
        open(file, "pw")
        openEntry("Mail")
        press(R.string.edit)
        find(By.res("edit_title"))
        scrollAndTap(By.desc(text(R.string.code_change)))
        tap(By.text("8"))
        find(field(R.string.code_period)).text = "60"
        tap(R.string.apply)
        find(By.text(text(R.string.code_new)))
        tap(R.string.save)
        find(By.res("entry_page"), Phone.LONG)
        waitSaved()
        inFile(file, "pw") {
            val code = it.oneTimeCodeSettings(it.titled("Mail").id)!!
            assertEquals(listOf("GEZDGNBVGY3TQOJQ", 8u, 60u, "Mail"), listOf(code.key, code.digits, code.period, code.issuer))
        }
        press(R.string.edit)
        find(By.res("edit_title"))
        scrollAndTap(By.desc(text(R.string.code_remove)))
        tap(R.string.save)
        find(By.res("entry_page"), Phone.LONG)
        waitSaved()
        inFile(file, "pw") { assertFalse(it.titled("Mail").hasOtp) }
    }

    @Test
    fun aFileThatCannotBeWrittenKeepsTheChangeAndTryAgainSavesIt() = with(phone) {
        val file = simple()
        val before = file.readBytes()
        open(file, "pw")
        file.setReadOnly()
        openEntry("Mail")
        press(R.string.edit)
        type("edit_user", "bob")
        tap(R.string.save)
        find(By.text(text(R.string.save_kept)), Phone.LONG)
        assertTrue(session().saveState.value is SaveState.Pending)
        assertArrayEquals(before, file.readBytes())
        file.setWritable(true)
        tap(R.string.try_again)
        waitSaved()
        inFile(file, "pw") { assertEquals("bob", it.titled("Mail").userName) }
    }

    @Test
    fun aChangeFromElsewhereIsMergedInByPullingDown() = with(phone) {
        val file = simple()
        open(file, "pw")
        inFile(file, "pw") {
            it.addEntry(it.info().rootGroupId, mapOf("Title" to "From the computer"))
            file.writeBytes(it.save(app.vaultbadger.ffi.SaveOptions(), null))
        }
        find(By.res("entries")).swipe(androidx.test.uiautomator.Direction.DOWN, 0.9f, 1500)
        find(By.text("From the computer"), Phone.LONG)
        Unit
    }

    @Test
    fun anOldFormatIsConvertedOnlyAfterAYes() = with(phone) {
        val file = fixture("k3_aeskdf6000_salsa20_pw.kdbx")
        val before = file.readBytes()
        open(file, "demopass")
        press(R.string.new_entry)
        type("edit_title", "Added")
        tap(R.string.save)
        find(By.text(text(R.string.upgrade_title)), Phone.LONG)
        assertArrayEquals(before, file.readBytes())
        tap(R.string.not_now)
        find(By.text(text(R.string.failure_upgrade_needed)))
        tap(R.string.upgrade)
        tap(R.string.upgrade)
        waitSaved()
        inFile(file, "demopass") {
            assertEquals(4u.toInt(), it.info().versionMajor.toInt())
            it.titled("Added")
        }
        Unit
    }

    @Test
    fun groupsAreMadeRenamedAndDeleted() = with(phone) {
        val file = simple()
        open(file, "pw")
        fun name(menu: Int, name: String, done: Int) {
            press(R.string.more)
            tap(menu)
            find(By.clazz("android.widget.EditText").focused(true).enabled(true).hasDescendant(By.text(text(R.string.name))), 2_000).text = name
            tap(button(done))
        }
        name(R.string.new_group, "Travel", R.string.create)
        tap(By.text("Travel"))
        name(R.string.rename_group, "Trips", R.string.rename)
        find(By.text("Trips"))
        waitSaved()
        press(R.string.more)
        tap(R.string.delete_group)
        tap(R.string.delete)
        tap(R.string.recycle_bin)
        find(By.text("Trips"))
        press(R.string.more)
        tap(R.string.empty_bin)
        tap(R.string.empty_bin_confirm)
        assertTrue(gone(By.text("Trips")))
        waitSaved()
        inFile(file, "pw") { vault -> assertTrue(vault.groups().none { it.name == "Trips" }) }
    }

    @Test
    fun databaseSettingsAndTheMasterPasswordChange() = with(phone) {
        val file = simple()
        open(file, "pw")
        databaseMenu(R.string.database_settings)
        find(By.text(text(R.string.name)))
        type(R.string.default_user_name, "ann@example.com")
        type(R.string.history_items, "4")
        scrollTo(By.text(text(R.string.kdf)))
        type(R.string.kdf_memory, "2")
        scrollTo(By.text(text(R.string.kdf_low_memory)))
        scrollAndTap(By.text(text(R.string.cipher)))
        tap(By.text("AES-256"))
        tap(R.string.save)
        find(By.text(text(R.string.merge_file)), Phone.LONG)
        waitSaved()
        inFile(file, "pw") {
            assertEquals("ann@example.com", it.databaseSettings().defaultUserName)
            assertEquals(4, it.databaseSettings().historyMaxItems)
            assertEquals(CipherKind.AES256, it.info().cipher)
            assertEquals(2uL shl 20, (it.info().kdf as KdfSettings.Argon2id).memory)
        }
        scrollAndTap(By.text(text(R.string.change_key)))
        type(R.string.new_master_password, "better one")
        type(R.string.repeat_password, "better one")
        tap(button(R.string.change_key))
        find(By.text(text(R.string.key_changed)), Phone.LONG)
        waitSaved()
        inFile(file, "better one") { it.titled("Mail") }
        assertNull(runCatching { inFile(file, "pw") { } }.getOrNull())
    }

    @Test
    fun aNewPasswordThatIsNotInTheFileYetSaysSo() = with(phone) {
        val file = simple()
        val before = file.readBytes()
        open(file, "pw")
        file.delete()
        databaseMenu(R.string.change_key)
        type(R.string.new_master_password, "better one")
        type(R.string.repeat_password, "better one")
        tap(button(R.string.change_key))
        find(By.text(text(R.string.key_changed_waiting)), Phone.LONG)
        tap(R.string.ok)
        file.writeBytes(before)
        press(R.string.back)
        tap(R.string.try_again)
        waitSaved()
        inFile(file, "better one") { it.titled("Mail") }
        Unit
    }

    @Test
    fun anOldFormatIsAskedAboutBeforeTheKeyChanges() = with(phone) {
        val old = InstrumentationRegistry.getInstrumentation().context.assets.open("k3_aeskdf6000_salsa20_pw.kdbx").use { it.readBytes() }
        val file = file("Old.kdbx").apply { writeBytes(old) }
        open(file, "demopass")
        databaseMenu(R.string.change_key)
        type(R.string.new_master_password, "better one")
        type(R.string.repeat_password, "better one")
        tap(button(R.string.change_key))
        tap(R.string.not_now)
        assertArrayEquals(old, file.readBytes())
        tap(button(R.string.change_key))
        tap(R.string.upgrade)
        find(By.text(text(R.string.key_changed)), Phone.LONG)
        inFile(file, "better one") { assertFalse(it.info().needsUpgrade) }
        Unit
    }

    @Test
    fun undoTakesTheLastChangeBack() = with(phone) {
        val file = simple()
        open(file, "pw")
        openEntry("Mail")
        press(R.string.more)
        tap(R.string.delete)
        find(By.text(text(R.string.recycle_bin)))
        press(R.string.more)
        tap(R.string.undo)
        find(By.res("entry").hasDescendant(By.text("Mail")))
        waitSaved()
        inFile(file, "pw") { assertFalse(it.titled("Mail").inRecycleBin) }
    }

    /** Through the system's own file page, where cloud apps are too. */
    @Test
    fun aNewDatabaseIsMadeAndOpensAgain() = with(phone) {
        start()
        tap(R.string.new_database)
        val name = "Made ${System.currentTimeMillis() % 1_000_000}"
        type(R.string.name, name)
        type(R.string.master_password, "a long enough one")
        type(R.string.repeat_password, "a long enough one")
        scrollAndTap(By.text(text(R.string.choose_place)))
        // A build that knows a cloud service asks first.
        if (Core.clouds.isNotEmpty()) tap(R.string.place_phone)
        // A stay in the system's page is no reason to lock or to lose what was typed.
        tap(By.pkg(java.util.regex.Pattern.compile(".*documentsui.*")).text(java.util.regex.Pattern.compile("save", java.util.regex.Pattern.CASE_INSENSITIVE)))
        find(By.text(text(R.string.empty_database)), Phone.LONG)
        press(R.string.new_entry)
        type("edit_title", "First")
        tap(R.string.save)
        find(By.res("entry_page"), Phone.LONG)
        waitSaved()
        press(R.string.lock)
        unlock("a long enough one")
        find(By.res("entry_page"), Phone.LONG)
        find(By.text("First"))
        shell("find /sdcard/Download -name Made*.kdbx -delete")
        device.wait(Until.hasObject(By.res("entry_page")), 100)
        Unit
    }

    /** What a save that was cut off leaves behind: the head of our file and nothing more. */
    @Test
    fun aHalfWrittenFileOpensFromTheBackupAndIsRepaired() = with(phone) {
        val file = simple()
        open(file, "pw")
        press(R.string.lock)
        file.writeBytes(file.readBytes().let { it.copyOf(it.size / 2) })
        find(field(R.string.master_password))
        unlock("pw")
        find(By.text(text(R.string.save_repairs)), Phone.LONG)
        find(By.res("entry").hasDescendant(By.text("Mail")))
        tap(R.string.save_repair)
        waitSaved()
        inFile(file, "pw") { it.titled("Mail") }
        Unit
    }

    @Test
    fun aBackupCanBeSavedAsAFile() = with(phone) {
        val file = simple()
        open(file, "pw")
        databaseMenu(R.string.backups)
        tap(By.res("backup"))
        tap(By.pkg(java.util.regex.Pattern.compile(".*documentsui.*")).text(java.util.regex.Pattern.compile("save", java.util.regex.Pattern.CASE_INSENSITIVE)))
        find(By.text(text(R.string.file_saved)), Phone.LONG)
        shell("find /sdcard/Download -name Edits*.kdbx -delete")
        assertFalse(isLocked)
    }
}
