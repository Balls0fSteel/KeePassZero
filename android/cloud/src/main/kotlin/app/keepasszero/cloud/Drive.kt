package app.keepasszero.cloud

import app.keepasszero.core.ChangedMeanwhile
import app.keepasszero.core.CloudItem
import app.keepasszero.core.Failure
import app.keepasszero.core.StorageException
import app.keepasszero.core.sha256
import java.io.IOException
import java.time.Instant
import org.json.JSONObject

/**
 * Google Drive, for one account. The app sees only the files the user chose for it on Google's
 * page and those it made, so there are no folders here.
 */
internal class Drive(
    http: Http, token: (Boolean) -> String, pause: (Long) -> Unit = Thread::sleep,
) : Service(http, token, pause) {
    override fun person(): Person {
        val user = json(call("GET", "$FILES_API/about?fields=user(permissionId,emailAddress,displayName)")).getJSONObject("user")
        val label = listOf("emailAddress", "displayName").map { user.optString(it) }.firstOrNull { it.isNotBlank() }
        return Person(user.getString("permissionId"), label ?: "Google Drive")
    }

    override fun list(folder: String?): List<CloudItem> {
        require(folder == null)
        val first = "$FILES_API/files?pageSize=1000&corpora=user&includeItemsFromAllDrives=true&supportsAllDrives=true" +
            "&q=" + encoded("trashed = false and mimeType != '$FOLDER'") + "&fields=" + encoded("nextPageToken,files($FIELDS)")
        val found = ArrayList<CloudItem>()
        var next = ""
        do {
            val page = json(call("GET", if (next.isEmpty()) first else "$first&pageToken=${encoded(next)}"))
            val files = page.getJSONArray("files")
            for (i in 0 until files.length()) found += read(files.getJSONObject(i)).item
            next = page.optString("nextPageToken")
        } while (next.isNotEmpty() && found.size < MAX_LISTED)
        return found.distinctBy { it.id }
    }

    override fun databases() = list(null)

    override fun about(id: String): RemoteFile {
        val file = json(call("GET", "${file(id)}&fields=" + encoded("$FIELDS,trashed")))
        // Still answers for weeks after the user deleted it, but nobody would look for a change there.
        if (file.optBoolean("trashed")) throw StorageException(Failure.FILE_MISSING)
        return read(file)
    }

    override fun fetch(id: String, limit: Int, cutter: Cutter?) =
        call("GET", "${file(id)}&alt=media", limit = limit, cutter = cutter)

    /**
     * Version 3 of the interface cannot name what an upload replaces. Version 2 can, with a tag
     * that also changes with a new name or a new share: then we look again.
     */
    override fun upload(id: String, bytes: ByteArray, tag: String): RemoteFile? {
        repeat(ATTEMPTS) {
            val now = json(call("GET", "$OLD_API/files/${encoded(id)}?supportsAllDrives=true&fields=" + encoded("etag,headRevisionId,labels(trashed)")))
            if (now.optJSONObject("labels")?.optBoolean("trashed") == true || version(now) != tag) throw ChangedMeanwhile()
            try {
                send(id, bytes, now.getString("etag"))
                return null
            } catch (_: ChangedMeanwhile) {
            }
        }
        throw ChangedMeanwhile()
    }

    private fun send(id: String, bytes: ByteArray, etag: String) {
        val to = "$UPLOADS/files/${encoded(id)}?supportsAllDrives=true&fields=id&uploadType="
        val guard = mapOf("If-Match" to etag)
        if (bytes.size <= SMALL) {
            call("PUT", to + "media", guard + ("Content-Type" to BYTES), bytes)
            return
        }
        val start = guard + mapOf(
            "Content-Type" to "application/json", "X-Upload-Content-Type" to BYTES, "X-Upload-Content-Length" to "${bytes.size}",
        )
        val session = call("PUT", to + "resumable", start, "{}".toByteArray()).headers["location"] ?: throw IOException()
        if (!session.startsWith("$ORIGIN/")) throw StorageException(Failure.INTERNAL)
        var at = 0
        while (at < bytes.size) {
            val end = minOf(at + PART, bytes.size)
            val range = mapOf("Content-Range" to "bytes $at-${end - 1}/${bytes.size}")
            // No token: the address carries its own permission.
            val response = again { http.send(Request("PUT", session, range, bytes.copyOfRange(at, end)), null) }
            if (response.code >= 400) fail(response)
            if (end < bytes.size && (response.code != 308 || response.headers["range"]?.endsWith("-${end - 1}") != true)) throw IOException()
            at = end
        }
    }

    /** Drive itself would keep two files of one name side by side. */
    override fun create(folder: String?, name: String): CloudItem {
        if (list(folder).any { it.name.equals(name, ignoreCase = true) }) throw StorageException(Failure.CONFLICT)
        val file = JSONObject().put("name", name).put("mimeType", BYTES)
        val made = call(
            "POST", "$FILES_API/files?supportsAllDrives=true&fields=" + encoded(FIELDS),
            mapOf("Content-Type" to "application/json"), file.toString().toByteArray(),
        )
        return read(json(made)).item
    }

    override fun signOut() {
        val form = "token=${encoded(token(false))}".toByteArray()
        http.send(Request("POST", REVOKE, mapOf("Content-Type" to "application/x-www-form-urlencoded"), form), null)
    }

    override fun hash(bytes: ByteArray) = sha256(bytes)

    private fun file(id: String) = "$FILES_API/files/${encoded(id)}?supportsAllDrives=true"

    /** Changes with the content only. A file that never had any has none. */
    private fun version(json: JSONObject) = json.optString("headRevisionId").ifEmpty { "none" }

    private fun read(json: JSONObject) = RemoteFile(
        CloudItem(
            json.getString("id"), json.optString("name"), json.optString("mimeType") == FOLDER, json.optLong("size"),
            runCatching { Instant.parse(json.optString("modifiedTime")).toEpochMilli() }.getOrNull(),
        ),
        version(json), json.optString("sha256Checksum").ifEmpty { null },
    )

    private fun why(response: Response) = runCatching {
        JSONObject(response.text).getJSONObject("error").getJSONArray("errors").getJSONObject(0).getString("reason")
    }.getOrDefault("")

    override fun isBusy(response: Response) = super.isBusy(response) || (response.code == 403 && why(response) in HURRIED)

    override fun fail(response: Response): Nothing = throw when (response.code) {
        412 -> ChangedMeanwhile()
        401 -> StorageException(Failure.SIGN_IN)
        403 -> StorageException(when (why(response)) {
            in HURRIED -> Failure.OFFLINE
            "storageQuotaExceeded", "teamDriveFileLimitExceeded" -> Failure.NO_SPACE
            "insufficientFilePermissions", "fileNotModifiable", "cannotModifyContent", "contentRestricted" -> Failure.READ_ONLY
            // The user did not agree to all that was asked for.
            "insufficientPermissions" -> Failure.SIGN_IN
            else -> Failure.NO_ACCESS
        })
        404 -> StorageException(Failure.FILE_MISSING)
        413 -> StorageException(Failure.TOO_LARGE)
        else -> StorageException(if (response.code >= 500 || response.code == 429) Failure.OFFLINE else Failure.INTERNAL)
    }

    private companion object {
        const val ORIGIN = "https://www.googleapis.com"
        const val FILES_API = "$ORIGIN/drive/v3"
        const val OLD_API = "$ORIGIN/drive/v2"
        const val UPLOADS = "$ORIGIN/upload/drive/v2"
        const val REVOKE = "https://oauth2.googleapis.com/revoke"
        const val FIELDS = "id,name,mimeType,size,modifiedTime,headRevisionId,sha256Checksum"
        const val FOLDER = "application/vnd.google-apps.folder"
        const val BYTES = "application/octet-stream"
        const val MAX_LISTED = 20_000
        const val ATTEMPTS = 3
        /** What one request may bring. */
        const val SMALL = 5_000_000
        /** A multiple of 256 KiB, as the service demands. */
        const val PART = 8 shl 20
        val HURRIED = setOf("userRateLimitExceeded", "rateLimitExceeded", "sharingRateLimitExceeded")
    }
}
