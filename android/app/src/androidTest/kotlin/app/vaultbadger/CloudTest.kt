package app.vaultbadger

import app.keepasszero.MainActivity
import android.content.Intent
import android.net.Uri
import android.os.CancellationSignal
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import app.vaultbadger.core.Cloud
import app.vaultbadger.core.CloudAccount
import app.vaultbadger.core.CloudItem
import app.vaultbadger.core.CloudState
import app.vaultbadger.core.Core
import app.vaultbadger.core.CoreServices
import app.vaultbadger.core.Failure
import app.vaultbadger.core.SignInState
import app.vaultbadger.core.StorageException
import java.io.File
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** The pages for a cloud service. Its files are local ones here; the cloud module tests the rest. */
@RunWith(AndroidJUnit4::class)
class CloudTest {
    private val phone = Phone()
    private val cloud = LocalCloud()
    private val application get() = phone.context.applicationContext as VaultBadgerApp

    @Before
    fun clean() {
        phone.reset()
        application.core = object : CoreServices by Core {
            override val clouds = listOf(cloud)
        }
    }

    @After
    fun restore() {
        application.core = Core
    }

    private inner class LocalCloud : Cloud {
        override val id = "local"
        override val name = "OneDrive"
        override val accounts = MutableStateFlow<List<CloudAccount>>(emptyList())
        override val signIn = MutableStateFlow<SignInState>(SignInState.Idle)
        var answers = true
        var failure: Failure? = null
        val folder = CloudItem("folder", "Documents", true, 0, null)
        var database: File? = null
        val made = ArrayList<String>()

        override var picks = false
        var asked: Pair<Boolean, CloudAccount?>? = null

        override fun startSignIn(picking: Boolean, account: CloudAccount?): Intent {
            asked = picking to account
            signIn.value = SignInState.Running
            if (answers) {
                val person = CloudAccount("1", "Test Person")
                accounts.value = listOf(person)
                signIn.value = SignInState.Done(person, database?.takeIf { picking }?.let(Uri::fromFile))
            } else {
                signIn.value = SignInState.Failed(Failure.OFFLINE)
            }
            // In place of the browser: back to the app at once.
            return Intent(phone.context, MainActivity::class.java)
        }

        override fun signInSeen() { signIn.value = SignInState.Idle }
        override suspend fun signOut(account: CloudAccount) { accounts.value = emptyList() }

        override suspend fun list(account: CloudAccount, folder: String?): List<CloudItem> {
            failure?.let { throw StorageException(it) }
            if (picks) return mine()
            return if (folder == null) listOf(this.folder, CloudItem("text", "Letter.txt", false, 5, null)) else mine()
        }

        private fun mine() = listOf(CloudItem("mine", "Mine.kdbx", false, 1, 1_700_000_000_000, "Documents"))
        override suspend fun databases(account: CloudAccount) = if (database == null) emptyList() else mine()

        override suspend fun create(account: CloudAccount, folder: String?, name: String): Uri {
            if (name in made) throw StorageException(Failure.CONFLICT)
            made += name
            return Uri.fromFile(phone.file(name).apply { writeBytes(ByteArray(0)) })
        }

        override fun address(account: CloudAccount, item: CloudItem): Uri = Uri.fromFile(database)
        override suspend fun about(uri: Uri) = mine().first()
        override suspend fun read(uri: Uri, signal: CancellationSignal?, limit: Int) = ByteArray(0)
        override fun state(uri: Uri) = CloudState.FRESH
        override suspend fun replace(uri: Uri, bytes: ByteArray, over: String) = Unit
        override fun forget(uri: Uri) = Unit
        override fun forgetFiles() = Unit
    }

    @Test
    fun signsInAndOpensADatabaseItFound() = with(phone) {
        cloud.database = create("Mine", "pw") { it.addEntry(it.info().rootGroupId, mapOf("Title" to "One")) }
        start()
        tap(R.string.open_database)
        cloud.answers = false
        tap(By.text(text(R.string.sign_in_to, "OneDrive")))
        find(By.text(text(R.string.failure_offline)))
        cloud.answers = true
        tap(By.text(text(R.string.sign_in_to, "OneDrive")))
        find(By.text(text(R.string.cloud_databases)))
        find(By.text("Documents"))
        // Other files are of no use here.
        assertFalse(has(By.text("Letter.txt"), 500))
        tap(By.text("Mine.kdbx"))
        unlock("pw")
        find(By.text("One"))
        Unit
    }

    @Test
    fun opensWhatTheUserChoosesOnTheServicesPage() = with(phone) {
        cloud.picks = true
        val mine = create("Mine", "pw") { it.addEntry(it.info().rootGroupId, mapOf("Title" to "One")) }
        start()
        tap(R.string.open_database)
        // Chose nothing at first: the way to the choice is still there, and so is what was chosen before.
        tap(By.text(text(R.string.sign_in_to, "OneDrive")))
        find(By.text(text(R.string.cloud_picked)))
        find(By.text("Mine.kdbx"))
        assertEquals(true to null, cloud.asked)
        cloud.database = mine
        tap(By.text(text(R.string.cloud_pick, "OneDrive")))
        unlock("pw")
        find(By.text("One"))
        assertEquals(true to cloud.accounts.value.single(), cloud.asked)
    }

    @Test
    fun saysWhatWentWrongAndTriesAgain() = with(phone) {
        cloud.accounts.value = listOf(CloudAccount("1", "Test Person"))
        cloud.failure = Failure.OFFLINE
        start()
        tap(R.string.open_database)
        tap(By.text("Test Person"))
        find(By.text(text(R.string.failure_offline)))
        cloud.failure = Failure.SIGN_IN
        tap(R.string.try_again)
        find(By.text(text(R.string.failure_sign_in)))
        cloud.failure = null
        tap(R.string.sign_in)
        find(By.text("Documents"))
        press(R.string.back)
        tap(By.desc(text(R.string.more_for, "Test Person")))
        tap(R.string.sign_out)
        assertTrue(gone(By.text("Test Person")))
        assertTrue(cloud.accounts.value.isEmpty())
    }

    @Test
    fun putsANewDatabaseIntoAFolder() = with(phone) {
        cloud.accounts.value = listOf(CloudAccount("1", "Test Person"))
        cloud.made += "New.kdbx"
        start()
        tap(R.string.new_database)
        type(R.string.name, "New")
        type(R.string.master_password, "pw")
        type(R.string.repeat_password, "pw")
        scrollAndTap(button(R.string.choose_place))
        tap(By.text("Test Person"))
        tap(By.text("Documents"))
        tap(R.string.cloud_here)
        find(By.text(text(R.string.cloud_name_taken)))
        cloud.made.clear()
        tap(R.string.cloud_here)
        find(By.text(text(R.string.empty_database)), Phone.LONG)
        waitSaved()
        assertEquals(listOf("New.kdbx"), cloud.made)
        inFile(file("New.kdbx"), "pw") { assertEquals("New", it.info().name) }
    }
}
