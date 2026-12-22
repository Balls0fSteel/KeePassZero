package app.keepasszero.cloud

import java.io.IOException
import java.net.URLDecoder
import java.util.Base64
import org.json.JSONArray
import org.json.JSONObject

/** Microsoft's sign-in and OneDrive as their documentation describes them. */
internal class FakeGraph : FakeWeb() {
    override val page = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize"
    override val scope = "https://graph.microsoft.com/Files.ReadWrite offline_access"
    override val rotates = true
    override val uploads get() = log.count { "createUploadSession" in it }

    private class Upload(val id: String, val size: Int) { val bytes = java.io.ByteArrayOutputStream() }
    private val open = HashMap<String, Upload>()

    @Synchronized
    override fun send(request: Request, cutter: Cutter?): Response {
        log += request.method + " " + request.url
        if (offline) throw IOException()
        val url = request.url
        return when {
            url.startsWith("https://login.microsoftonline.com/") -> token(request)
            url.startsWith("https://graph.microsoft.com/v1.0/") -> service(request)
            url.startsWith("https://files.example/") -> files(request)
            else -> error("unknown host")
        }
    }

    private fun service(request: Request): Response {
        trouble(request)?.let { return it }
        val drive = Regex("https://graph.microsoft.com/v1.0/drives/([^/]+)(/items/.*)").matchEntire(request.url)
        val asks = drive?.groupValues?.get(1)?.let { URLDecoder.decode(it, "UTF-8") } ?: OWN
        val whole = drive?.groupValues?.get(2) ?: request.url.removePrefix("https://graph.microsoft.com/v1.0/me/drive")
        val path = whole.substringBefore('?')
        val asked = if ('?' in whole) query(whole) else emptyMap()
        if (path.isEmpty()) {
            return answer(200, JSONObject().put("id", OWN).put("owner", JSONObject()
                .put("user", JSONObject().put("displayName", "Test Person"))))
        }
        if (path.startsWith("/root/search(q='")) {
            val text = URLDecoder.decode(path.substringAfter("'").substringBeforeLast("'"), "UTF-8")
            // As seen on the real one: the same file more than once.
            val hits = nodes.values.filter { it.parent != null && text in it.name }
            return page(hits + hits.take(1), request.url, asked)
        }
        val (id, rest) = if (path.startsWith("/root")) "root" to path.removePrefix("/root")
        else path.removePrefix("/items/").let { URLDecoder.decode(it.substringBefore('/').substringBefore(':'), "UTF-8") to
            it.dropWhile { c -> c != '/' && c != ':' } }
        val node = nodes[id] ?: return answer(404)
        // As the real one: another drive's item is no valid question to this drive.
        if (node.drive != asks) return answer(400, JSONObject().put("error", JSONObject().put("code", "invalidRequest")))
        return when {
            request.method == "GET" && rest.isEmpty() -> answer(200, describe(node))
            request.method == "GET" && rest == "/children" -> 
                page(nodes.values.filter { it.parent == id || (id == "root" && it.isShared) }, request.url, asked)
            request.method == "GET" && rest == "/content" ->
                answer(302, headers = mapOf("location" to "https://files.example/down/" + encoded(id)))
            request.method == "POST" && rest == "/createUploadSession" -> {
                beforeUpload?.let { beforeUpload = null; it() }
                if (request.headers["If-Match"] != node.tag) return answer(412)
                val key = "https://files.example/up/${open.size}"
                open[key] = Upload(id, 0)
                answer(200, JSONObject().put("uploadUrl", key))
            }
            request.method == "PUT" && rest.startsWith(":/") && rest.endsWith(":/content") -> {
                check(asked["@microsoft.graph.conflictBehavior"] == "fail")
                val name = URLDecoder.decode(rest.removePrefix(":/").removeSuffix(":/content"), "UTF-8")
                if (nodes.values.any { it.parent == id && it.name == name }) return answer(409)
                answer(201, describe(put(name, request.body!!, id)))
            }
            else -> answer(400)
        }
    }

    private fun page(all: List<Node>, url: String, asked: Map<String, String>): Response {
        val from = asked["\$skiptoken"]?.toInt() ?: 0
        val json = JSONObject().put("value", JSONArray().apply { all.drop(from).take(pageSize).forEach { put(listed(it)) } })
        if (from + pageSize < all.size) {
            json.put("@odata.nextLink", url.substringBefore("&\$skiptoken") + "&\$skiptoken=${from + pageSize}")
        }
        return answer(200, json)
    }

    /** What is in another drive is listed as a stand-in: the facts are one level down. */
    private fun listed(node: Node): JSONObject = if (!node.isShared) describe(node) else JSONObject()
        .put("id", "LINK!" + node.id).put("name", node.name).put("parentReference", JSONObject().put("driveId", OWN))
        .put("remoteItem", describe(node))

    private fun describe(node: Node) = JSONObject().apply {
        put("id", node.id).put("name", node.name).put("cTag", node.tag).put("size", node.bytes?.size ?: 0)
        put("lastModifiedDateTime", "2026-12-22T10:00:00Z")
        put("parentReference", JSONObject().put("driveId", node.drive).put("name", nodes[node.parent]?.name.orEmpty()))
        val bytes = node.bytes
        if (bytes == null) put("folder", JSONObject()) else put("file", JSONObject().apply {
            if (hasHashes) put("hashes", JSONObject()
                .put("quickXorHash", Base64.getEncoder().encodeToString(slowHash(bytes))))
        })
    }

    /** Where the bytes go. Our token has no business there. */
    private fun files(request: Request): Response {
        check("Authorization" !in request.headers)
        if (request.method == "GET") {
            val bytes = nodes[URLDecoder.decode(request.url.substringAfterLast('/'), "UTF-8")]?.bytes ?: return answer(404)
            if (shortDownloads > 0) {
                shortDownloads--
                return Response(200, emptyMap(), bytes.copyOf(bytes.size / 2))
            }
            return Response(200, emptyMap(), bytes)
        }
        val upload = open[request.url] ?: return answer(404)
        if (request.method == "DELETE") {
            open.remove(request.url)
            return answer(204)
        }
        val (from, to, size) = Regex("bytes (\\d+)-(\\d+)/(\\d+)").matchEntire(request.headers.getValue("Content-Range"))!!
            .destructured.toList().map { it.toInt() }
        val body = request.body!!
        check(from == upload.bytes.size() && body.size == to - from + 1)
        check(to + 1 == size || body.size % (320 * 1024) == 0)
        upload.bytes.write(body)
        if (to + 1 < size) return answer(202)
        val kept = upload.bytes.toByteArray()
        change(upload.id, if (keepsOtherBytes) kept + 0 else kept)
        open.remove(request.url)
        if (losesLastAnswer) throw IOException()
        return answer(200, describe(nodes.getValue(upload.id)))
    }

    companion object {
        /** The same checksum the slow way, bit by bit on one big number, to check ours against. */
        fun slowHash(bytes: ByteArray): ByteArray {
            val bits = BooleanArray(160)
            bytes.forEachIndexed { i, byte ->
                for (b in 0 until 8) {
                    if (byte.toInt() shr b and 1 == 1) ((i.toLong() * 11 + b) % 160).toInt().let { bits[it] = !bits[it] }
                }
            }
            for (b in 0 until 64) if (bytes.size.toLong() shr b and 1L == 1L) bits[96 + b] = !bits[96 + b]
            return ByteArray(20) { i -> (0 until 8).sumOf { b -> if (bits[i * 8 + b]) 1 shl b else 0 }.toByte() }
        }
    }
}
