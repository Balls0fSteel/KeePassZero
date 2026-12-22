package app.keepasszero.cloud

import app.keepasszero.core.ChangedMeanwhile
import app.keepasszero.core.CloudItem
import app.keepasszero.core.Failure
import app.keepasszero.core.StorageException
import java.io.IOException
import org.json.JSONObject

/** A file as its service describes it. [tag] changes with the content. */
internal class RemoteFile(val item: CloudItem, val tag: String, val hash: String?)

/** Whoever signed in. [root]: the space to work in, where the service has more than one. */
internal class Person(val id: String, val label: String, val root: String? = null)

/**
 * The files of one account at one service, and how to ask for them safely. [token] true asks for
 * a new one. What a service does in its own way is abstract here.
 */
internal abstract class Service(
    protected val http: Http, protected val token: (Boolean) -> String, private val pause: (Long) -> Unit,
) {
    abstract fun person(): Person
    abstract fun list(folder: String?): List<CloudItem>

    /** Databases anywhere in the account; other files may be among them. */
    abstract fun databases(): List<CloudItem>
    abstract fun about(id: String): RemoteFile

    /** An empty file. Fails with [Failure.CONFLICT] when the name is taken. */
    abstract fun create(folder: String?, name: String): CloudItem

    /** The user signs out: ends the access at the service too, where that is possible. */
    open fun signOut() = Unit

    protected abstract fun fetch(id: String, limit: Int, cutter: Cutter?): Response
    /** Replaces the version with this [tag] only, else [ChangedMeanwhile]. Null: ask how it is now. */
    protected abstract fun upload(id: String, bytes: ByteArray, tag: String): RemoteFile?
    /** The service's own checksum, as it writes it. */
    protected abstract fun hash(bytes: ByteArray): String
    protected abstract fun fail(response: Response): Nothing
    protected open fun isBusy(response: Response) = response.code in BUSY

    /** The content that belongs to the description returned with it. */
    fun download(id: String, limit: Int, known: RemoteFile? = null, cutter: Cutter? = null): Pair<RemoteFile, ByteArray> {
        var file = known ?: about(id)
        repeat(ATTEMPTS) {
            if (file.item.size > limit) throw StorageException(Failure.TOO_LARGE)
            if (file.item.size == 0L) return file to ByteArray(0)
            val bytes = fetch(id, limit, cutter).body
            if (file.hash != null && holds(file, bytes)) return file to bytes
            val now = about(id)
            // Not every file has a checksum; the same tag before and after will do then.
            if (file.hash == null && now.tag == file.tag && now.item.size == bytes.size.toLong()) return now to bytes
            file = now
        }
        // Cut short each time, or changed each time.
        throw StorageException(Failure.OFFLINE)
    }

    /** Replaces the version with this [tag] only. Returns once the service describes exactly [bytes]. */
    fun replace(id: String, bytes: ByteArray, tag: String): RemoteFile {
        require(bytes.isNotEmpty())
        val now = try {
            upload(id, bytes, tag) ?: about(id)
        } catch (e: Exception) {
            if (e is IOException || (e is StorageException && e.reason == Failure.OFFLINE)) {
                // The last answer may be what got lost.
                val now = runCatching { about(id) }.getOrNull()
                if (now != null && now.tag != tag && isThere(id, now, bytes)) return now
            }
            throw e
        }
        if (!isThere(id, now, bytes)) throw StorageException(Failure.WRITE_NOT_KEPT)
        return now
    }

    private fun holds(file: RemoteFile, bytes: ByteArray) =
        file.item.size == bytes.size.toLong() && file.hash == hash(bytes)

    private fun isThere(id: String, now: RemoteFile, bytes: ByteArray) =
        if (now.hash != null) holds(now, bytes)
        else now.item.size == bytes.size.toLong() && download(id, bytes.size, now).second.contentEquals(bytes)

    protected fun json(response: Response) = try {
        JSONObject(response.text)
    } catch (_: org.json.JSONException) {
        // A sign-in page of a hotel network, say.
        throw StorageException(Failure.OFFLINE)
    }

    /** Asks the service itself, with the token; a redirect is handed back. */
    protected fun call(
        method: String, url: String, headers: Map<String, String> = emptyMap(), body: ByteArray? = null,
        limit: Int = 4 shl 20, cutter: Cutter? = null,
    ): Response {
        fun ask(fresh: Boolean) = again {
            http.send(Request(method, url, headers + ("Authorization" to "Bearer ${token(fresh)}"), body, limit), cutter)
        }
        var response = ask(false)
        if (response.code == 401) response = ask(true)
        if (response.code >= 400) fail(response)
        return response
    }

    /** Waits as told when the service is busy, a little and not for ever. */
    protected fun again(send: () -> Response): Response {
        var response = send()
        for (wait in longArrayOf(1_000, 3_000)) {
            if (!isBusy(response)) break
            val told = response.headers["retry-after"]?.toLongOrNull()?.times(1000)
            if (told != null && told > MAX_WAIT_MS) break
            pause(told ?: wait)
            response = send()
        }
        return response
    }

    private companion object {
        const val ATTEMPTS = 3
        const val MAX_WAIT_MS = 10_000L
        val BUSY = setOf(429, 500, 502, 503, 504)
    }
}
