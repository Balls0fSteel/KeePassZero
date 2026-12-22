package app.keepasszero.cloud

import app.keepasszero.core.ChangedMeanwhile
import app.keepasszero.core.CloudItem
import app.keepasszero.core.Failure
import app.keepasszero.core.StorageException
import java.io.IOException
import java.time.Instant
import java.util.Base64
import org.json.JSONObject

/**
 * OneDrive through Microsoft Graph, for one account. [own] is the account's drive; the ID of an
 * item in another one, shared with the user, is "drive/item".
 */
internal class Graph(
    http: Http, token: (Boolean) -> String, private val own: String? = null, pause: (Long) -> Unit = Thread::sleep,
) : Service(http, token, pause) {
    /** The account goes by its drive. */
    override fun person(): Person {
        val drive = json(call("GET", BASE))
        val owner = drive.optJSONObject("owner")
        val person = owner?.optJSONObject("user") ?: owner?.optJSONObject("group")
        val label = listOf("email", "displayName").map { person?.optString(it).orEmpty() }.firstOrNull { it.isNotBlank() }
        return Person(drive.getString("id"), label ?: "OneDrive")
    }

    override fun list(folder: String?): List<CloudItem> =
        pages((if (folder == null) "$BASE/root" else item(folder)) + "/children?\$top=200&\$select=$LISTED")

    override fun databases() = search("kdbx")

    fun search(text: String): List<CloudItem> =
        pages("$BASE/root/search(q='${encoded(text.replace("'", "''"))}')?\$top=200&\$select=$LISTED")

    private fun pages(first: String): List<CloudItem> {
        var next: String? = first
        val found = ArrayList<CloudItem>()
        while (next != null && found.size < MAX_LISTED) {
            // The token goes only to the service itself.
            if (!next.startsWith(ORIGIN)) throw StorageException(Failure.INTERNAL)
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

    override fun about(id: String) = read(json(call("GET", item(id))))

    override fun fetch(id: String, limit: Int, cutter: Cutter?): Response {
        var response = call("GET", item(id) + "/content", limit = limit, cutter = cutter)
        var hops = 0
        while (response.code in 301..308 && hops++ < 3) {
            val to = response.headers["location"] ?: throw IOException()
            // The address carries its own permission: ours is not for that server.
            response = http.send(Request("GET", to, limit = limit), cutter)
        }
        if (response.code != 200) fail(response)
        return response
    }

    override fun hash(bytes: ByteArray): String = Base64.getEncoder().encodeToString(quickXorHash(bytes))

    override fun upload(id: String, bytes: ByteArray, tag: String): RemoteFile? {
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
            runCatching { http.send(Request("DELETE", to), null) }
            throw e
        }
        return null
    }

    override fun create(folder: String?, name: String): CloudItem {
        val parent = if (folder == null) "$BASE/root" else item(folder)
        val response = call(
            "PUT", "$parent:/${encoded(name)}:/content?@microsoft.graph.conflictBehavior=fail",
            mapOf("Content-Type" to "application/octet-stream"), ByteArray(0),
        )
        return read(json(response)).item
    }

    private fun item(id: String) =
        if ('/' !in id) "$BASE/items/${encoded(id)}"
        else "${ORIGIN}v1.0/drives/${encoded(id.substringBefore('/'))}/items/${encoded(id.substringAfter('/'))}"

    private fun read(json: JSONObject): RemoteFile {
        // What others share is listed as a stand-in that names the real one in their drive.
        val real = json.optJSONObject("remoteItem") ?: json
        fun text(key: String) = real.optString(key).ifEmpty { json.optString(key) }
        fun parent(key: String) = listOf(real, json)
            .firstNotNullOfOrNull { it.optJSONObject("parentReference")?.optString(key)?.ifEmpty { null } }
        val drive = parent("driveId")
        val id = real.optString("id").ifEmpty { json.getString("id") }
        return RemoteFile(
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

    override fun fail(response: Response): Nothing = throw when (response.code) {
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
        const val ORIGIN = "https://graph.microsoft.com/"
        const val BASE = "${ORIGIN}v1.0/me/drive"
        const val LISTED = "id,name,size,folder,file,lastModifiedDateTime,parentReference,remoteItem"
        const val MAX_LISTED = 20_000
        /** A multiple of 320 KiB, as the service demands, and below its 60 MiB. */
        const val PART = 32 * 320 * 1024
    }
}
