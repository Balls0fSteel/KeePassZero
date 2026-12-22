package app.keepasszero.cloud

import app.keepasszero.core.ChangedMeanwhile
import app.keepasszero.core.CloudItem
import app.keepasszero.core.Failure
import app.keepasszero.core.StorageException
import java.security.MessageDigest
import java.time.Instant
import org.json.JSONArray
import org.json.JSONObject

/**
 * Dropbox, for one account. The ID of an item stays the same when it is moved or renamed.
 * [root] is the space of a team, which its members otherwise do not see.
 */
internal class Dropbox(
    http: Http, token: (Boolean) -> String, private val root: String? = null, pause: (Long) -> Unit = Thread::sleep,
) : Service(http, token, pause) {
    override fun person(): Person {
        val account = json(ask("users/get_current_account", null))
        val spaces = account.optJSONObject("root_info")
        val top = spaces?.optString("root_namespace_id")?.ifEmpty { null }
        val label = account.optString("email").ifEmpty { account.optJSONObject("name")?.optString("display_name").orEmpty() }
        return Person(
            account.getString("account_id"), label.ifEmpty { "Dropbox" },
            top.takeIf { it != spaces?.optString("home_namespace_id") },
        )
    }

    override fun list(folder: String?): List<CloudItem> {
        val first = JSONObject().put("path", folder.orEmpty()).put("limit", 2_000)
        return pages("files/list_folder", "files/list_folder/continue", first) { page ->
            page.getJSONArray("entries").objects()
        }
    }

    override fun databases(): List<CloudItem> {
        val options = JSONObject().put("filename_only", true).put("max_results", 1_000)
            .put("file_extensions", JSONArray().put("kdbx"))
        val first = JSONObject().put("query", "kdbx").put("options", options)
        return pages("files/search_v2", "files/search/continue_v2", first) { page ->
            page.getJSONArray("matches").objects().mapNotNull { it.optJSONObject("metadata")?.optJSONObject("metadata") }
        }
    }

    private fun JSONArray.objects() = (0 until length()).map(::getJSONObject)

    private fun pages(
        path: String, more: String, first: JSONObject, entries: (JSONObject) -> List<JSONObject>,
    ): List<CloudItem> {
        val found = ArrayList<CloudItem>()
        var page = json(ask(path, first))
        while (true) {
            entries(page).filter { it.optString(".tag") in KINDS }.mapTo(found) { read(it).item }
            if (!page.optBoolean("has_more") || found.size >= MAX_LISTED) break
            page = json(ask(more, JSONObject().put("cursor", page.getString("cursor"))))
        }
        // Both may name an item twice, as Dropbox says itself.
        return found.distinctBy { it.id }
    }

    override fun about(id: String) = read(json(ask("files/get_metadata", JSONObject().put("path", id))))

    override fun fetch(id: String, limit: Int, cutter: Cutter?) =
        content("files/download", JSONObject().put("path", id), ByteArray(0), limit, cutter)

    override fun upload(id: String, bytes: ByteArray, tag: String): RemoteFile {
        val commit = commit(id, JSONObject().put(".tag", "update").put("update", tag))
        if (bytes.size <= PART) return read(json(content("files/upload", commit.put("content_hash", hash(bytes)), bytes)))
        val start = content("files/upload_session/start", JSONObject().put("close", false), bytes.copyOf(PART))
        val session = json(start).getString("session_id")
        var at = PART
        while (true) {
            val end = minOf(at + PART, bytes.size)
            val part = bytes.copyOfRange(at, end)
            val arg = JSONObject().put("cursor", JSONObject().put("session_id", session).put("offset", at))
            if (end == bytes.size) {
                return read(json(content("files/upload_session/finish", arg.put("commit", commit), part)))
            }
            content("files/upload_session/append_v2", arg.put("close", false), part)
            at = end
        }
    }

    override fun create(folder: String?, name: String): CloudItem {
        val parent = if (folder == null) "" else
            json(ask("files/get_metadata", JSONObject().put("path", folder))).getString("path_lower")
        return try {
            read(json(content("files/upload", commit("$parent/$name", "add"), ByteArray(0)))).item
        } catch (_: ChangedMeanwhile) {
            throw StorageException(Failure.CONFLICT)
        }
    }

    /** Strict: also a deleted file, or one with the same bytes, counts as another version. */
    private fun commit(path: String, mode: Any) = JSONObject().put("path", path).put("mode", mode)
        .put("autorename", false).put("strict_conflict", true).put("mute", true)

    override fun signOut() {
        ask("auth/token/revoke", null)
    }

    override fun hash(bytes: ByteArray) = dropboxHash(bytes)

    private fun read(json: JSONObject) = RemoteFile(
        CloudItem(
            json.getString("id"), json.optString("name"), json.optString(".tag") == "folder", json.optLong("size"),
            runCatching { Instant.parse(json.optString("server_modified")).toEpochMilli() }.getOrNull(),
            json.optString("path_display").substringBeforeLast('/').substringAfterLast('/').ifEmpty { null },
        ),
        json.optString("rev"), json.optString("content_hash").ifEmpty { null },
    )

    private fun ask(path: String, argument: JSONObject?) = call(
        "POST", "https://api.dropboxapi.com/2/$path", space + ("Content-Type" to "application/json"),
        (argument?.toString() ?: "null").toByteArray(),
    )

    private fun content(path: String, argument: JSONObject, body: ByteArray, limit: Int = 4 shl 20, cutter: Cutter? = null) = call(
        "POST", "https://content.dropboxapi.com/2/$path",
        space + mapOf("Dropbox-API-Arg" to ascii(argument), "Content-Type" to "application/octet-stream"), body, limit, cutter,
    )

    private val space = if (root == null) emptyMap() else
        mapOf("Dropbox-API-Path-Root" to ascii(JSONObject().put(".tag", "root").put("root", root)))

    /** A header holds plain letters only. */
    private fun ascii(json: JSONObject) = buildString {
        for (c in json.toString()) if (c.code < 0x7f) append(c) else append("\\u%04x".format(c.code))
    }

    /** What went wrong, from the general to the special: "path/conflict/file/...". */
    private fun why(response: Response) =
        runCatching { JSONObject(response.text).getString("error_summary").split('/') }.getOrDefault(emptyList())

    override fun isBusy(response: Response) = super.isBusy(response) ||
        (response.code == 409 && "too_many_write_operations" in why(response))

    override fun fail(response: Response): Nothing {
        val why = why(response)
        throw when (response.code) {
            // 422: the team's space moved, and a sign-in tells where to.
            401, 422 -> StorageException(Failure.SIGN_IN)
            403 -> StorageException(Failure.NO_ACCESS)
            409 -> if ("conflict" in why) ChangedMeanwhile() else StorageException(when {
                "not_found" in why -> Failure.FILE_MISSING
                why.any { it.endsWith("insufficient_space") } -> Failure.NO_SPACE
                why.any { it in REFUSED } -> Failure.READ_ONLY
                "restricted_content" in why -> Failure.NO_ACCESS
                "payload_too_large" in why -> Failure.TOO_LARGE
                why.any { it in PASSING } -> Failure.OFFLINE
                else -> Failure.INTERNAL
            })
            else -> StorageException(if (response.code >= 500 || response.code == 429) Failure.OFFLINE else Failure.INTERNAL)
        }
    }

    private companion object {
        val KINDS = setOf("file", "folder")
        const val MAX_LISTED = 20_000
        /** Below the 150 MiB of one request, and small enough to send again. */
        const val PART = 32 shl 20
        val REFUSED = setOf("no_write_permission", "access_restricted", "operation_suppressed", "locked")
        val PASSING = setOf("too_many_write_operations", "content_hash_mismatch", "reset")
    }
}

/** Dropbox's checksum: SHA-256 of the SHA-256 of every 4 MiB, in hexadecimal. */
internal fun dropboxHash(bytes: ByteArray): String {
    val whole = MessageDigest.getInstance("SHA-256")
    for (at in bytes.indices step BLOCK) {
        val block = MessageDigest.getInstance("SHA-256")
        block.update(bytes, at, minOf(BLOCK, bytes.size - at))
        whole.update(block.digest())
    }
    return whole.digest().joinToString("") { "%02x".format(it) }
}

private const val BLOCK = 4 shl 20
