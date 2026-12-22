package app.keepasszero.cloud

import app.keepasszero.core.Failure
import app.keepasszero.core.StorageException
import java.io.IOException
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.URL

internal class Request(
    val method: String, val url: String,
    val headers: Map<String, String> = emptyMap(), val body: ByteArray? = null, val limit: Int = 4 shl 20,
)

/** Header names are in lower case. */
internal class Response(val code: Int, val headers: Map<String, String>, val body: ByteArray) {
    val text get() = body.toString(Charsets.UTF_8)
}

/** Lets a request that runs be cut off from another thread. */
internal class Cutter {
    private var cut = false
    private var action: (() -> Unit)? = null

    fun onCut(new: () -> Unit) {
        synchronized(this) { if (!cut) { action = new; return } }
        new()
    }

    fun cut() = synchronized(this) { cut = true; action }?.invoke()
    val isCut get() = synchronized(this) { cut }
}

/** One request, one answer; throws IOException without one. Follows no redirect by itself. */
internal fun interface Http {
    fun send(request: Request, cutter: Cutter?): Response
}

/** The system's own HTTPS with its certificate checks. No cookies, no cache. */
internal class SystemHttp(private val allowsPlain: Boolean = false) : Http {
    override fun send(request: Request, cutter: Cutter?): Response {
        val url = URL(request.url)
        if (url.protocol != "https" && !allowsPlain) throw IOException()
        val connection = url.openConnection() as HttpURLConnection
        cutter?.onCut(connection::disconnect)
        try {
            connection.requestMethod = request.method
            connection.instanceFollowRedirects = false
            connection.useCaches = false
            connection.connectTimeout = CONNECT_MS
            connection.readTimeout = READ_MS
            request.headers.forEach(connection::setRequestProperty)
            // Without a body a POST must still say so.
            val body = request.body ?: if (request.method == "POST") ByteArray(0) else null
            if (body != null) {
                connection.doOutput = true
                connection.setFixedLengthStreamingMode(body.size)
                connection.outputStream.use { it.write(body) }
            }
            val code = connection.responseCode
            val stream = if (code >= 400) connection.errorStream else connection.inputStream
            val headers = connection.headerFields.entries
                .mapNotNull { (name, values) -> name?.lowercase()?.let { it to values.last() } }.toMap()
            return Response(code, headers, stream?.use { readAll(it, request.limit) } ?: ByteArray(0))
        } finally {
            connection.disconnect()
        }
    }

    private fun readAll(from: InputStream, limit: Int): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        val part = ByteArray(1 shl 16)
        while (true) {
            val n = from.read(part)
            if (n < 0) return out.toByteArray()
            if (out.size() + n > limit) throw StorageException(Failure.TOO_LARGE)
            out.write(part, 0, n)
        }
    }

    private companion object {
        const val CONNECT_MS = 15_000
        const val READ_MS = 30_000
    }
}
