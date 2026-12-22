package app.keepasszero.cloud

import app.keepasszero.core.ChangedMeanwhile
import app.keepasszero.core.Failure
import app.keepasszero.core.StorageException
import kotlin.random.Random
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class DropboxApiTest {
    private val server = FakeDropbox()
    private val login = SignIn(server, "key", "app.test://dropbox", SignIn.dropbox)
    private val waits = ArrayList<Long>()
    private val tokens by lazy { server.query(server.approve(login.start())).let { login.answer(it["state"], it["code"], it["error"])!! } }
    private var token = ""
    private fun api(root: String? = null) = Dropbox(server, { fresh ->
        if (token.isEmpty()) token = tokens.access
        if (fresh) token = login.refresh(tokens.refresh!!).access
        token
    }, root, waits::add)
    private val box = api()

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
    fun checksumIsTheDescribedOne() {
        val block = 4 shl 20
        for (size in listOf(0, 1, 5000, block - 1, block, block + 1)) {
            val bytes = Random(size).nextBytes(size)
            assertEquals(FakeDropbox.slowHash(bytes), dropboxHash(bytes))
        }
        // No block at all: the checksum of nothing.
        assertEquals("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", dropboxHash(ByteArray(0)))
    }

    @Test
    fun theLastingTokenStaysTheSame() {
        val first = tokens
        assertTrue(first.refresh!!.isNotEmpty())
        assertNull(login.refresh(first.refresh).refresh)
        server.expireAccess()
        assertEquals("Test Person", box.person().label)
        server.signedOut = true
        server.expireAccess()
        fails(Failure.SIGN_IN) { box.person() }
    }

    @Test
    fun listsEveryPageAndFindsDatabasesOnce() {
        val folder = server.put("Árvíz & tűrő", null)
        repeat(5) { server.put("file $it", byteArrayOf(1), folder.id) }
        val mine = server.put("mine.kdbx", byteArrayOf(1, 2), folder.id)
        server.put("top.kdbx", byteArrayOf(1))
        server.pageSize = 2
        assertEquals(6, box.list(folder.id).size)
        val top = box.list(null)
        assertEquals(listOf("Árvíz & tűrő" to true, "top.kdbx" to false), top.map { it.name to it.isFolder })
        val found = box.databases()
        assertEquals(setOf("Árvíz & tűrő", null), found.map { it.place }.toSet())
        assertEquals(2, found.size)
        assertEquals(2L, found.first { it.id == mine.id }.size)
    }

    @Test
    fun downloadsAreWhole() {
        val bytes = Random(1).nextBytes(40_000)
        val file = server.put("a.kdbx", bytes)
        server.shortDownloads = 2
        val (about, got) = box.download(file.id, 1 shl 20)
        assertArrayEquals(bytes, got)
        assertEquals(server.rev(file), about.tag)
        server.shortDownloads = 3
        fails(Failure.OFFLINE) { box.download(file.id, 1 shl 20) }
        server.shortDownloads = 0
        val old = box.about(file.id)
        server.change(file.id, byteArrayOf(7))
        assertEquals(server.rev(file), box.download(file.id, 1 shl 20, old).first.tag)
        server.change(file.id, bytes)
        fails(Failure.TOO_LARGE) { box.download(file.id, 100) }
        fails(Failure.FILE_MISSING) { box.about("id:gone") }
    }

    @Test
    fun replacesOnlyTheVersionItKnows() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        val old = server.rev(file)
        val now = box.replace(file.id, byteArrayOf(2), old)
        assertEquals(server.rev(file), now.tag)
        changed { box.replace(file.id, byteArrayOf(3), old) }
        assertArrayEquals(byteArrayOf(2), file.bytes)
        // Deleted elsewhere: a save must not bring it back unasked.
        server.nodes.remove(file.id)
        changed { box.replace(file.id, byteArrayOf(3), now.tag) }
        assertTrue(server.nodes.values.none { it.name == "a.kdbx" })
    }

    @Test
    fun aBigFileGoesInParts() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        val big = Random(2).nextBytes((65 shl 20) + 7)
        val old = server.rev(file)
        box.replace(file.id, big, old)
        assertArrayEquals(big, file.bytes)
        assertEquals(1, server.log.count { it.endsWith("append_v2") })
        changed { box.replace(file.id, big, old) }
    }

    @Test
    fun savedMeansDropboxDescribesOurBytes() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        server.keepsOtherBytes = true
        fails(Failure.WRITE_NOT_KEPT) { box.replace(file.id, byteArrayOf(2), server.rev(file)) }
        server.keepsOtherBytes = false
        server.losesLastAnswer = true
        box.replace(file.id, byteArrayOf(5, 5), server.rev(file))
        assertArrayEquals(byteArrayOf(5, 5), file.bytes)
        server.locked += file.id
        fails(Failure.READ_ONLY) { box.replace(file.id, byteArrayOf(6), server.rev(file)) }
    }

    @Test
    fun aNewFileNeverReplacesOne() {
        val folder = server.put("Árvíz", null)
        val made = box.create(folder.id, "Új \uD83D\uDD11 one.kdbx")
        assertEquals("Új \uD83D\uDD11 one.kdbx", server.nodes.getValue(made.id).name)
        assertEquals(folder.id, server.nodes.getValue(made.id).parent)
        // Dropbox takes names that differ in case only for the same.
        fails(Failure.CONFLICT) { box.create(folder.id, "Új \uD83D\uDD11 ONE.kdbx") }
        box.create(null, "Top.kdbx")
        fails(Failure.CONFLICT) { box.create(null, "Top.kdbx") }
    }

    @Test
    fun aTeamsSpaceIsOpenedByItsNumber() {
        assertNull(box.person().root)
        server.team = "77"
        val file = server.put("team.kdbx", byteArrayOf(1))
        assertEquals("77", box.person().root)
        assertEquals(listOf(file.id), api("77").databases().map { it.id })
        server.team = "78"
        fails(Failure.SIGN_IN) { api("77").databases() }
    }

    @Test
    fun waitsWhenBusyAndGivesUp() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        server.busy += listOf(503, 429)
        box.about(file.id)
        assertEquals(listOf(1_000L, 3_000L), waits)
        server.retryAfter = "3600"
        server.busy += 429
        fails(Failure.OFFLINE) { box.about(file.id) }
    }
}
