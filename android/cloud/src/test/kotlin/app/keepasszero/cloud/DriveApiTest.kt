package app.keepasszero.cloud

import app.keepasszero.core.ChangedMeanwhile
import app.keepasszero.core.Failure
import app.keepasszero.core.StorageException
import kotlin.random.Random
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class DriveApiTest {
    private val server = FakeDrive()
    private val login = SignIn(server, "client", "app.test:/google", SignIn.google)
    private val waits = ArrayList<Long>()
    private val tokens by lazy { server.query(server.approve(login.start())).let { login.answer(it["state"], it["code"], it["error"])!! } }
    private var token = ""
    private val drive = Drive(server, { fresh ->
        if (token.isEmpty()) token = tokens.access
        if (fresh) token = login.refresh(tokens.refresh!!).access
        token
    }, waits::add)

    private fun fails(reason: Failure, action: () -> Unit) = try {
        action()
        fail("worked")
    } catch (e: StorageException) {
        assertEquals(reason, e.reason)
    }

    private fun changed(action: () -> Unit) = try {
        action()
        fail("replaced another version")
    } catch (_: ChangedMeanwhile) {
    }

    @Test
    fun asksForTheChosenFilesOnly() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        server.hidden += file.id
        server.choice = file.id
        assertFalse("picked_file_ids" in server.approve(login.start()))
        assertNull(server.asked["login_hint"])
        assertTrue(drive.list(null).isEmpty())
        fails(Failure.FILE_MISSING) { drive.about(file.id) }
        val back = server.query(server.approve(login.start(true, "test@example.com")))
        assertEquals(file.id, back["picked_file_ids"])
        assertEquals("test@example.com", server.asked["login_hint"])
        assertEquals(listOf(file.id), drive.list(null).map { it.id })
        // The others have no such page.
        assertEquals(login.canPick to false, true to SignIn(server, "x", "y", SignIn.dropbox).canPick)
    }

    @Test
    fun theLastingTokenStaysTheSame() {
        assertNull(login.refresh(tokens.refresh!!).refresh)
        server.expireAccess()
        assertEquals("test@example.com", drive.person().label)
        drive.signOut()
        assertTrue(server.revoked)
        server.expireAccess()
        fails(Failure.SIGN_IN) { drive.person() }
    }

    @Test
    fun listsEveryPageWithoutTheTrash() {
        repeat(5) { server.put("file $it", byteArrayOf(1)) }
        val mine = server.put("Árvíz & tűrő.kdbx", byteArrayOf(1, 2))
        val gone = server.put("gone.kdbx", byteArrayOf(1))
        server.trashed += gone.id
        server.pageSize = 2
        val found = drive.databases()
        assertEquals(6, found.size)
        assertEquals(2L, found.first { it.id == mine.id }.size)
        fails(Failure.FILE_MISSING) { drive.about(gone.id) }
        // A save must not disappear in the trash.
        changed { drive.replace(gone.id, byteArrayOf(2), server.head(gone)) }
    }

    @Test
    fun downloadsAreWhole() {
        val bytes = Random(1).nextBytes(40_000)
        val file = server.put("a.kdbx", bytes)
        server.shortDownloads = 2
        val (about, got) = drive.download(file.id, 1 shl 20)
        assertArrayEquals(bytes, got)
        assertEquals(server.head(file), about.tag)
        server.shortDownloads = 3
        fails(Failure.OFFLINE) { drive.download(file.id, 1 shl 20) }
        server.shortDownloads = 0
        server.hasHashes = false
        assertArrayEquals(bytes, drive.download(file.id, 1 shl 20).second)
        fails(Failure.TOO_LARGE) { drive.download(file.id, 100) }
    }

    @Test
    fun replacesOnlyTheVersionItKnows() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        val old = server.head(file)
        val now = drive.replace(file.id, byteArrayOf(2), old)
        assertEquals(server.head(file), now.tag)
        changed { drive.replace(file.id, byteArrayOf(3), old) }
        // Between our look and the upload.
        server.beforeUpload = { server.change(file.id, byteArrayOf(9)) }
        changed { drive.replace(file.id, byteArrayOf(3), now.tag) }
        assertArrayEquals(byteArrayOf(9), file.bytes)
        // A new name is no new content.
        server.beforeUpload = { server.renames++ }
        drive.replace(file.id, byteArrayOf(4), server.head(file))
        assertArrayEquals(byteArrayOf(4), file.bytes)
    }

    @Test
    fun aBigFileGoesInParts() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        val big = Random(2).nextBytes((17 shl 20) + 7)
        val old = server.head(file)
        drive.replace(file.id, big, old)
        assertArrayEquals(big, file.bytes)
        assertEquals(3, server.log.count { "upload_id=" in it })
        changed { drive.replace(file.id, big, old) }
    }

    @Test
    fun savedMeansDriveDescribesOurBytes() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        server.keepsOtherBytes = true
        fails(Failure.WRITE_NOT_KEPT) { drive.replace(file.id, byteArrayOf(2), server.head(file)) }
        server.keepsOtherBytes = false
        server.losesLastAnswer = true
        drive.replace(file.id, byteArrayOf(5, 5), server.head(file))
        assertArrayEquals(byteArrayOf(5, 5), file.bytes)
        server.losesLastAnswer = false
        server.locked += file.id
        fails(Failure.READ_ONLY) { drive.replace(file.id, byteArrayOf(6), server.head(file)) }
        server.locked.clear()
        server.isFull = true
        fails(Failure.NO_SPACE) { drive.replace(file.id, byteArrayOf(6), server.head(file)) }
    }

    /** Drive itself keeps any number of files with one name. */
    @Test
    fun aNewFileTakesNoNameTwice() {
        val made = drive.create(null, "Új \uD83D\uDD11 one.kdbx")
        assertEquals("Új \uD83D\uDD11 one.kdbx", server.nodes.getValue(made.id).name)
        fails(Failure.CONFLICT) { drive.create(null, "Új \uD83D\uDD11 ONE.kdbx") }
    }

    @Test
    fun waitsWhenBusyAndGivesUp() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        server.busy += listOf(503, 429)
        drive.about(file.id)
        assertEquals(listOf(1_000L, 3_000L), waits)
        server.retryAfter = "3600"
        server.busy += 429
        fails(Failure.OFFLINE) { drive.about(file.id) }
    }
}
