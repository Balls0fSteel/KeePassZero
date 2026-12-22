package app.keepasszero.cloud

import app.keepasszero.core.ChangedMeanwhile
import app.keepasszero.core.CloudItem
import app.keepasszero.core.Failure
import app.keepasszero.core.StorageException
import java.io.IOException
import java.time.Instant
import java.util.Base64
import org.json.JSONObject

/** A file as OneDrive describes it. [tag] changes with the content. */
internal class DriveFile(val item: CloudItem, val tag: String, val hash: String?)

/**
 * OneDrive through Microsoft Graph, for one account. [token] true asks for a new one. [own] is the
 * account's drive; the ID of an item in another one, shared with the user, is "drive/item".
 */
internal class Graph(
    private val http: Http, private val token: (Boolean) -> String,
    private val pause: (Long) -> Unit = Thread::sleep, private val own: String? = null,
    private val base: String = "https://graph.microsoft.com/v1.0/me/drive",
) {
    /** The drive's ID and its owner's name. */
    fun drive(): Pair<String, String> {
        val drive = json(call("GET", base))
        val owner = drive.optJSONObject("owner")
        val person = owner?.optJSONObject("user") ?: owner?.optJSONObject("group")
        val label = listOf("email", "displayName").map { person?.optString(it).orEmpty() }.firstOrNull { it.isNotBlank() }
        return drive.getString("id") to (label ?: "OneDrive")
    }

    fun list(folder: String?): List<CloudItem> =
        pages((if (folder == null) "$base/root" else item(folder)) + "/children?\$top=200&\$select=$LISTED")

    fun search(text: String): List<CloudItem> =
        pages("$base/root/search(q='${encoded(text.replace("'", "''"))}')?\$top=200&\$select=$LISTED")

    private fun pages(first: String): List<CloudItem> {
        var next: String? = first
        val found = ArrayList<CloudItem>()
        while (next != null && found.size < MAX_LISTED) {
            // The token goes only to the service itself.
            if (!next.startsWith(origin)) throw StorageException(Failure.INTERNAL)
            val page = json(call("GET", next))
            val values = page.getJSONArray("value")
            for (i in 0 until values.length()) {
                val value = values.getJSONObject(i)
                val real = value.optJSONObject("remoteItem") ?: value
                if (real.has("folder") || real.has("file")) found += read(value).item
            }
            next = page.optString("@odata.nextLink").ifEmpty { null }
        }
        // The real search gives some files twice, and a page can shift while we read.
        return found.distinctBy { it.id }
    }

    fun about(id: String): DriveFile = read(json(call("GET", item(id))))

    /** The content that belongs to the description returned with it. */
    fun download(id: String, limit: Int, known: DriveFile? = null, cutter: Cutter? = null): Pair<DriveFile, ByteArray> {
        var file = known ?: about(id)
        repeat(ATTEMPTS) {
            if (file.item.size > limit) throw StorageException(Failure.TOO_LARGE)
            if (file.item.size == 0L) return file to ByteArray(0)
            var response = call("GET", item(id) + "/content", limit = limit, cutter = cutter)
            var hops = 0
            while (response.code in 301..308 && hops++ < 3) {
                val to = response.headers["location"] ?: throw IOException()
                // The address carries its own permission: ours is not for that server.
                response = http.send(Request("GET", to, limit = limit), cutter)
            }
            if (response.code != 200) fail(response)
            val bytes = response.body
            if (matches(file, bytes)) return file to bytes
            val now = about(id)
            // Not every file has a checksum; the same tag before and after will do then.
            if (file.hash == null && now.tag == file.tag && now.item.size == bytes.size.toLong()) return now to bytes
            file = now
        }
        // Cut short each time, or changed each time.
        throw StorageException(Failure.OFFLINE)
    }

    private fun matches(file: DriveFile, bytes: ByteArray) = file.hash != null && holds(file, bytes)

    private fun holds(file: DriveFile, bytes: ByteArray) =
        file.item.size == bytes.size.toLong() && file.hash == Base64.getEncoder().encodeToString(quickXorHash(bytes))

    /** Replaces the version with this [tag] only. Returns once OneDrive describes exactly [bytes]. */
    fun replace(id: String, bytes: ByteArray, tag: String): DriveFile {
        require(bytes.isNotEmpty())
        val session = call(
            "POST", item(id) + "/createUploadSession", mapOf("If-Match" to tag, "Content-Type" to "application/json"),
            """{"item":{"@microsoft.graph.conflictBehavior":"replace"}}""".toByteArray(),
        )
        val to = json(session).getString("uploadUrl")
        try {
            var at = 0
            while (at < bytes.size) {
                val end = minOf(at + PART, bytes.size)
                val range = mapOf("Content-Range" to "bytes $at-${end - 1}/${bytes.size}")
                // No token: the address carries its own permission.
                val response = again { http.send(Request("PUT", to, range, bytes.copyOfRange(at, end)), null) }
                if (response.code !in 200..202) fail(response)
                at = end
            }
        } catch (e: Exception) {
            if (e is IOException || (e is StorageException && e.reason == Failure.OFFLINE)) {
                // The last answer may be what got lost.
                val now = runCatching { about(id) }.getOrNull()
                if (now != null && now.tag != tag && isThere(id, now, bytes)) return now
            }
            runCatching { http.send(Request("DELETE", to), null) }
            throw e
        }
        val now = about(id)
        if (!isThere(id, now, bytes)) throw StorageException(Failure.WRITE_NOT_KEPT)
        return now
    }

    private fun isThere(id: String, now: DriveFile, bytes: ByteArray) =
        if (now.hash != null) holds(now, bytes)
        else now.item.size == bytes.size.toLong() && download(id, bytes.size, now).second.contentEquals(bytes)

    fun create(folder: String?, name: String): CloudItem {
        val parent = if (folder == null) "$base/root" else item(folder)
        val response = call(
            "PUT", "$parent:/${encoded(name)}:/content?@microsoft.graph.conflictBehavior=fail",
            mapOf("Content-Type" to "application/octet-stream"), ByteArray(0),
        )
        return read(json(response)).item
    }

    private val origin = base.split("/").take(3).joinToString("/") + "/"
    private fun item(id: String) =
        if ('/' !in id) "$base/items/${encoded(id)}"
        else "${origin}v1.0/drives/${encoded(id.substringBefore('/'))}/items/${encoded(id.substringAfter('/'))}"

    private fun read(json: JSONObject): DriveFile {
        // What others share is listed as a stand-in that names the real one in their drive.
        val real = json.optJSONObject("remoteItem") ?: json
        fun text(key: String) = real.optString(key).ifEmpty { json.optString(key) }
        fun parent(key: String) = listOf(real, json)
            .firstNotNullOfOrNull { it.optJSONObject("parentReference")?.optString(key)?.ifEmpty { null } }
        val drive = parent("driveId")
        val id = real.optString("id").ifEmpty { json.getString("id") }
        return DriveFile(
            CloudItem(
                if (drive == null || drive.equals(own, ignoreCase = true)) id else "$drive/$id",
                json.optString("name").ifEmpty { real.optString("name") }, real.has("folder"),
                if (real.has("size")) real.getLong("size") else json.optLong("size"),
                runCatching { Instant.parse(text("lastModifiedDateTime")).toEpochMilli() }.getOrNull(), parent("name"),
            ),
            text("cTag").ifEmpty { text("eTag") },
            real.optJSONObject("file")?.optJSONObject("hashes")?.optString("quickXorHash")?.ifEmpty { null },
        )
    }

    private fun json(response: Response) = try {
        JSONObject(response.text)
    } catch (_: org.json.JSONException) {
        // A sign-in page of a hotel network, say.
        throw StorageException(Failure.OFFLINE)
    }

    /** Asks the service itself, with the token; a redirect is handed back. */
    private fun call(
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
    private fun again(send: () -> Response): Response {
        var response = send()
        for (wait in longArrayOf(1_000, 3_000)) {
            if (response.code !in BUSY) break
            val told = response.headers["retry-after"]?.toLongOrNull()?.times(1000)
            if (told != null && told > MAX_WAIT_MS) break
            pause(told ?: wait)
            response = send()
        }
        return response
    }

    private fun fail(response: Response): Nothing = throw when (response.code) {
        412 -> ChangedMeanwhile()
        401 -> StorageException(Failure.SIGN_IN)
        403 -> StorageException(Failure.READ_ONLY)
        404, 410 -> StorageException(Failure.FILE_MISSING)
        409 -> StorageException(Failure.CONFLICT)
        413 -> StorageException(Failure.TOO_LARGE)
        507 -> StorageException(Failure.NO_SPACE)
        423 -> StorageException(Failure.READ_ONLY)
        else -> StorageException(if (response.code >= 500 || response.code == 429) Failure.OFFLINE else Failure.INTERNAL)
    }

    private companion object {
        const val ATTEMPTS = 3
        const val LISTED = "id,name,size,folder,file,lastModifiedDateTime,parentReference,remoteItem"
        const val MAX_LISTED = 20_000
        const val MAX_WAIT_MS = 10_000L
        /** A multiple of 320 KiB, as the service demands, and below its 60 MiB. */
        const val PART = 32 * 320 * 1024
        val BUSY = setOf(429, 500, 502, 503, 504)
    }
}
