package com.laoda.launcher.playback

import org.json.JSONObject
import java.security.MessageDigest

data class PlaybackRecord(val request: PlaybackRequest, val position: Long, val duration: Long,
    val updated: Long, val completed: Boolean, val preview: Boolean) {
    val resumePosition: Long get() = if (completed) 0 else position
}

/** Only source references enter this codec. A PlayableSource, URL, cookie or token is never accepted. */
object PlaybackHistory {
    private fun fileKey(request: PlaybackRequest) = if (request.provider == "sakura") "${request.collectionId}:${request.fileId}" else request.fileId
    private fun hash(value: String) = MessageDigest.getInstance("SHA-256").digest(value.toByteArray(Charsets.UTF_8))
        .joinToString("") { "%02x".format(it.toInt() and 255) }
    fun key(request: PlaybackRequest) = hash("${request.provider}\u0000${request.accountIdentity.ifEmpty { request.accountId }}\u0000${fileKey(request)}")
    fun legacyKey(request: PlaybackRequest) = hash("${request.provider}\u0000${request.accountId}\u0000${fileKey(request)}")
    fun sameSource(a: PlaybackRequest, b: PlaybackRequest) = a.provider == b.provider && fileKey(a) == fileKey(b) &&
        (if (a.accountIdentity.isNotBlank() && b.accountIdentity.isNotBlank()) a.accountIdentity == b.accountIdentity else a.accountId == b.accountId)

    fun source(request: PlaybackRequest): JSONObject {
        require(request.validOrigin() && request.storesProgress)
        return JSONObject().put("provider", request.provider).put("account", request.accountId)
            .put("id", request.fileId).put("title", request.title.take(512).ifBlank { "视频" })
            .put("path", request.originPath).put("accountIdentity", request.accountIdentity).put("collection", request.collectionId)
    }
    private fun request(source: JSONObject): PlaybackRequest? = PlaybackRequest(source.optString("provider"),
        source.optString("account"), source.optString("id"), source.optString("title", "视频"), source.optString("path"),
        source.optString("accountIdentity"), source.optString("collection")).takeIf { it.validOrigin() && it.storesProgress }

    fun records(data: JSONObject): List<PlaybackRecord> = data.keys().asSequence().mapNotNull { key ->
        val item = data.optJSONObject(key) ?: return@mapNotNull null
        val origin = item.optJSONObject("origin")?.let { request(it) } ?: return@mapNotNull null
        val duration = item.optLong("duration").coerceAtLeast(0)
        val position = item.optLong("watchedPosition", item.optLong("position")).coerceAtLeast(0).let { if (duration > 0) it.coerceAtMost(duration) else it }
        PlaybackRecord(origin, position, duration, item.optLong("updated"), item.optBoolean("completed"), item.optBoolean("preview"))
    }.sortedByDescending { it.updated }.take(200).toList()

    fun resume(data: JSONObject, request: PlaybackRequest): Long = if (!request.storesProgress) 0 else
        (data.optJSONObject(key(request)) ?: data.optJSONObject(legacyKey(request)))?.optLong("position")?.coerceAtLeast(0) ?: 0

    fun update(data: JSONObject, request: PlaybackRequest, position: Long, duration: Long, updated: Long,
        recordHistory: Boolean, preview: Boolean = false): JSONObject {
        require(request.validOrigin())
        if (!request.storesProgress) return data
        val key = key(request); val legacy = legacyKey(request)
        val previous = data.optJSONObject(key) ?: data.optJSONObject(legacy)
        val end = duration.takeIf { it > 0 } ?: previous?.optLong("duration")?.coerceAtLeast(0) ?: 0
        val current = position.coerceAtLeast(0).let { if (end > 0) it.coerceAtMost(end) else it }
        val complete = end > 0 && end - current < minOf(15_000L, (end / 20).coerceAtLeast(1))
        val item = JSONObject().put("position", if (complete) 0 else current)
            .put("updated", if (!recordHistory && previous?.has("origin") == true) previous.optLong("updated") else updated)
        if (recordHistory) {
            item.put("origin", source(request)).put("watchedPosition", current).put("duration", end)
                .put("completed", complete).put("preview", preview)
        } else if (previous?.has("origin") == true) {
            for (field in listOf("origin", "watchedPosition", "duration", "completed", "preview"))
                if (previous.has(field)) item.put(field, previous.get(field))
        }
        if (legacy != key) data.remove(legacy)
        data.put(key, item)
        data.keys().asSequence().toList().sortedByDescending { data.optJSONObject(it)?.optLong("updated") ?: 0 }
            .drop(200).forEach { data.remove(it) }
        return data
    }
}
