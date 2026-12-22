package app.keepasszero.cloud

import java.io.IOException
import org.json.JSONArray
import org.json.JSONObject

/** Dropbox's sign-in and files as its documentation and published API specification describe them. */
internal class FakeDropbox : FakeWeb() {
    override val page = "https://www.dropbox.com/oauth2/authorize"
    override val scope = "account_info.read files.metadata.read files.content.read files.content.write"
    override val rotates = false
    override val uploads get() = log.count { it.endsWith("/files/upload") }

    /** The user is in a team, whose space only opens with its number. */
    var team: String? = null
    /** The user may only read these. */
    val locked = HashSet<String>()
    var revoked = false

    private var made = 0
    override fun newId() = "id:a4ayc_80_OEAAAAAAAAA${++made}"
    private val open = HashMap<String, java.io.ByteArrayOutputStream>()

    override fun approve(url: String): String {
        check(query(url)["token_access_type"] == "offline")
        return super.approve(url)
    }

    fun rev(node: Node) = "%012x".format(node.id.hashCode().toLong().and(0xffffffff) * 4096 + node.version)

    @Synchronized
    override fun send(request: Request, cutter: Cutter?): Response {
        log += request.method + " " + request.url
        if (offline) throw IOException()
        check(request.method == "POST")
        if (request.url == "https://api.dropboxapi.com/oauth2/token") return token(request)
        val isContent = request.url.startsWith("https://content.dropboxapi.com/2/")
        check(isContent || request.url.startsWith("https://api.dropboxapi.com/2/"))
        trouble(request)?.let { return it }
        request.headers["Dropbox-API-Path-Root"].let { header ->
            val root = header?.let(::JSONObject)
            if (root != null && (root.getString(".tag") != "root" || root.getString("root") != team)) return answer(422)
            // As a team member without it: the files of the team are not there.
            if (team != null && root == null && "/files/" in request.url) return wrong("path/not_found")
        }
        val path = request.url.substringAfter("/2/")
        val body = request.body!!
        if (!isContent) {
            if (request.headers["Content-Type"] != "application/json") return answer(400)
            val text = body.toString(Charsets.UTF_8)
            return rpc(path, if (text == "null") null else JSONObject(text))
        }
        if (request.headers["Content-Type"] != "application/octet-stream") return answer(400)
        val header = request.headers.getValue("Dropbox-API-Arg")
        check(header.all { it.code in 0x20..0x7e })
        if (body.size > 150 shl 20) return wrong("payload_too_large")
        return content(path, JSONObject(header), body)
    }

    private fun wrong(why: String) = answer(409, JSONObject().put("error_summary", "$why/...").put("error", JSONObject()))

    private fun rpc(path: String, ask: JSONObject?): Response = when (path) {
        "users/get_current_account" -> {
            check(ask == null)
            answer(200, JSONObject().put("account_id", "dbid:AAH4f99").put("name", JSONObject().put("display_name", "Test Person"))
                .put("root_info", JSONObject().put("home_namespace_id", "5").put("root_namespace_id", team ?: "5")))
        }
        "auth/token/revoke" -> { check(ask == null); revoked = true; signedOut = true; Response(200, emptyMap(), "null".toByteArray()) }
        "files/list_folder" -> {
            check(ask!!.getInt("limit") in 1..2000)
            val where = ask.getString("path")
            check(where != "/")
            val folder = if (where.isEmpty()) nodes.getValue("root") else find(where)
            if (folder == null) wrong("path/not_found") else page("list", folder.id, 0)
        }
        "files/list_folder/continue" -> more(ask!!)
        "files/search_v2" -> {
            val options = ask!!.getJSONObject("options")
            check(options.getInt("max_results") in 1..1000 && options.getBoolean("filename_only"))
            check(options.getJSONArray("file_extensions").getString(0) == ask.getString("query"))
            page("search", ask.getString("query"), 0)
        }
        "files/search/continue_v2" -> more(ask!!)
        "files/get_metadata" -> find(ask!!.getString("path"))?.let { answer(200, describe(it)) } ?: wrong("path/not_found")
        else -> answer(400)
    }

    private fun more(ask: JSONObject) = ask.getString("cursor").split('|').let { (kind, what, from) -> page(kind, what, from.toInt()) }

    private fun page(kind: String, what: String, from: Int): Response {
        val all = if (kind == "list") nodes.values.filter { it.parent == what }
        // "Duplicate results may be returned across pages."
        else nodes.values.filter { it.bytes != null && it.name.endsWith(".$what") }.let { it + it.take(1) }
        val part = all.drop(from).take(pageSize).map {
            if (kind == "list") describe(it) else JSONObject().put("metadata", JSONObject().put(".tag", "metadata").put("metadata", describe(it)))
        }
        return answer(200, JSONObject().put(if (kind == "list") "entries" else "matches", JSONArray(part))
            .put("has_more", from + pageSize < all.size).put("cursor", "$kind|$what|${from + pageSize}"))
    }

    private fun path(node: Node): String = if (node.parent == null) "" else path(nodes.getValue(node.parent)) + "/" + node.name

    private fun find(path: String): Node? {
        check(path.startsWith("/") || path.startsWith("id:"))
        return nodes.values.firstOrNull { it.parent != null && (it.id == path || path(it).equals(path, ignoreCase = true)) }
    }

    private fun describe(node: Node) = JSONObject().apply {
        put(".tag", if (node.bytes == null) "folder" else "file").put("id", node.id).put("name", node.name)
        put("path_display", path(node)).put("path_lower", path(node).lowercase())
        node.bytes?.let {
            put("rev", rev(node)).put("size", it.size).put("server_modified", "2026-12-22T10:00:00Z")
            put("content_hash", slowHash(it))
        }
    }

    private fun content(path: String, ask: JSONObject, body: ByteArray): Response = when (path) {
        "files/download" -> {
            val bytes = find(ask.getString("path"))?.bytes
            when {
                bytes == null -> wrong("path/not_found")
                shortDownloads-- > 0 -> Response(200, emptyMap(), bytes.copyOf(bytes.size / 2))
                else -> Response(200, emptyMap(), bytes)
            }
        }
        "files/upload" ->
            if (ask.has("content_hash") && ask.getString("content_hash") != slowHash(body)) wrong("content_hash_mismatch")
            else commit(ask, body)
        "files/upload_session/start" -> {
            val key = "session-${open.size}"
            open[key] = java.io.ByteArrayOutputStream().apply { write(body) }
            answer(200, JSONObject().put("session_id", key))
        }
        "files/upload_session/append_v2", "files/upload_session/finish" -> {
            val cursor = ask.getJSONObject("cursor")
            val session = open.getValue(cursor.getString("session_id"))
            if (cursor.getInt("offset") != session.size()) wrong("incorrect_offset")
            else {
                session.write(body)
                if (path.endsWith("finish")) commit(ask.getJSONObject("commit"), session.toByteArray())
                else Response(200, emptyMap(), "null".toByteArray())
            }
        }
        else -> answer(400)
    }

    private fun commit(ask: JSONObject, bytes: ByteArray): Response {
        beforeUpload?.let { beforeUpload = null; it() }
        // Without these Dropbox would make a second file, or bring back a deleted one.
        check(!ask.getBoolean("autorename") && ask.getBoolean("strict_conflict"))
        val where = ask.getString("path")
        val old = find(where)
        if (old != null && old.id in locked) return wrong("path/no_write_permission")
        val mode = ask.optJSONObject("mode")
        val node = if (mode == null) {
            check(ask.getString("mode") == "add")
            if (old != null) return wrong("path/conflict/file")
            val parent = where.substringBeforeLast('/')
            put(where.substringAfterLast('/'), bytes, if (parent.isEmpty()) "root" else find(parent)!!.id)
        } else {
            check(mode.getString(".tag") == "update")
            if (old == null || mode.getString("update") != rev(old)) return wrong("path/conflict/file")
            old.also { change(it.id, if (keepsOtherBytes) bytes + 0 else bytes) }
        }
        if (losesLastAnswer) throw IOException()
        return answer(200, describe(node))
    }

    companion object {
        private const val FOUR_MIB = 4 * 1024 * 1024

        /** The checksum as the documentation puts it, to check ours against. */
        fun slowHash(bytes: ByteArray): String {
            fun sha(part: ByteArray) = java.security.MessageDigest.getInstance("SHA-256").digest(part)
            val parts = (0..bytes.size / FOUR_MIB).map { bytes.copyOfRange(it * FOUR_MIB, minOf((it + 1) * FOUR_MIB, bytes.size)) }
            return sha(parts.filter { it.isNotEmpty() }.fold(ByteArray(0)) { all, part -> all + sha(part) })
                .joinToString("") { "%02x".format(it) }
        }
    }
}
