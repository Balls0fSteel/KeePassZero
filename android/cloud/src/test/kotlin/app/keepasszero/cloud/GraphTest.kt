package app.keepasszero.cloud

import app.keepasszero.core.ChangedMeanwhile
import app.keepasszero.core.Failure
import app.keepasszero.core.StorageException
import com.sun.net.httpserver.HttpServer
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import kotlin.random.Random
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class GraphTest {
    private val server = FakeGraph()
    private val login = SignIn(server, "client", "msauth://app.test/hash%3D", SignIn.microsoft)
    private val waits = ArrayList<Long>()
    private var refreshed = 0
    private val tokens by lazy { answer(server.approve(login.start()))!! }
    private var token = ""
    private val graph = Graph(server, { fresh ->
        if (token.isEmpty()) token = tokens.access
        if (fresh) { refreshed++; token = login.refresh(tokens.refresh!!).access }
        token
    }, FakeWeb.OWN, waits::add)

    private fun answer(url: String) = server.query(url).let { login.answer(it["state"], it["code"], it["error"]) }

    private fun fails(reason: Failure, action: () -> Unit) = try {
        action()
        fail("worked")
    } catch (e: StorageException) {
        assertEquals(reason, e.reason)
    }

    @Test
    fun checksumIsTheDescribedOne() {
        for (size in listOf(0, 1, 2, 14, 15, 19, 20, 21, 159, 160, 161, 5000)) {
            val bytes = Random(size).nextBytes(size)
            assertArrayEquals(FakeGraph.slowHash(bytes), quickXorHash(bytes))
        }
    }

    @Test
    fun signInTakesOnlyTheAnswerToItsOwnQuestionAndOnce() {
        assertNull(login.answer("anything", "the-code", null))
        val back = server.approve(login.start())
        assertNull(login.answer("another state", "the-code", null))
        assertNull(login.answer(null, "the-code", null))
        assertTrue(answer(back)!!.access.isNotEmpty())
        assertNull(answer(back))
        val state = server.query(login.start())["state"]
        fails(Failure.CANCELLED) { login.answer(state, null, "access_denied") }
        // A code meant for an earlier question.
        val old = server.approve(login.start())
        login.start()
        assertNull(answer(old))
    }

    @Test
    fun listsEveryPageAndFindsDatabases() {
        val folder = server.put("Folder & more", null)
        repeat(5) { server.put("file $it", byteArrayOf(1), folder.id) }
        server.put("mine.kdbx", byteArrayOf(1, 2), folder.id)
        server.pageSize = 2
        assertEquals(6, graph.list(folder.id).size)
        assertEquals(listOf("Folder & more"), graph.list(null).map { it.name })
        assertTrue(graph.list(null).single().isFolder)
        assertEquals("Folder & more", graph.search("kdbx").single().place)
    }

    @Test
    fun whatOthersShareIsAskedForInTheirDrive() {
        val bytes = Random(2).nextBytes(5_000)
        val file = server.share("theirs.kdbx", bytes)
        val folder = server.share("Theirs", null)
        val inside = server.put("inside.kdbx", byteArrayOf(5), folder.id)
        val (listedFolder, listedFile) = graph.list(null).partition { it.isFolder }.let { it.first.single() to it.second.single() }
        assertEquals("theirs.kdbx" to bytes.size.toLong(), listedFile.name to listedFile.size)
        assertEquals(setOf(listedFile.id, "drive-2/" + inside.id), graph.search("kdbx").map { it.id }.toSet())
        val (about, got) = graph.download(listedFile.id, 1 shl 20)
        assertArrayEquals(bytes, got)
        assertEquals(listedFile.id, about.item.id)
        graph.replace(listedFile.id, byteArrayOf(1, 2), about.tag)
        assertArrayEquals(byteArrayOf(1, 2), file.bytes)
        assertArrayEquals(byteArrayOf(5), graph.download(graph.list(listedFolder.id).single().id, 10).second)
        val made = graph.create(listedFolder.id, "new.kdbx")
        assertEquals(folder.id, server.nodes.getValue(made.id.substringAfter('/')).parent)
        // The own files keep their plain address.
        assertEquals(server.put("own.kdbx", bytes).id, graph.search("own").single().id)
    }

    @Test
    fun downloadsAreWholeAndBelongToTheirTag() {
        val bytes = Random(1).nextBytes(40_000)
        val file = server.put("a.kdbx", bytes)
        server.shortDownloads = 2
        val (about, got) = graph.download(file.id, 1 shl 20)
        assertArrayEquals(bytes, got)
        assertEquals(file.tag, about.tag)
        server.shortDownloads = 3
        fails(Failure.OFFLINE) { graph.download(file.id, 1 shl 20) }
        // An older description than the bytes: the right one is fetched.
        val old = graph.about(file.id)
        server.change(file.id, byteArrayOf(7))
        assertEquals(file.tag, graph.download(file.id, 1 shl 20, old).first.tag)
        fails(Failure.TOO_LARGE) { server.change(file.id, bytes); graph.download(file.id, 100) }
        server.hasHashes = false
        assertArrayEquals(bytes, graph.download(file.id, 1 shl 20).second)
    }

    @Test
    fun replacesOnlyTheVersionItKnows() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        val old = file.tag
        val big = Random(2).nextBytes(21 shl 20)
        val now = graph.replace(file.id, big, old)
        assertEquals(file.tag, now.tag)
        assertArrayEquals(big, file.bytes)
        try {
            graph.replace(file.id, byteArrayOf(3), old)
            fail("replaced another version")
        } catch (_: ChangedMeanwhile) {
        }
        assertArrayEquals(big, file.bytes)
    }

    @Test
    fun savedMeansOneDriveDescribesOurBytes() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        server.keepsOtherBytes = true
        fails(Failure.WRITE_NOT_KEPT) { graph.replace(file.id, byteArrayOf(2), file.tag) }
        server.keepsOtherBytes = false
        server.losesLastAnswer = true
        graph.replace(file.id, byteArrayOf(5, 5), file.tag)
        assertArrayEquals(byteArrayOf(5, 5), file.bytes)
        server.hasHashes = false
        server.losesLastAnswer = false
        graph.replace(file.id, byteArrayOf(6), file.tag)
        server.keepsOtherBytes = true
        fails(Failure.WRITE_NOT_KEPT) { graph.replace(file.id, byteArrayOf(7), file.tag) }
    }

    @Test
    fun aNewFileNeverReplacesOne() {
        val made = graph.create(null, "New one & more.kdbx")
        assertEquals("New one & more.kdbx", server.nodes.getValue(made.id).name)
        fails(Failure.CONFLICT) { graph.create(null, "New one & more.kdbx") }
    }

    @Test
    fun waitsWhenBusyRenewsATokenOnceAndGivesUp() {
        val file = server.put("a.kdbx", byteArrayOf(1))
        graph.about(file.id)
        server.busy += listOf(503, 429)
        graph.about(file.id)
        assertEquals(listOf(1_000L, 3_000L), waits)
        waits.clear()
        server.retryAfter = "2"
        server.busy += 429
        graph.about(file.id)
        assertEquals(listOf(2_000L), waits)
        server.retryAfter = "3600"
        server.busy += 429
        fails(Failure.OFFLINE) { graph.about(file.id) }
        server.expireAccess()
        graph.about(file.id)
        assertEquals(1, refreshed)
        fails(Failure.FILE_MISSING) { graph.about("gone") }
        server.expireAccess()
        server.signedOut = true
        fails(Failure.SIGN_IN) { graph.about(file.id) }
    }

    @Test
    fun theSystemsHttpKeepsToItsRules() {
        val web = HttpServer.create(InetSocketAddress(InetAddress.getLoopbackAddress(), 0), 0)
        var followed = false
        web.createContext("/move") { it.responseHeaders.add("Location", "/moved"); it.sendResponseHeaders(302, -1); it.close() }
        web.createContext("/moved") { followed = true; it.sendResponseHeaders(200, -1); it.close() }
        web.createContext("/echo") {
            val body = it.requestBody.readBytes()
            it.responseHeaders.add("X-Method", it.requestMethod)
            it.sendResponseHeaders(if (it.requestMethod == "PUT") 200 else 400, body.size.toLong() + 1)
            it.responseBody.use { out -> out.write(body); out.write(1) }
        }
        web.start()
        try {
            val base = "http://localhost:${web.address.port}"
            val http = SystemHttp(allowsPlain = true)
            val moved = http.send(Request("GET", "$base/move"), null)
            assertEquals(302 to "/moved", moved.code to moved.headers["location"])
            assertFalse(followed)
            val echo = http.send(Request("PUT", "$base/echo", body = byteArrayOf(4, 2)), null)
            assertArrayEquals(byteArrayOf(4, 2, 1), echo.body)
            assertEquals("PUT", echo.headers["x-method"])
            assertEquals(400, http.send(Request("POST", "$base/echo"), null).code)
            fails(Failure.TOO_LARGE) { http.send(Request("PUT", "$base/echo", body = ByteArray(99), limit = 50), null) }
            try {
                SystemHttp().send(Request("GET", "$base/move"), null)
                fail("sent without encryption")
            } catch (_: IOException) {
            }
        } finally {
            web.stop(0)
        }
    }
}
