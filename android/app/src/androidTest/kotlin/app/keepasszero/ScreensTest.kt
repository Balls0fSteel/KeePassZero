package app.keepasszero

import android.graphics.Bitmap
import android.net.Uri
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntryEdit
import org.junit.After
import org.junit.Before
import org.junit.Test
import java.io.File

/**
 * Walks through every screen in each look, checks that it appears, and keeps a picture of it
 * in the app's external files folder (`pictures`). Made-up data only.
 */
class ScreensTest {
    private val phone = Phone()
    private val folder = File(phone.context.getExternalFilesDir(null), "pictures")

    @Before
    fun fresh() = phone.reset()

    @After
    fun tidy() = phone.reset()

    @Test
    fun light() = walk("light")

    @Test
    fun dark() {
        phone.shell("cmd uimode night yes")
        walk("dark")
    }

    @Test
    fun largeText() {
        phone.shell("settings put system font_scale 2.0")
        walk("large-text")
    }

    /** An unfolded foldable or a tablet: list and entry side by side. */
    @Test
    fun wide() = with(phone) {
        shell("wm size 1600x2560")
        shell("wm density 280")
        val file = demo()
        start()
        shot("wide", "home")
        start(file)
        unlock("demo")
        find(By.res("entries"), Phone.LONG)
        shot("wide", "browse")
        tap(By.res("entry").hasDescendant(By.text("City Library")))
        find(By.res("entry_page"))
        // The list stays beside the entry.
        find(By.res("entries"))
        shot("wide", "entry")
        tap(By.res("entry").hasDescendant(By.text("Example Bank")))
        find(By.res("entry_page").hasDescendant(By.text("Example Bank")))
        find(By.res("entries"))
        press(R.string.edit)
        find(By.res("edit_title"))
        shot("wide", "edit")
    }

    private fun shot(look: String, name: String) {
        phone.device.waitForIdle()
        Thread.sleep(500)
        folder.mkdirs()
        val screen = InstrumentationRegistry.getInstrumentation().uiAutomation
        // A busy emulator sometimes hands back no picture.
        val picture = (1..5).firstNotNullOf { screen.takeScreenshot() ?: null.also { Thread.sleep(1000) } }
        File(folder, "$look-$name.png").outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    private fun demo() = phone.create("Personal", "demo") { vault ->
        val root = vault.info().rootGroupId
        fun group(name: String) = vault.apply(Command.AddGroup(root, name), AT).createdId!!
        val home = group("Home")
        val work = group("Work")
        fun entry(group: String, title: String, user: String, url: String, icon: Int, vararg more: EntryEdit) = vault.addEntry(
            group, mapOf("Title" to title, "UserName" to user, "Password" to "correct horse 42 battery", "URL" to url),
            EntryEdit.SetIcon(icon.toUInt(), null), *more,
        )
        val mail = entry(
            root, "Example Mail", "robin@example.com", "https://mail.example.com", 19,
            EntryEdit.SetTags("important;mail"), EntryEdit.SetField("Notes", "Recovery address is the one at the library.\nChanged after the new phone.", null),
            EntryEdit.SetField("Recovery code", "8842-1190", true), EntryEdit.SetField("Customer number", "100 234", false),
            EntryEdit.SetAttachment("recovery-codes.txt", ByteArray(2_345) { 65 }, false),
        )
        vault.apply(Command.SetUpOneTimeCode(null, mail, "otpauth://totp/Example:robin?secret=GEZDGNBVGY3TQOJQ&issuer=Example"), AT)
        vault.apply(Command.EditEntry(mail, listOf(EntryEdit.SetField("Password", "another horse 43 staple", null))), AT + 86_400)
        entry(root, "City Library", "20451", "library.example.org", 22, EntryEdit.SetExpiry(AT))
        entry(root, "Example Bank", "robin", "https://bank.example.com", 37, EntryEdit.SetTags("Favorite"))
        vault.apply(Command.CreatePasskey(null, entry(root, "Example Shop", "robin@example.com", "https://shop.example.com", 1), "shop.example.com", "robin@example.com", byteArrayOf(1)), AT)
        entry(home, "Wireless network", "", "", 12, EntryEdit.SetPasswordChecked(false))
        val router = entry(home, "Router", "admin", "http://192.0.2.1", 3)
        vault.apply(Command.EditEntry(router, listOf(EntryEdit.SetField("Password", "qwerty12", null))), AT)
        entry(work, "Issue tracker", "robin.example", "https://issues.example.com", 61)
        vault.apply(Command.DeleteEntry(entry(work, "Old server", "root", "", 3)), AT)
    }

    private fun walk(look: String) = with(phone) {
        val file = demo()
        start()
        shot(look, "01-home-first-start")
        tap(R.string.new_database)
        type(R.string.master_password, "robin 1984")
        type(R.string.repeat_password, "robin 1985")
        shot(look, "02-new-database")
        scrollAndTap(By.text(text(R.string.key_file_new)))
        find(By.text(text(R.string.key_file_new_text)))
        shot(look, "33-new-key-file")
        placing(file("Personal.keyx").apply { createNewFile() }) { tap(R.string.choose_place) }
        scrollTo(By.text(text(R.string.key_file_made)))
        shot(look, "34-new-key-file-made")
        start(file)
        find(field(R.string.master_password))
        shot(look, "03-unlock")
        unlock("wrong")
        find(By.text(text(R.string.failure_wrong_credentials)))
        shot(look, "04-wrong-password")
        unlock("demo")
        find(By.res("entries"), Phone.LONG)
        shot(look, "05-browse")
        find(By.res("search")).text = "exam"
        find(By.text("Example Bank"))
        shot(look, "06-search")
        find(By.res("search")).text = ""
        press(R.string.more)
        shot(look, "07-menu")
        device.pressBack()
        find(By.res("entries"))
        scrollAndTap(By.res("entry").hasDescendant(By.text("Example Mail")))
        find(By.res("code"))
        shot(look, "08-entry")
        scrollTo(By.text(text(R.string.history)))
        shot(look, "09-entry-below")
        scrollAndTap(By.text(text(R.string.history)))
        find(By.res("version"))
        shot(look, "10-versions")
        device.findObjects(By.res("version")).first().click()
        find(By.text(text(R.string.restore_version)))
        shot(look, "11-version")
        press(R.string.back)
        find(By.res("version"))
        press(R.string.back)
        find(By.res("entry_page"))
        press(R.string.edit)
        find(By.res("edit_title"))
        shot(look, "12-edit")
        scrollTo(By.text(text(R.string.add_field)))
        shot(look, "13-edit-below")
        scrollTo(By.text(text(R.string.add_expiry)))
        shot(look, "14-edit-end")
        press(R.string.cancel)
        find(By.res("entry_page"))
        press(R.string.edit)
        find(By.res("edit_title"))
        press(R.string.change_icon)
        find(By.desc(text(R.string.icon_number, 0)))
        shot(look, "15-icons")
        device.pressBack()
        find(By.res("edit_title"))
        scrollAndTap(By.desc(text(R.string.generate_password)))
        find(By.res("generated"))
        shot(look, "16-generator")
        tap(R.string.passphrase)
        shot(look, "17-generator-words")
        device.pressBack()
        find(By.res("edit_title"))
        press(R.string.cancel)
        find(By.res("entry_page"))
        press(R.string.back)
        find(By.res("entries"))
        scrollAndTap(By.res("entry").hasDescendant(By.text("Example Shop")))
        find(By.res("passkey"))
        shot(look, "18-passkey")
        press(R.string.back)
        find(By.res("entries"))
        menu(R.string.database)
        find(By.text(text(R.string.database_settings_hint)))
        shot(look, "38-database")
        scrollAndTap(By.text(text(R.string.database_settings)))
        find(By.text(text(R.string.description)))
        shot(look, "19-database-settings")
        scrollTo(By.text(text(R.string.kdf_memory)))
        shot(look, "20-protection")
        press(R.string.back)
        scrollAndTap(By.text(text(R.string.change_key)))
        find(field(R.string.new_master_password))
        shot(look, "21-change-password")
        press(R.string.back)
        // Where it was left, not at the top.
        find(By.text(text(R.string.change_key)))
        press(R.string.back)
        find(By.res("entries"))
        databaseMenu(R.string.backups)
        find(By.res("backup"))
        shot(look, "22-backups")
        press(R.string.back)
        press(R.string.back)
        find(By.res("entries"))
        menu(R.string.settings)
        find(By.text(text(R.string.lock_after)))
        shot(look, "23-settings")
        scrollTo(By.text(text(R.string.no_network)))
        shot(look, "24-settings-privacy")
        scrollAndTap(By.text(text(R.string.notices)))
        find(By.textStartsWith("KeePassZero Copyright"))
        shot(look, "25-licences")
        press(R.string.back)
        find(By.text(text(R.string.settings)))
        press(R.string.back)
        find(By.res("entries"))
        menu(R.string.health)
        find(By.res("health:reused"))
        shot(look, "29-health")
        scrollTo(By.res("health:off"))
        shot(look, "30-health-below")
        press(R.string.back)
        find(By.res("entries"))
        choosing(file("export.json").apply { writeText(EXPORT) }) { databaseMenu(R.string.import_file) }
        find(By.res("import"))
        shot(look, "31-import")
        press(R.string.cancel)
        find(By.res("entries"))
        databaseMenu(R.string.export_csv)
        find(By.text(text(R.string.export_title)))
        shot(look, "32-export")
        tap(R.string.cancel)
        press(R.string.back)
        find(By.res("entries"))
        menu(R.string.password_generator)
        find(By.res("generated"))
        shot(look, "35-password-generator")
        device.pressBack()
        find(By.res("entries"))
        databaseMenu(R.string.merge_file)
        find(By.text(text(R.string.merge_title)))
        shot(look, "36-merge")
        choosing(file) { tap(R.string.merge_choose) }
        find(By.text(text(R.string.merge_nothing)), Phone.LONG)
        shot(look, "37-merged")
        send(Uri.parse("otpauth://totp/Example%20Bank:robin?secret=GEZDGNBVGY3TQOJQ&issuer=Example%20Bank"))
        find(By.res("choice"))
        shot(look, "26-code-link")
        press(R.string.cancel)
        find(By.res("entries"))
        file.setReadOnly()
        press(R.string.new_entry)
        type("edit_title", "Parcel service")
        tap(R.string.save)
        find(By.text(text(R.string.save_kept)), Phone.LONG)
        shot(look, "27-not-saved")
        file.setWritable(true)
        press(R.string.lock)
        find(field(R.string.master_password))
        press(R.string.back)
        find(By.text(text(R.string.recent_databases)))
        shot(look, "28-home")
    }

    private companion object {
        val EXPORT = """
            {"encrypted": false, "folders": [], "items": [
              {"type": 1, "name": "Example Forum", "login": {"username": "robin", "password": "correct horse 44", "totp": "GEZDGNBVGY3TQOJQ",
                "uris": [{"uri": "https://forum.example.com"}]}, "passwordHistory": [{"password": "older one", "lastUsedDate": "2025-01-01T00:00:00Z"}]},
              {"type": 1, "name": "Example Cinema", "login": {"username": "robin", "password": "correct horse 45", "uris": null}},
              {"type": 1, "name": "Example Station", "login": {"username": "robin", "password": "correct horse 46", "uris": null,
                "fido2Credentials": [{"credentialId": "1", "rpId": "station.example.com"}]}}
            ]}
        """.trimIndent()
    }
}
