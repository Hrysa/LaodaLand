package com.laoda.launcher.cloud

import org.json.JSONArray
import org.json.JSONObject
import java.net.HttpCookie
import java.net.URI

// Credentials deliberately have no generated data-class toString().
class CloudAccount(val id: String, val userId: String, val name: String, val cookies: JSONArray)
data class CloudEntry(val id: String, val name: String, val directory: Boolean, val size: Long,
    val video: Boolean = isVideoName(name))
fun isVideoName(name: String): Boolean = name.substringAfterLast('.', "").lowercase(java.util.Locale.ROOT) in
    setOf("mp4", "mkv", "mov", "m4v", "ts", "m2ts", "mts", "flv", "webm", "avi", "wmv", "mpg", "mpeg", "vob", "3gp", "rmvb", "rm", "m3u8")
data class CloudPage(val entries: List<CloudEntry>, val hasMore: Boolean)
class CloudFailure(val userMessage: String, val needsLogin: Boolean = false) : Exception(userMessage)

/** Private jar per account. Cookies can only be sent to their original domain/path. */
class QuarkCookies(saved: JSONArray = JSONArray()) {
    private val values = mutableListOf<JSONObject>()
    init { for (i in 0 until saved.length()) values += JSONObject(saved.getJSONObject(i).toString()) }

    @Synchronized fun receive(uri: URI, headers: Map<String?, List<String>>) {
        headers.filterKeys { it.equals("Set-Cookie", true) }.values.flatten().forEach { raw ->
            val parsed = try { HttpCookie.parse(raw) } catch (_: IllegalArgumentException) { emptyList() }
            parsed.forEach { cookie ->
                val hostOnly = cookie.domain.isNullOrBlank()
                val domain = if (hostOnly) uri.host else cookie.domain.trimStart('.').lowercase()
                // Reject servers attempting to set cookies for an unrelated or public domain.
                if (domain != "quark.cn" && !domain.endsWith(".quark.cn")) return@forEach
                if (uri.host != domain && !uri.host.endsWith(".$domain")) return@forEach
                val path = cookie.path?.takeIf { it.startsWith('/') }
                    ?: uri.path.substringBeforeLast('/', "").let { if (it.isEmpty()) "/" else it }
                values.removeAll { it.optString("name") == cookie.name && it.optString("domain") == domain && it.optString("path") == path }
                if (cookie.maxAge == 0L) return@forEach
                val expiry = if (cookie.maxAge < 0) Long.MAX_VALUE else
                    System.currentTimeMillis() + cookie.maxAge.coerceAtMost(315360000L) * 1000
                values += JSONObject().put("name", cookie.name).put("value", cookie.value)
                    .put("domain", domain).put("path", path).put("hostOnly", hostOnly)
                    .put("secure", cookie.secure).put("expires", expiry)
            }
        }
    }

    @Synchronized fun header(uri: URI): String {
        values.removeAll { it.optLong("expires") <= System.currentTimeMillis() }
        return values.filter {
            val domain = it.getString("domain")
            val path = it.getString("path")
            (uri.host == domain || (!it.getBoolean("hostOnly") && uri.host.endsWith(".$domain"))) &&
                (uri.path == path || uri.path.startsWith(if (path.endsWith('/')) path else "$path/")) &&
                (!it.getBoolean("secure") || uri.scheme == "https")
        }.sortedByDescending { it.getString("path").length }
            .joinToString("; ") { "${it.getString("name")}=${it.getString("value")}" }
    }

    @Synchronized fun value(uri: URI, name: String): String? = header(uri).split("; ")
        .firstOrNull { it.startsWith("$name=") }?.substringAfter('=')?.takeIf { it.isNotEmpty() }

    @Synchronized fun snapshot(): JSONArray = JSONArray().also { array -> values.forEach { array.put(JSONObject(it.toString())) } }
}
