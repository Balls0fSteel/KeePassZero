package app.keepasszero.fill

import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Messenger
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.StaleObjectException
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import app.keepasszero.core.Core
import app.keepasszero.core.CoreServices
import app.keepasszero.core.DatabaseRef
import app.keepasszero.core.Session
import app.keepasszero.core.SessionState
import app.keepasszero.core.UnlockInput
import app.keepasszero.core.UnlockOutcome
import app.keepasszero.core.now
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntryEdit
import kotlinx.coroutines.runBlocking
import java.io.File
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/** The phone as its user sees it, with our services turned on and one test database. */
class Phone {
    val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    val device: UiDevice = UiDevice.getInstance(InstrumentationRegistry.getInstrumentation())
    val core: CoreServices = Core.start(context)
    private val before = HashMap<String, String>()
    private val answers = LinkedBlockingQueue<Bundle>()
    private val messenger = Messenger(Handler(Looper.getMainLooper()) { answers.add(it.data) })
    lateinit var database: DatabaseRef

    fun shell(command: String): String = device.executeShellCommand(command).trim()

    private fun set(name: String, value: String) {
        before.putIfAbsent(name, shell("settings get secure $name"))
        shell("settings put secure $name $value")
    }

    fun setUp(fixture: String = PLAIN) {
        check(runCatching { context.packageManager.getPackageInfo(CLIENT, 0) }.isSuccess) { "install :fillclient first" }
        device.wakeUp()
        shell("wm dismiss-keyguard")
        val service = "${context.packageName}/app.keepasszero.fill.passkey.LoginProviderService"
        set("credential_service_primary", service)
        set("credential_service", service)
        set("autofill_service", "${context.packageName}/app.keepasszero.fill.autofill.LoginFillService")
        TestFiles.refuseWrites = false
        TrustedBrowsers.use(null)
        core.sessions.lock()
        runBlocking { core.recents.items.value.forEach { core.recents.forget(it.id) } }
        database = add(fixture)
    }

    /** A copy with a new name for each test, so that nothing is left from the last one. */
    fun add(fixture: String): DatabaseRef {
        val name = "test${System.nanoTime()}.kdbx"
        val source = InstrumentationRegistry.getInstrumentation().context.assets.open(fixture)
        source.use { from -> File(context.filesDir, name).outputStream().use { from.copyTo(it) } }
        // As one that was unlocked before: only those are offered.
        return runBlocking { core.recents.add(TestFiles.uri(name)).also { core.recents.opened(it.id) } }
    }

    fun tearDown() {
        Fill.testServices = null
        core.sessions.lock()
        before.forEach { (name, value) ->
            shell(if (value == "null") "settings delete secure $name" else "settings put secure $name $value")
        }
        shell("am force-stop $CLIENT")
        TrustedBrowsers.use(null)
        TestFiles.refuseWrites = false
        context.filesDir.listFiles { file -> file.name.startsWith("test") }?.forEach { it.delete() }
    }

    fun unlock(password: String = "demopass"): Session = runBlocking {
        val outcome = core.sessions.unlock(database, UnlockInput(password.toByteArray(), null))
        (outcome as UnlockOutcome.Opened).session
    }

    /** An entry whose extra URL names the test client, as KeePass apps write it. */
    fun linkToClient(session: Session, title: String, user: String, extra: List<EntryEdit> = emptyList()) = runBlocking {
        session.edit { vault ->
            val id = vault.apply(Command.AddEntry(vault.info().rootGroupId), now()).createdId!!
            val fields = listOf(
                "Title" to title, "UserName" to user, "Password" to "pw-$user", "URL" to "https://example.org",
                "KP2A_URL_1" to "androidapp://$CLIENT",
            )
            listOf(Command.EditEntry(id, fields.map { (name, value) -> EntryEdit.SetField(name, value, null) } + extra))
        }
    }

    fun session(): Session = (core.sessions.state.value as SessionState.Open).session

    /** What the file holds now, read again. */
    fun <T> saved(password: String = "demopass", read: (app.keepasszero.ffi.Vault) -> T): T {
        val bytes = File(context.filesDir, database.uri.lastPathSegment!!).readBytes()
        val vault = app.keepasszero.ffi.Vault.open(
            bytes, app.keepasszero.ffi.Credentials(password.toByteArray(), null), null,
        )
        return try { read(vault) } finally { vault.lock() }
    }

    /** Takes the test client for a browser on the list. */
    fun trustClient() {
        val signer = context.packageManager
            .getPackageInfo(CLIENT, PackageManager.GET_SIGNING_CERTIFICATES).signingInfo!!.apkContentsSigners[0]
        val certificate = TrustedBrowsers.fingerprint(signer.toByteArray())
        TrustedBrowsers.use(
            TrustedBrowsers.parse(
                """{"apps":[{"type":"android","info":{"package_name":"$CLIENT","signatures":
                    [{"build":"release","cert_fingerprint_sha256":"$certificate"}]}}]}""",
                testBuilds = false,
            ),
        )
    }

    fun ask(action: String, fill: Intent.() -> Unit) = start("CredentialActivity") {
        answers.clear()
        putExtra("action", action)
        putExtra("reply", messenger)
        fill()
    }

    fun start(page: String, fill: Intent.() -> Unit = {}) = context.startActivity(
        Intent().setClassName(CLIENT, "$CLIENT.$page").fillWith(fill)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK),
    )

    private fun Intent.fillWith(fill: Intent.() -> Unit) = apply(fill)

    fun answer(): Bundle = answers.poll(WAIT, TimeUnit.MILLISECONDS) ?: throw AssertionError("no answer\n${screen()}")

    fun noAnswerYet(): Boolean = answers.isEmpty()

    fun see(text: String): UiObject2 = find(By.text(text))
    fun seePart(text: String): UiObject2 = find(By.textContains(text))
    fun shows(text: String): Boolean = device.hasObject(By.text(text))

    fun find(what: BySelector): UiObject2 =
        device.wait(Until.findObject(what), WAIT) ?: throw AssertionError("not found: $what\n${screen()}")

    fun tap(text: String) = tap(By.text(text))

    fun tap(what: BySelector) {
        repeat(3) {
            try {
                return find(what).click()
            } catch (_: StaleObjectException) {
                // The page was drawn again between looking and tapping.
            }
        }
        find(what).click()
    }

    /** The button, not a title with the same words. */
    fun tapButton(text: String) {
        val button = By.clickable(true).hasDescendant(By.text(text))
        find(button.enabled(true)).click()
    }

    fun type(password: String) {
        find(By.clazz("android.widget.EditText").focused(true)).text = password
    }

    fun unlockByHand(password: String = "demopass") {
        // "Password" is on the test app's form too: wait for what only the unlock page has.
        see("Unlock")
        see("Password")
        type(password)
        tap("Unlock")
    }

    private fun screen(): String = java.io.ByteArrayOutputStream().also { device.dumpWindowHierarchy(it) }.toString()
        .let { Regex("(text|content-desc)=\"([^\"]+)\"").findAll(it).joinToString(" / ") { m -> m.groupValues[2] } }

    companion object {
        const val CLIENT = "app.keepasszero.fillclient"
        const val PLAIN = "k40_aeskdf10_aes_pw.kdbx"
        const val WAIT = 20_000L
    }
}
