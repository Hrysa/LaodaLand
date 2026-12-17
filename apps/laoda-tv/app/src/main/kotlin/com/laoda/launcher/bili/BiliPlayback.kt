package com.laoda.launcher.bili

import android.content.Context
import com.laoda.launcher.playback.PlayableSource
import com.laoda.launcher.playback.PlaybackQuality
import com.laoda.launcher.playback.PlaybackRequest
import com.laoda.launcher.playback.PlaybackResolver
import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import java.util.Locale
import java.util.concurrent.atomic.AtomicBoolean

/** Standard PGC Web playback, retaining the original device-CDM Widevine request type. */
class BiliPlaybackResolver(context: Context) : PlaybackResolver {
    private val context = context.applicationContext
    private val cancelled = AtomicBoolean()
    @Volatile private var client: BiliClient? = null
    override fun resolve(request: PlaybackRequest, transcoded: Boolean, quality: String, excluded: Set<String>): PlayableSource {
        if (cancelled.get()) throw InterruptedException()
        val account = BiliAccountStore(context).load()
        if (request.accountId != "bili-${account?.uid ?: 0}") throw BiliFailure("B 站账号已变更，请返回电影页重新打开影片")
        val api = BiliClient(BiliCookies(account?.cookies ?: JSONArray())); client = api
        try {
            if (cancelled.get()) throw InterruptedException()
            val qn = quality.toIntOrNull()?.takeIf { it in 1..127 } ?: 80
            val data = api.get("pgc/player/web/playurl", mapOf("ep_id" to request.fileId, "qn" to qn.toString(),
                "fnval" to "4048", "fnver" to "0", "fourk" to "1", "from_client" to "BROWSER", "drm_tech_type" to "2"))
            if (data.optInt("code") != 0) throw BiliFailure("这部电影暂时无法播放（${data.optInt("code")}），请确认账号权限")
            var source = BiliStreams.parse(data, quality, excluded)
            if (source.dashManifest?.contains("cenc:pssh") == true) {
                val certificate = BiliDrmHttp.certificate()
                source = PlayableSource(source.url, source.mime, source.label, true, JSONArray(), source.quality,
                    source.qualities, quality, "bilibili", source.dashManifest, certificate, preview = source.preview)
            }
            if (cancelled.get()) throw InterruptedException()
            return source
        } finally { api.cancel() }
    }
    override fun cancel() { cancelled.set(true); client?.cancel() }
}

/** Pure parsing/MPD synthesis, also exercised by host tests. No media URLs are persisted. */
object BiliStreams {
    fun parse(data: JSONObject, requested: String, excluded: Set<String> = emptySet()): PlayableSource {
        val preview = data.optInt("is_preview") == 1
        val dash = data.optJSONObject("dash")
        if (dash == null) {
            val urls = data.optJSONArray("durl") ?: JSONArray()
            val parts = (0 until urls.length()).map { i -> urls.getJSONObject(i).let { https(it.getString("url")) to it.optLong("length") } }
            if (parts.isEmpty()) throw BiliFailure("没有可播放的视频，请先登录并确认这部电影的播放权限")
            return PlayableSource(parts.first().first, "video/mp4", if (preview) "B 站 · 试看（完整影片需账号权限）" else "B 站电影",
                true, JSONArray(), requestedQuality = requested, provider = "bilibili", segments = parts, preview = preview)
        }
        val allVideo = dash.optJSONArray("video") ?: JSONArray()
        val video = (0 until allVideo.length()).map { allVideo.getJSONObject(it) }.filter {
            it.optInt("id").toString() !in excluded && it.optString("codecs").let { codec -> codec.startsWith("avc") || codec.startsWith("hev") || codec.startsWith("hvc") }
        }
        val target = requested.toIntOrNull() ?: 80
        val qn = video.map { it.optInt("id") }.filter { it <= target }.maxOrNull()
            ?: video.minOfOrNull { it.optInt("id") } ?: throw BiliFailure("电视没有可用的 AVC/HEVC 视频档位")
        val chosen = video.filter { it.optInt("id") == qn }.sortedWith(
            compareBy<JSONObject> { if (it.optString("codecs").startsWith("avc")) 0 else 1 }.thenByDescending { it.optLong("bandwidth") }).first()
        val audios = dash.optJSONArray("audio") ?: JSONArray()
        val audio = (0 until audios.length()).map { audios.getJSONObject(it) }
            .filter { it.optString("codecs").startsWith("mp4a") }.maxByOrNull { it.optLong("bandwidth") }
            ?: throw BiliFailure("这部电影暂未提供电视可用的 AAC 音轨，请稍后重试")
        val formats = data.optJSONArray("support_formats") ?: JSONArray()
        val names = (0 until formats.length()).associate { i -> formats.getJSONObject(i).let {
            it.optInt("quality") to it.optString("new_description").ifEmpty { it.optString("display_desc") }.ifEmpty { it.optString("description") }
        } }
        val available = video.groupBy { it.optInt("id") }
        val qualities = (available.keys + names.keys).sortedDescending().map { id ->
            val v = available[id]?.sortedWith(compareBy<JSONObject> { if (it.optString("codecs").startsWith("avc")) 0 else 1 }.thenByDescending { it.optLong("bandwidth") })?.firstOrNull()
            PlaybackQuality(id.toString(), nominalHeight(id), v?.optInt("width") ?: 0, v?.optInt("height") ?: 0,
                if (v == null) 0 else v.optLong("bandwidth") + audio.optLong("bandwidth"), v != null,
                if (v == null) "当前账号或设备不可用" else "", names[id].orEmpty().ifEmpty { "${nominalHeight(id)}P" })
        }
        val quality = qualities.first { it.id == qn.toString() }
        val duration = dash.optDouble("duration", data.optLong("timelength") / 1000.0)
        if (duration <= 0 || !duration.isFinite()) throw BiliFailure("影片时长无效，请重试")
        val xml = buildString {
            append("<?xml version=\"1.0\" encoding=\"UTF-8\"?><MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\" xmlns:cenc=\"urn:mpeg:cenc:2013\" type=\"static\" profiles=\"urn:mpeg:dash:profile:isoff-on-demand:2011\" mediaPresentationDuration=\"PT")
            append(String.format(Locale.ROOT, "%.3f", duration)); append("S\" minBufferTime=\"PT1.5S\"><Period start=\"PT0S\">")
            append(adaptation(chosen, "video", "v")); append(adaptation(audio, "audio", "a"))
            append("</Period></MPD>")
        }
        return PlayableSource(url(chosen), "application/dash+xml", "B 站电影" + if (preview) " · 试看" else "", true, JSONArray(),
            quality, qualities, requested, "bilibili", xml, preview = preview)
    }
    private fun nominalHeight(id: Int) = when (id) { 6, 16 -> 360; 32 -> 480; 64, 74 -> 720; 112, 80, 116 -> 1080; 120 -> 2160; 125 -> 1080; 127 -> 4320; else -> 1080 }
    private fun url(stream: JSONObject) = https(stream.optString("baseUrl").ifEmpty { stream.getString("base_url") })
    fun https(raw: String): String {
        val safe = if (raw.startsWith("//")) "https:$raw" else raw.replaceFirst("http://", "https://")
        val uri = URI(safe)
        require(uri.scheme == "https" && !uri.host.isNullOrBlank() && uri.rawUserInfo == null) { "Invalid media URL" }
        return safe
    }
    private fun adaptation(stream: JSONObject, type: String, id: String): String = buildString {
        append("<AdaptationSet contentType=\""); append(type); append("\" mimeType=\""); append(type); append("/mp4\" segmentAlignment=\"true\">")
        val pssh = stream.optString("widevine_pssh")
        if (pssh.isNotBlank()) {
            require(pssh.matches(Regex("[A-Za-z0-9+/=\\r\\n]+")))
            append("<ContentProtection schemeIdUri=\"urn:mpeg:dash:mp4protection:2011\" value=\"cenc\"/><ContentProtection schemeIdUri=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"><cenc:pssh>")
            append(pssh); append("</cenc:pssh></ContentProtection>")
        }
        append("<Representation id=\""); append(id); append("\" bandwidth=\""); append(stream.optLong("bandwidth").coerceAtLeast(1))
        append("\" codecs=\""); append(escape(stream.getString("codecs"))); append('"')
        if (type == "video") { append(" width=\""); append(stream.optInt("width")); append("\" height=\""); append(stream.optInt("height")); append('"') }
        else append(" audioSamplingRate=\"48000\"")
        append("><BaseURL>"); append(escape(url(stream))); append("</BaseURL>")
        val segment = stream.optJSONObject("SegmentBase") ?: stream.optJSONObject("segment_base") ?: throw BiliFailure("视频索引缺失，请重试")
        val range = segment.optString("indexRange").ifEmpty { segment.optString("index_range") }
        val init = segment.optString("Initialization").ifEmpty { segment.optString("initialization") }
        require(range.matches(Regex("\\d+-\\d+")) && init.matches(Regex("\\d+-\\d+")))
        append("<SegmentBase indexRange=\""); append(range); append("\"><Initialization range=\""); append(init)
        append("\"/></SegmentBase></Representation></AdaptationSet>")
    }
    private fun escape(value: String) = value.replace("&", "&amp;").replace("\"", "&quot;").replace("<", "&lt;").replace(">", "&gt;").replace("'", "&apos;")
}
