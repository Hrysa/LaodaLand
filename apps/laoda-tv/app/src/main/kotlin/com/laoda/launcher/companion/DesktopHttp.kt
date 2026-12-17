package com.laoda.launcher.companion

import org.json.JSONObject
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

/** One bounded HTTP/1.1 request per TLS connection. No files, forwarding, or chunked bodies. */
internal object DesktopHttp {
    data class Request(val authorization: String, val body: String)

    fun read(input: InputStream): Request {
        var budget = 4_096
        fun line(): String = buildString {
            while (budget-- > 0) {
                val byte = input.read()
                if (byte < 0) throw EOFException()
                if (byte == '\n'.code && endsWith("\r")) { setLength(length - 1); return@buildString }
                if (byte !in 32..126 && byte != '\r'.code && byte != '\t'.code) throw IOException("Invalid header")
                append(byte.toChar())
            }
            throw IOException("Headers too large")
        }
        if (line() != "POST /v1/desktop HTTP/1.1") throw IOException("Invalid request line")
        val headers = mutableMapOf<String, String>()
        while (true) {
            val line = line()
            if (line.isEmpty()) break
            val colon = line.indexOf(':')
            if (colon <= 0) throw IOException("Invalid header")
            val name = line.substring(0, colon).lowercase(java.util.Locale.ROOT)
            if (headers.put(name, line.substring(colon + 1).trim()) != null) throw IOException("Duplicate header")
        }
        if ("transfer-encoding" in headers) throw IOException("Transfer encoding unsupported")
        val size = headers["content-length"]?.toIntOrNull()?.takeIf { it in 1..8_192 } ?: throw IOException("Invalid body size")
        val bytes = ByteArray(size)
        var offset = 0
        while (offset < size) {
            val count = input.read(bytes, offset, size - offset)
            if (count < 0) throw EOFException()
            offset += count
        }
        return Request(headers["authorization"].orEmpty(), bytes.toString(Charsets.UTF_8))
    }

    fun write(output: OutputStream, code: Int, response: JSONObject) {
        val bytes = response.toString().toByteArray()
        val label = when (code) { 200 -> "OK"; 401 -> "Unauthorized"; else -> "Bad Request" }
        output.write(("HTTP/1.1 $code $label\r\nContent-Type: application/json; charset=utf-8\r\n" +
            "Cache-Control: no-store\r\nContent-Length: ${bytes.size}\r\nConnection: close\r\n\r\n").toByteArray())
        output.write(bytes)
        output.flush()
    }
}
