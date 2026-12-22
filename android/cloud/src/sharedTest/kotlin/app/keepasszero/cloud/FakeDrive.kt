package app.keepasszero.cloud

import java.io.ByteArrayOutputStream
import java.io.IOException
import java.security.MessageDigest
import org.json.JSONArray
import org.json.JSONObject

/** Google's sign-in and Drive as their documentation describes them, for an app that sees chosen files only. */
internal class FakeDrive : FakeWeb() {
    override val page = "https://accounts.google.com/o/oauth2/v2/auth"
    override val scope = "https://www.googleapis.com/auth/drive.file"
    override val rotates = false
    override val uploads get() = log.count { it.startsWith("PUT $UPLOAD") }

    /** In the user's Drive, but never chosen for the app. */
    val hidden = HashSet<String>()
    val locked = HashSet<String>()
    val trashed = HashSet<String>()
    /** What the user picks on Google's page. */
    var choice: String? = null
    var isFull = false
    var revoked = false
    /** New names and shares: they change the tag of the old interface, but not the content. */
    var renames = 0
    var asked = emptyMap<String, String>()

    private var sessions = 0
    private class Session(val id: String, val etag: String, val size: Int) { val bytes = ByteArrayOutputStream() }
    private val open = HashMap<String, Session>()

    override fun newId() = "1" + super.newId().filter(Char::isDigit).padStart(32, 'x')

    fun head(node: Node) = "0B${node.id.takeLast(4)}v${node.version}"
    private fun etag(node: Node) = "\"${node.version}-$renames\""

    override fun approve(url: String): String {
        asked = query(url)
        check(asked["access_type"] == "offline")
        val answer = super.approve(url)
        if (asked["trigger_onepick"] != "true") return answer
        check(asked["prompt"] == "consent")
        val picked = choice ?: return answer
        hidden -= picked
        return "$answer&picked_file_ids=$picked"
    }

    @Synchronized
    override fun send(request: Request, cutter: Cutter?): Response {
        log += request.method + " " + request.url
        if (offline) throw IOException()
        if (request.url == "https://oauth2.googleapis.com/token") return token(request)
        if (request.url == "https://oauth2.googleapis.com/revoke") {
            check(request.method == "POST")
            if (query("?" + request.body!!.toString(Charsets.UTF_8))["token"] != access) return answer(400)
            revoked = true
            signedOut = true
            return answer(200)
        }
        if ("upload_id=" in request.url) return part(request)
        trouble(request)?.let { return it }
        val ask = if ('?' in request.url) query(request.url) else emptyMap()
        val path = request.url.substringBefore('?')
        if (path == "$API/about") {
            check(ask["fields"] == "user(permissionId,emailAddress,displayName)")
            return answer(200, JSONObject().put("user", JSONObject().put("permissionId", "0815").put("displayName", "Test Person")
                .put("emailAddress", "test@example.com")))
        }
        check(ask["supportsAllDrives"] == "true")
        if (path == "$API/files") return if (request.method == "GET") list(ask) else create(request)
        val id = path.substringAfterLast('/')
        val node = nodes[id]?.takeIf { it.id !in hidden && it.bytes != null } ?: return wrong(404, "notFound")
        return when {
            path.startsWith("$UPLOAD/files/") -> upload(request, ask, node)
            path.startsWith("$OLD/files/") -> {
                check(request.method == "GET" && ask["fields"] == "etag,headRevisionId,labels(trashed)")
                val now = answer(200, JSONObject().put("etag", etag(node)).put("headRevisionId", head(node))
                    .put("labels", JSONObject().put("trashed", node.id in trashed)))
                beforeUpload?.let { beforeUpload = null; it() }
                now
            }
            ask["alt"] == "media" -> {
                val bytes = node.bytes!!
                Response(200, emptyMap(), if (shortDownloads-- > 0) bytes.copyOf(bytes.size / 2) else bytes)
            }
            else -> answer(200, describe(node).put("trashed", node.id in trashed))
        }
    }

    private fun wrong(code: Int, reason: String) = answer(
        code, JSONObject().put("error", JSONObject().put("code", code).put("errors", JSONArray().put(JSONObject().put("reason", reason)))),
    )

    private fun describe(node: Node) = JSONObject().put("id", node.id).put("name", node.name)
        .put("mimeType", "application/octet-stream").put("size", node.bytes!!.size.toString())
        .put("modifiedTime", "2026-12-22T10:00:00.000Z").put("headRevisionId", head(node))
        .apply { if (hasHashes) put("sha256Checksum", sha(node.bytes!!)) }

    private fun list(ask: Map<String, String>): Response {
        check(ask["q"] == "trashed = false and mimeType != 'application/vnd.google-apps.folder'")
        val all = nodes.values.filter { it.bytes != null && it.id !in hidden && it.id !in trashed }
        val from = ask["pageToken"]?.toInt() ?: 0
        val json = JSONObject().put("files", JSONArray(all.drop(from).take(pageSize).map(::describe)))
        if (from + pageSize < all.size) json.put("nextPageToken", "${from + pageSize}")
        return answer(200, json)
    }

    private fun create(request: Request): Response {
        val file = JSONObject(request.body!!.toString(Charsets.UTF_8))
        return answer(200, describe(put(file.getString("name"), ByteArray(0))))
    }

    private fun upload(request: Request, ask: Map<String, String>, node: Node): Response {
        check(request.method == "PUT")
        // The real one would replace whatever is there.
        val guard = request.headers.getValue("If-Match")
        if (node.id in locked) return wrong(403, "insufficientFilePermissions")
        if (isFull) return wrong(403, "storageQuotaExceeded")
        if (guard != etag(node)) return wrong(412, "conditionNotMet")
        if (ask["uploadType"] == "media") {
            check(request.body!!.size <= 5_000_000)
            return keep(node, request.body!!)
        }
        check(ask["uploadType"] == "resumable")
        val key = "session-${++sessions}"
        open[key] = Session(node.id, guard, request.headers.getValue("X-Upload-Content-Length").toInt())
        return answer(200, headers = mapOf("location" to "${request.url}&upload_id=$key"))
    }

    private fun part(request: Request): Response {
        check("Authorization" !in request.headers)
        val session = open.getValue(query(request.url).getValue("upload_id"))
        val body = request.body!!
        val from = session.bytes.size()
        check(request.headers["Content-Range"] == "bytes $from-${from + body.size - 1}/${session.size}")
        session.bytes.write(body)
        if (session.bytes.size() < session.size) {
            check(body.size % (256 * 1024) == 0)
            return answer(308, headers = mapOf("range" to "bytes=0-${session.bytes.size() - 1}"))
        }
        val node = nodes.getValue(session.id)
        if (session.etag != etag(node)) return wrong(412, "conditionNotMet")
        return keep(node, session.bytes.toByteArray())
    }

    private fun keep(node: Node, bytes: ByteArray): Response {
        change(node.id, if (keepsOtherBytes) bytes + 0 else bytes)
        if (losesLastAnswer) throw IOException()
        return answer(200, JSONObject().put("id", node.id))
    }

    private companion object {
        const val API = "https://www.googleapis.com/drive/v3"
        const val OLD = "https://www.googleapis.com/drive/v2"
        const val UPLOAD = "https://www.googleapis.com/upload/drive/v2"
        fun sha(bytes: ByteArray) = MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
    }
}
