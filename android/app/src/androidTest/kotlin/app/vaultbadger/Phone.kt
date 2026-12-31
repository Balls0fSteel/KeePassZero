// Drives the real app on a device: real files, the real core, taps and typing through the
// accessibility tree, as TalkBack sees it.

package app.vaultbadger

import app.keepasszero.MainActivity
import android.app.Activity
import android.app.Instrumentation
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.Uri
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.Direction
import androidx.test.uiautomator.StaleObjectException
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import app.vaultbadger.core.Core
import app.vaultbadger.core.SessionState
import app.vaultbadger.core.Settings
import app.vaultbadger.ffi.Command
import app.vaultbadger.ffi.Credentials
import app.vaultbadger.ffi.EntryEdit
import app.vaultbadger.ffi.KdfSettings
import app.vaultbadger.ffi.NewVaultSettings
import app.vaultbadger.ffi.SaveOptions
import app.vaultbadger.ffi.SearchOptions
import app.vaultbadger.ffi.Vault
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertNotNull
import java.io.File

class Phone {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    val context: Context = instrumentation.targetContext
    val device: UiDevice = UiDevice.getInstance(instrumentation)
    private val folder = File(context.cacheDir, "databases")

    /** An app that never ran, except that pictures of it may be taken. */
    fun reset(settings: Settings = Settings(blockScreenshots = false)) {
        device.wakeUp()
        shell("wm dismiss-keyguard")
        shell("wm size reset")
        shell("wm density reset")
        shell("settings put system font_scale 1.0")
        shell("cmd uimode night no")
        shell("svc power stayon true")
        device.setOrientationNatural()
        instrumentation.runOnMainSync { Core.sessions.lock() }
        runBlocking { Core.recents.items.value.forEach { Core.recents.forget(it.id) } }
        Core.settings.update { settings }
        folder.deleteRecursively()
        folder.mkdirs()
    }

    fun shell(command: String): String = device.executeShellCommand(command)

    fun file(name: String) = File(folder, name)

    fun fixture(name: String, to: String = name): File = file(to).apply {
        instrumentation.context.assets.open(name).use { from -> outputStream().use(from::copyTo) }
    }

    fun start(file: File? = null) = start(file?.let(Uri::fromFile))

    fun start(data: Uri?) {
        context.startActivity(
            Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
                .apply { if (data != null) setAction(Intent.ACTION_VIEW).setData(data) }
        )
        find(By.pkg(context.packageName).depth(0))
    }

    /** To the running app, like a link tapped in a browser. */
    fun send(data: Uri) = context.startActivity(
        Intent(Intent.ACTION_VIEW, data, context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    )

    fun home() {
        device.pressHome()
        device.wait(Until.gone(By.pkg(context.packageName).depth(0)), WAIT)
    }

    fun text(id: Int, vararg args: Any): String = context.getString(id, *args)

    fun find(what: BySelector, wait: Long = WAIT): UiObject2 {
        val found = device.wait(Until.findObject(what), wait)
        if (found == null) device.takeScreenshot(File(context.getExternalFilesDir(null), "failed-${System.currentTimeMillis()}.png"))
        assertNotNull("not on screen: $what", found)
        return found!!
    }

    fun has(what: BySelector, wait: Long = WAIT) = device.wait(Until.hasObject(what), wait) == true

    fun gone(what: BySelector) = device.wait(Until.gone(what), WAIT) == true

    fun tap(what: BySelector) = repeatedly { find(what).click() }

    /** The page may be drawn anew between finding a thing and touching it. */
    private fun repeatedly(action: () -> Unit) {
        repeat(5) {
            try {
                return action()
            } catch (_: StaleObjectException) {
            }
        }
        action()
    }

    fun tap(id: Int) = tap(By.text(text(id)))

    fun press(id: Int) = tap(By.desc(text(id)))

    /** Scrolls the page until [what] is well inside it. */
    fun scrollTo(what: BySelector): UiObject2 {
        // A page that is only now coming up must not be scrolled past it.
        has(what, 1_000)
        repeat(12) {
            device.findObject(what)?.let { if (it.visibleCenter.y in 1..device.displayHeight * 4 / 5) return it }
            device.findObjects(By.scrollable(true)).maxByOrNull { it.visibleBounds.height() }?.scroll(Direction.DOWN, 0.4f)
        }
        return find(what)
    }

    fun type(tag: String, text: String) = type(By.res(tag), text)

    /** The field with this label. */
    fun field(id: Int): BySelector = By.clazz("android.widget.EditText").hasDescendant(By.text(text(id)))

    fun type(id: Int, text: String) = type(field(id), text)

    private fun type(where: BySelector, text: String) = repeatedly {
        scrollTo(where)
        device.waitForIdle()
        find(where).text = text
    }

    /** A button, where the page has the same words elsewhere too. */
    fun button(id: Int): BySelector = By.clickable(true).hasDescendant(By.text(text(id)))

    /** Scrolls to [what], waits until the page rests, and taps it. */
    fun scrollAndTap(what: BySelector) {
        scrollTo(what)
        device.waitForIdle()
        tap(what)
    }

    /** Something of the ... menu of a list. */
    fun menu(item: Int) {
        press(R.string.more)
        scrollAndTap(By.text(text(item)))
    }

    /** Something of the page about the whole database. */
    fun databaseMenu(item: Int) {
        menu(R.string.database)
        find(By.text(text(R.string.database_settings_hint)))
        scrollAndTap(By.text(text(item)))
    }

    fun unlock(password: String) {
        type(R.string.master_password, password)
        // Below the keyboard with large text.
        scrollAndTap(By.text(text(R.string.unlock)))
    }

    fun open(file: File, password: String) {
        start(file)
        unlock(password)
        find(By.res("entries"), LONG)
    }

    fun openEntry(title: String) {
        // After a search the list still moves.
        find(By.res("entry").hasDescendant(By.text(title)))
        device.waitForIdle()
        tap(By.res("entry").hasDescendant(By.text(title)))
        find(By.res("entry_page"))
    }

    fun waitSaved() {
        val end = System.currentTimeMillis() + LONG
        // Making and unlocking take a moment, and the unlock page already shows the name.
        while (isLocked && System.currentTimeMillis() < end) Thread.sleep(50)
        val session = session()
        while (session.saveState.value != app.vaultbadger.core.SaveState.Clean) {
            check(System.currentTimeMillis() < end) { "not saved: ${session.saveState.value}" }
            Thread.sleep(50)
        }
    }

    fun session() = (Core.sessions.state.value as SessionState.Open).session

    val isLocked get() = Core.sessions.state.value !is SessionState.Open

    fun <T> inFile(file: File, password: String, block: (Vault) -> T): T {
        val vault = Vault.open(file.readBytes(), Credentials(password.toByteArray(), null), null)
        try {
            return block(vault)
        } finally {
            vault.lock()
        }
    }

    /** [fill] adds the content. A fast key derivation: these files protect nothing. */
    fun create(name: String, password: String, fill: (Vault) -> Unit): File = file("$name.kdbx").apply {
        val vault = Vault.create(
            NewVaultSettings(name, kdf = KdfSettings.Argon2id(1uL shl 20, 1uL, 1u)), Credentials(password.toByteArray(), null), 1_700_000_000,
        )
        fill(vault)
        writeBytes(vault.save(SaveOptions(), null))
        vault.lock()
    }

    /** The system's file window, which opens during [action], answers with [file] at once. */
    fun choosing(file: File, action: () -> Unit) = answering(Intent.ACTION_OPEN_DOCUMENT, "*/*", file, action)

    /** The same for the window that makes a new file. Null: the user cancels there. */
    fun placing(file: File?, action: () -> Unit) =
        answering(Intent.ACTION_CREATE_DOCUMENT, "application/octet-stream", file, action)

    private fun answering(window: String, type: String, file: File?, action: () -> Unit) {
        val answer =
            if (file == null) Instrumentation.ActivityResult(Activity.RESULT_CANCELED, null)
            else Instrumentation.ActivityResult(Activity.RESULT_OK, Intent().setData(Uri.fromFile(file)))
        val picker = instrumentation.addMonitor(IntentFilter(window).apply { addDataType(type) }, answer, true)
        try {
            action()
            val end = System.currentTimeMillis() + WAIT
            while (picker.hits == 0 && System.currentTimeMillis() < end) Thread.sleep(50)
            check(picker.hits == 1) { "no file window" }
        } finally {
            instrumentation.removeMonitor(picker)
        }
    }

    companion object {
        const val WAIT = 5_000L
        const val LONG = 30_000L
    }
}

fun Vault.addEntry(group: String, fields: Map<String, String>, vararg more: EntryEdit): String {
    val id = apply(Command.AddEntry(group), AT).createdId!!
    apply(Command.EditEntry(id, fields.map { EntryEdit.SetField(it.key, it.value, null) } + more), AT)
    return id
}

fun Vault.titled(title: String, options: SearchOptions = SearchOptions(includeRecycleBin = true)) =
    entries("", options).single { it.title == title }

const val AT = 1_760_000_000L
