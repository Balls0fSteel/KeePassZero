package app.keepasszero

import androidx.test.uiautomator.By
import app.keepasszero.core.Core
import app.keepasszero.ffi.Credentials
import app.keepasszero.ffi.Vault
import app.keepasszero.ffi.VaultException
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.io.File
import java.util.regex.Pattern

/** A new key file: used only once it is saved, and never in place of another file. */
class KeyFileTest {
    private val phone = Phone()

    @Before
    fun fresh() = phone.reset()

    @After
    fun tidy() = phone.reset()

    private val saveButton = By.clazz("android.widget.Button").text(Pattern.compile("save", Pattern.CASE_INSENSITIVE))

    private fun make(to: File?) = with(phone) {
        scrollAndTap(By.text(text(R.string.key_file_new)))
        find(By.text(text(R.string.key_file_new_text)))
        placing(to) { tap(R.string.choose_place) }
    }

    private fun toChangeKey(file: File) = with(phone) {
        open(file, "pw")
        press(R.string.more)
        scrollAndTap(By.text(text(R.string.database_settings)))
        scrollAndTap(By.text(text(R.string.change_key)))
        find(field(R.string.new_master_password))
    }

    private fun database() = phone.create("Keys", "pw") { it.addEntry(it.info().rootGroupId, mapOf("Title" to "Mail")) }

    private fun opens(file: File, password: String?, key: ByteArray?): Boolean = try {
        Vault.open(file.readBytes(), Credentials(password?.toByteArray(), key), null).lock()
        true
    } catch (_: VaultException.WrongKey) {
        false
    }

    @Test
    fun aNewKeyFileProtectsTheDatabaseWithTheNewPassword() = with(phone) {
        val file = database()
        val key = file("Keys.keyx").apply { createNewFile() }
        toChangeKey(file)
        make(key)
        find(By.text(text(R.string.key_file_made)))
        // Making it changes nothing yet.
        assertTrue(opens(file, "pw", null))
        type(R.string.new_master_password, "better one")
        type(R.string.repeat_password, "better one")
        scrollAndTap(button(R.string.change_key))
        find(By.text(text(R.string.key_changed)), Phone.LONG)
        waitSaved()
        assertTrue(opens(file, "better one", key.readBytes()))
        assertFalse(opens(file, "better one", null))
        assertFalse(opens(file, "pw", null))
        // The unlock page knows it.
        assertEquals(key.name, Core.recents.items.value.first().keyFile?.lastPathSegment)

        // The next change starts from it: a new password alone does not drop the key file.
        find(By.text(text(R.string.database_settings)))
        scrollAndTap(By.text(text(R.string.change_key)))
        find(By.text(key.name))
        press(R.string.back)
        press(R.string.back)
        press(R.string.lock)
        find(field(R.string.master_password))
        // The name comes a moment after the page, while the keyboard opens.
        scrollTo(By.text(key.name))

        // A failed try without it does not make the app forget it.
        scrollAndTap(By.desc(text(R.string.key_file_remove)))
        unlock("a guess")
        find(By.text(text(R.string.failure_wrong_credentials)), Phone.LONG)
        assertEquals(key.name, Core.recents.items.value.first().keyFile?.lastPathSegment)
        choosing(key) { scrollAndTap(By.text(text(R.string.key_file))) }

        // Not remembered, it is still where the next change starts.
        scrollAndTap(By.text(text(R.string.key_file_remember)))
        unlock("better one")
        find(By.res("entries"), Phone.LONG)
        assertEquals(null, Core.recents.items.value.first().keyFile)
        press(R.string.more)
        scrollAndTap(By.text(text(R.string.database_settings)))
        scrollAndTap(By.text(text(R.string.change_key)))
        find(By.text(key.name))
        Unit
    }

    @Test
    fun aKeyFileThatIsNotSavedChangesNothing() = with(phone) {
        val file = database()
        val before = file.readBytes()
        toChangeKey(file)

        make(null)
        find(By.text(text(R.string.key_file_none)))

        val full = file("Other.keyx").apply { writeText("something else") }
        make(full)
        find(By.text(text(R.string.file_not_empty)))
        tap(R.string.ok)
        find(By.text(text(R.string.key_file_none)))
        assertEquals("something else", full.readText())

        val locked = file("Locked.keyx").apply { createNewFile(); setReadOnly() }
        make(locked)
        find(By.text(text(R.string.key_file_not_made)), Phone.LONG)
        tap(R.string.ok)
        find(By.text(text(R.string.key_file_none)))
        assertEquals(0, locked.length())
        // With neither a password nor a key file there is nothing to change to.
        assertFalse(find(button(R.string.change_key)).isEnabled)
        assertArrayEquals(before, file.readBytes())
    }

    @Test
    fun aDatabaseIsNoKeyFile() = with(phone) {
        val file = database()
        val before = file.readBytes()
        val other = phone.create("Other", "pw") { }
        toChangeKey(file)
        choosing(other) { scrollAndTap(By.text(text(R.string.key_file))) }
        find(By.text(other.name))
        type(R.string.new_master_password, "better one")
        type(R.string.repeat_password, "better one")
        scrollAndTap(button(R.string.change_key))
        find(By.text(text(R.string.key_file_refused)), Phone.LONG)
        tap(R.string.ok)
        assertArrayEquals(before, file.readBytes())
    }

    @Test
    fun aNewDatabaseRefusesADatabaseAsItsKeyFile() = with(phone) {
        val other = phone.create("Other", "pw") { }
        val made = file("Made.kdbx").apply { createNewFile() }
        start()
        tap(R.string.new_database)
        choosing(other) { scrollAndTap(By.text(text(R.string.key_file))) }
        find(By.text(other.name))
        placing(made) {
            scrollAndTap(By.text(text(R.string.choose_place)))
            tap(R.string.no_password_go_on)
            if (Core.clouds.isNotEmpty()) tap(R.string.place_phone)
        }
        scrollTo(By.text(text(R.string.key_file_refused)))
        assertEquals(0, made.length())
        assertTrue(isLocked)
    }

    @Test
    fun aKeyThatLosesAPartIsAQuestionFirst() = with(phone) {
        val file = database()
        val before = file.readBytes()
        val key = file("Keys.keyx").apply { writeBytes(app.keepasszero.ffi.newKeyFile()) }
        toChangeKey(file)
        choosing(key) { scrollAndTap(By.text(text(R.string.key_file))) }
        find(By.text(key.name))

        // Empty fields could also mean that the password stays.
        scrollAndTap(button(R.string.change_key))
        find(By.text(text(R.string.no_password_title)))
        tap(R.string.cancel)
        assertArrayEquals(before, file.readBytes())
        scrollAndTap(button(R.string.change_key))
        tap(R.string.no_password_go_on)
        find(By.text(text(R.string.key_changed)), Phone.LONG)
        waitSaved()
        assertTrue(opens(file, null, key.readBytes()))
        val withKey = file.readBytes()

        find(By.text(text(R.string.database_settings)))
        scrollAndTap(By.text(text(R.string.change_key)))
        type(R.string.new_master_password, "better one")
        type(R.string.repeat_password, "better one")
        scrollAndTap(By.desc(text(R.string.key_file_remove)))
        scrollAndTap(button(R.string.change_key))
        find(By.text(text(R.string.stop_key_file_title)))
        tap(R.string.cancel)
        assertArrayEquals(withKey, file.readBytes())
        scrollAndTap(button(R.string.change_key))
        tap(R.string.stop_key_file_go_on)
        find(By.text(text(R.string.key_changed)), Phone.LONG)
        waitSaved()
        assertTrue(opens(file, "better one", null))
        assertEquals(null, Core.recents.items.value.first().keyFile)
    }

    /** Both files through the system's own window; the key file opens the database without a password. */
    @Test
    fun aNewDatabaseOpensWithItsNewKeyFileAlone() = with(phone) {
        val name = "Made ${System.currentTimeMillis() % 1_000_000}"
        start()
        tap(R.string.new_database)
        type(R.string.name, name)
        scrollAndTap(By.text(text(R.string.key_file_new)))
        tap(R.string.choose_place)
        tap(saveButton)
        find(By.text(text(R.string.key_file_made)), Phone.LONG)
        find(By.text("$name.keyx"))
        scrollAndTap(By.text(text(R.string.choose_place)))
        find(By.text(text(R.string.no_password_text)))
        tap(R.string.no_password_go_on)
        if (Core.clouds.isNotEmpty()) tap(R.string.place_phone)
        tap(saveButton)
        find(By.text(text(R.string.empty_database)), Phone.LONG)
        waitSaved()
        press(R.string.lock)
        find(field(R.string.master_password))
        scrollAndTap(By.text(text(R.string.unlock)))
        find(By.text(text(R.string.empty_database)), Phone.LONG)
        press(R.string.lock)
        // Without the key file there is no way in.
        find(field(R.string.master_password))
        scrollAndTap(By.desc(text(R.string.key_file_remove)))
        unlock("a guess")
        find(By.text(text(R.string.failure_wrong_credentials)), Phone.LONG)
        assertTrue(isLocked)
        shell("find /sdcard/Download -name Made* -delete")
        Unit
    }

    private fun grants() = phone.context.contentResolver.persistedUriPermissions.map { it.uri }

    /** New files through the system's own window, whose access rights are real. */
    private fun removeMade() = phone.shell("find /sdcard/Download -name Made* -delete")

    @Test
    fun accessToAKeyFileLastsAsLongAsItIsNeeded() = with(phone) {
        val before = grants()
        val name = "Made ${System.currentTimeMillis() % 1_000_000}"
        start()
        tap(R.string.new_database)
        type(R.string.name, name)
        type(R.string.master_password, "pw")
        type(R.string.repeat_password, "pw")
        scrollAndTap(By.text(text(R.string.key_file_new)))
        tap(R.string.choose_place)
        tap(saveButton)
        scrollTo(By.text(text(R.string.key_file_made)))
        // Only chosen: nothing that would stay behind.
        assertEquals(before, grants())
        scrollAndTap(By.text(text(R.string.choose_place)))
        if (Core.clouds.isNotEmpty()) tap(R.string.place_phone)
        tap(saveButton)
        find(By.text(text(R.string.empty_database)), Phone.LONG)
        waitSaved()
        val key = Core.recents.items.value.first().keyFile!!
        assertTrue(key in grants())
        press(R.string.lock)
        find(field(R.string.master_password))
        assertTrue(key in grants())

        // A new activity has only the access that also lasts over a restart.
        start()
        scrollAndTap(By.text(text(R.string.key_file_remember)))
        unlock("pw")
        find(By.text(text(R.string.empty_database)), Phone.LONG)
        waitSaved()
        assertEquals(null, Core.recents.items.value.first().keyFile)
        press(R.string.more)
        scrollAndTap(By.text(text(R.string.database_settings)))
        scrollAndTap(By.text(text(R.string.change_key)))
        type(R.string.new_master_password, "better one")
        type(R.string.repeat_password, "better one")
        scrollAndTap(button(R.string.change_key))
        find(By.text(text(R.string.key_changed)), Phone.LONG)
        waitSaved()
        press(R.string.back)
        press(R.string.lock)
        find(field(R.string.master_password))
        assertFalse(key in grants())
        removeMade()
        Unit
    }

    /** Turned between the narrow and the wide layout while the system's window is in front. */
    @Test
    fun aTurnedTabletKeepsTheChoice() = with(phone) {
        shell("wm size 1600x2560")
        shell("wm density 400")
        val name = "Made ${System.currentTimeMillis() % 1_000_000}"
        start()
        tap(R.string.new_database)
        type(R.string.name, name)
        scrollAndTap(By.text(text(R.string.key_file_new)))
        tap(R.string.choose_place)
        // A tap can get lost while the new screen size settles.
        if (!has(saveButton)) tap(R.string.choose_place)
        find(saveButton)
        device.setOrientationLeft()
        device.waitForIdle()
        tap(saveButton)
        scrollTo(By.text(text(R.string.key_file_made)))
        removeMade()
        Unit
    }

    @Test
    fun aLargeKeyFileThatOpensADatabaseCanAlsoBeSet() = with(phone) {
        val file = database()
        val key = file("Large.keyx").apply { writeBytes(ByteArray(2 shl 20) { (it % 251).toByte() }) }
        toChangeKey(file)
        choosing(key) { scrollAndTap(By.text(text(R.string.key_file))) }
        find(By.text(key.name))
        type(R.string.new_master_password, "better one")
        type(R.string.repeat_password, "better one")
        scrollAndTap(button(R.string.change_key))
        find(By.text(text(R.string.key_changed)), Phone.LONG)
        waitSaved()
        assertTrue(opens(file, "better one", key.readBytes()))
    }

    @Test
    fun everyKeyFileDiffers() {
        val (a, b) = List(2) { app.keepasszero.ffi.newKeyFile() }
        assertFalse(a.contentEquals(b))
        assertThrows(VaultException::class.java) {
            Vault.open(database().readBytes(), Credentials(null, a), null)
        }
    }
}
