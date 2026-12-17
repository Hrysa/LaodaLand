package com.laoda.launcher.playback

import android.content.Context
import android.util.AtomicFile
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest
import java.util.Locale

/** Public quality metadata only; a disabled variant never exposes its URL to the UI. */
data class PlaybackQuality(
    val id: String, val nominalHeight: Int, val width: Int, val height: Int,
    val bitrate: Long, val available: Boolean, val restriction: String = "", val displayName: String = ""
) {
    val label: String get() = displayName.ifEmpty { (when (id) {
        "low" -> "流畅"; "normal" -> "标清"; "high" -> "高清"; "super" -> "超清"; "2k" -> "2K"; "4k" -> "4K"
        else -> "${nominalHeight}P"
    }) } + if (width > 0 && height > 0) "（${width}×${height}）" else ""
    val rateLabel: String get() = if (bitrate > 0) String.format(Locale.CHINA, "%.2f Mbps", bitrate / 1_000_000.0) else "码率未提供"
    fun matchesRate(videoAverage: Long, audioAverage: Long = 0): Boolean {
        if (bitrate <= 0 || videoAverage <= 0) return true // Unknown rates are explicitly labelled as source nominal in UI.
        val observed = videoAverage + audioAverage.coerceAtLeast(0)
        return kotlin.math.abs(observed - bitrate) <= maxOf(256_000L, (bitrate * .35).toLong())
    }
    fun matches(actualWidth: Int, actualHeight: Int): Boolean {
        if (actualWidth <= 0 || actualHeight <= 0) return false
        if (width > 0 && height > 0) return kotlin.math.abs(width - actualWidth) <= 16 && kotlin.math.abs(height - actualHeight) <= 16
        return kotlin.math.abs(actualHeight - nominalHeight) <= 16 || kotlin.math.abs(actualWidth - nominalHeight * 16 / 9) <= 24
    }
}
object QualitySelection {
    fun nominalHeight(id: String, height: Int): Int = when (id) {
        "low" -> 360; "normal" -> 480; "high" -> 720; "super" -> 1080; "2k" -> 1440; "4k" -> 2160
        else -> height.takeIf { it > 0 } ?: 720
    }
    fun choose(all: List<PlaybackQuality>, requested: String, excluded: Set<String> = emptySet()): PlaybackQuality? {
        val allowed = all.filter { it.available && it.id !in excluded }
        if (requested != "auto") allowed.firstOrNull { it.id == requested }?.let { return it }
        val limit = if (requested == "auto") 1080 else all.firstOrNull { it.id == requested }?.nominalHeight ?: nominalHeight(requested, 0)
        return allowed.filter { it.nominalHeight <= limit }.maxByOrNull { it.nominalHeight }
            ?: allowed.minByOrNull { it.nominalHeight }
    }
    fun lower(all: List<PlaybackQuality>, current: PlaybackQuality, excluded: Set<String>): PlaybackQuality? = all
        .filter { it.available && it.id !in excluded && it.nominalHeight < current.nominalHeight }.maxByOrNull { it.nominalHeight }
}
/** Account-specific preference, committed only after the decoder confirms the selected stream. */
class PlaybackQualityStore(context: Context, name: String = "playback-quality") {
    private val file = AtomicFile(File(context.noBackupFilesDir, "$name.json"))
    private fun key(account: String) = MessageDigest.getInstance("SHA-256").digest(account.toByteArray(Charsets.UTF_8))
        .joinToString("") { "%02x".format(it.toInt() and 255) }
    private fun data() = try { JSONObject(String(file.readFully(), Charsets.UTF_8)) } catch (_: Exception) { JSONObject() }
    fun read(account: String): String = synchronized(lock) { data().optString(key(account), "auto") }
    fun write(account: String, quality: String) = synchronized(lock) {
        require(quality.matches(Regex("[a-z0-9_-]{1,24}")))
        val data = data().put(key(account), quality)
        val stream = file.startWrite()
        try { stream.write(data.toString().toByteArray(Charsets.UTF_8)); file.finishWrite(stream) }
        catch (error: Exception) { file.failWrite(stream); throw error }
    }
    companion object { private val lock = Any() }
}
