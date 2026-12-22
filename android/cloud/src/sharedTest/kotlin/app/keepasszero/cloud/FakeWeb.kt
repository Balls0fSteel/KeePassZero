package app.keepasszero.cloud

import java.net.URLDecoder
import java.security.MessageDigest
import java.util.Base64
import org.json.JSONObject

/**
 * What the simulated services share: files in memory, a sign-in, and troubles on demand. They
 * are strict: a wrong header, address or token is refused, as the real ones would.
 */
internal abstract class FakeWeb : Http {
    class Node(
        val id: String, var name: String, val parent: String?, var bytes: ByteArray?, val drive: String = OWN,
        /** Only the top of a drive of someone else: whether it stands in the user's own top folder. */
        val isShared: Boolean = false,
    ) {
        var version = 1
        val tag get() = "\"c:{$id},$version\""
    }

    val nodes = LinkedHashMap<String, Node>().apply { put("root", Node("root", "root", null, null)) }
    val log = ArrayList<String>()
    private var made = 0

    var offline = false
    var signedOut = false
    var hasHashes = true
    var pageSize = 200
    /** Answers these codes first, one per request to the service itself. */
    val busy = ArrayDeque<Int>()
    var retryAfter: String? = null
    /** Runs once, right before the question for an upload is looked at. */
    var beforeUpload: (() -> Unit)? = null
    /** Takes the whole upload, but its last answer never arrives. */
    var losesLastAnswer = false
    /** Cuts this many downloads short. */
    var shortDownloads = 0
    var keepsOtherBytes = false

    protected var challenge: String? = null
    protected var refresh = "refresh-1"
    protected var access = "access-1"
    protected var issued = 1
    fun put(name: String, bytes: ByteArray?, parent: String = "root"): Node =
        Node(newId(), name, parent, bytes, nodes[parent]?.drive ?: OWN).also { nodes[it.id] = it }

    /** Something in another person's drive that the user may use and has in the own top folder. */
    fun share(name: String, bytes: ByteArray?): Node =
        Node("OTHER" + newId(), name, "their-root", bytes, "drive-2", true).also { nodes[it.id] = it }

    fun change(id: String, bytes: ByteArray) = nodes.getValue(id).run { this.bytes = bytes; version++ }

    fun expireAccess() { access = "access-x" }

    protected open fun newId() = "ID!${++made}"

    protected abstract val page: String
    protected abstract val scope: String
    /** Whether using the lasting token brings another one. */
    protected abstract val rotates: Boolean
    /** How often an upload was begun. */
    abstract val uploads: Int

    /** What the user does in the browser. Returns the address the browser then opens. */
    open fun approve(url: String): String {
        val asked = query(url)
        check(url.startsWith("$page?"))
        check(asked["response_type"] == "code" && asked["code_challenge_method"] == "S256")
        check(asked["scope"] == scope)
        challenge = asked.getValue("code_challenge")
        return asked.getValue("redirect_uri") + "?code=the-code&state=" + encoded(asked.getValue("state"))
    }

    fun query(url: String) = url.substringAfter('?').split('&')
        .associate { it.substringBefore('=') to URLDecoder.decode(it.substringAfter('='), "UTF-8") }

    protected fun answer(code: Int, json: JSONObject = JSONObject(), headers: Map<String, String> = emptyMap()) =
        Response(code, headers, json.toString().toByteArray())

    protected fun token(request: Request): Response {
        val form = query("?" + request.body!!.toString(Charsets.UTF_8))
        val refused = answer(400, JSONObject().put("error", "invalid_grant"))
        check("client_secret" !in form)
        when (form["grant_type"]) {
            "authorization_code" -> {
                val hash = MessageDigest.getInstance("SHA-256").digest(form.getValue("code_verifier").toByteArray())
                val given = Base64.getUrlEncoder().withoutPadding().encodeToString(hash)
                if (form["code"] != "the-code" || given != challenge) return refused
                signedOut = false
            }
            "refresh_token" -> if (signedOut || form["refresh_token"] != refresh) return refused
            else -> return refused
        }
        issued++
        access = "access-$issued"
        val json = JSONObject().put("access_token", access).put("expires_in", 3600)
        if (rotates || form["grant_type"] == "authorization_code") {
            refresh = "refresh-$issued"
            json.put("refresh_token", refresh)
        }
        return answer(200, json)
    }

    /** The troubles that come before any answer: a wrong token, a busy service. */
    protected fun trouble(request: Request): Response? {
        if (request.headers["Authorization"] != "Bearer $access") return answer(401)
        return busy.removeFirstOrNull()?.let { code ->
            answer(code, headers = retryAfter?.let { mapOf("retry-after" to it) }.orEmpty())
        }
    }

    companion object {
        const val OWN = "drive-1"
    }
}
