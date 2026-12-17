package com.laoda.launcher.sakura

import com.laoda.launcher.bili.readBytesLimited
import com.laoda.launcher.network.NetworkCleanup
import com.laoda.launcher.playback.PlayableSource
import com.laoda.launcher.playback.PlaybackRequest
import com.laoda.launcher.playback.PlaybackResolver
import okhttp3.CookieJar
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutorCompletionService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/** Public HTML/JSON and public HTTPS media only; never receives account cookies or executes scripts. */
class SakuraClient {
    private val cancelled = AtomicBoolean()
    private val http = OkHttpClient.Builder().cookieJar(CookieJar.NO_COOKIES)
        .connectTimeout(5, TimeUnit.SECONDS).readTimeout(8, TimeUnit.SECONDS).callTimeout(12, TimeUnit.SECONDS)
        .followSslRedirects(false).addNetworkInterceptor { chain ->
            if (!chain.request().url.isHttps) throw java.io.IOException("HTTPS required")
            chain.proceed(chain.request())
        }.build()
    private fun text(url: String, limit: Int = 2 * 1024 * 1024): String {
        if (cancelled.get()) throw InterruptedException()
        return http.newCall(Request.Builder().url(url).header("User-Agent", "Mozilla/5.0")
            .header("Referer", SakuraHtml.ORIGIN).build()).execute().use { response ->
            if (!response.isSuccessful) throw SakuraFailure("线路响应 HTTP ${response.code}")
            String(requireNotNull(response.body).byteStream().use { it.readBytesLimited(limit) }, Charsets.UTF_8)
        }
    }
    fun page(country: String, page: Int, query: String = ""): SakuraPage {
        val path = when { query.isNotBlank() -> "search"; country == "latest" -> "latest/"; else -> "list/" }
        val url = (SakuraHtml.ORIGIN + path).toHttpUrl().newBuilder().addQueryParameter("page", page.toString())
        if (query.isNotBlank()) url.addQueryParameter("q", query)
        else if (country in listOf("jp", "cn", "us")) url.addQueryParameter("country", country)
        return SakuraHtml.page(text(url.build().toString()), page)
    }
    fun detail(id: String): SakuraDetail {
        require(id.matches(Regex("\\d+")))
        return SakuraHtml.detail(text("${SakuraHtml.ORIGIN}vod/$id.html"), id)
    }
    private fun checkLine(stream: SakuraStream) {
        var address = stream.url
        var manifest = ""
        for (level in 0 until 4) {
            manifest = text(address, 1024 * 1024).removePrefix("\uFEFF")
            if (!manifest.startsWith("#EXTM3U")) throw SakuraFailure("线路未返回 HLS 视频")
            if (!manifest.contains("#EXT-X-STREAM-INF")) break
            if (level == 3) throw SakuraFailure("播放列表嵌套过多")
            val child = manifest.lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() && !it.startsWith('#') }
                ?: throw SakuraFailure("播放列表为空")
            address = URI(address).resolve(child).toString()
            require(URI(address).scheme == "https")
        }
        val segment = manifest.lineSequence().map { it.trim() }.firstOrNull { it.isNotEmpty() && !it.startsWith('#') }
            ?: throw SakuraFailure("没有可播放分片")
        val url = URI(address).resolve(segment).toString()
        require(URI(url).scheme == "https")
        http.newCall(Request.Builder().url(url).header("User-Agent", "Mozilla/5.0").header("Referer", SakuraHtml.ORIGIN)
            .header("Range", "bytes=0-1023").build()).execute().use { response ->
            if (!response.isSuccessful) throw SakuraFailure("分片响应 HTTP ${response.code}")
            val body = requireNotNull(response.body).byteStream()
            if (body.read() < 0) throw SakuraFailure("视频分片为空")
        }
    }
    fun playback(request: PlaybackRequest, preferred: String, excluded: Set<String>): PlayableSource {
        require(request.provider == "sakura" && request.validOrigin())
        val streams = SakuraHtml.streams(JSONObject(text("${SakuraHtml.ORIGIN}_get_plays/${request.collectionId}/${request.fileId}")))
        if (streams.isEmpty()) throw SakuraFailure("该剧集暂无可直接播放的线路，请选择其他剧集")
        val candidates = streams.filter { it.id !in excluded }
        val failures = ConcurrentHashMap<String, String>()
        excluded.forEach { failures[it] = "本次播放失败" }
        fun check(stream: SakuraStream): SakuraStream? = try {
            checkLine(stream); stream
        } catch (error: Exception) {
            failures[stream.id] = (error as? SakuraFailure)?.userMessage ?: "线路连接失败"
            null
        }
        fun source(stream: SakuraStream) = PlayableSource(stream.url, "application/x-mpegURL", "樱花动漫 · ${stream.label}", true,
            JSONArray(), requestedQuality = preferred, provider = "sakura", lineId = stream.id, lines = SakuraHtml.lines(streams, failures))
        val selected = candidates.firstOrNull { it.id == preferred }
        if (selected != null) check(selected)?.let { return source(it) }
        // Lightweight metadata/segment probes only. A single Media3 decoder plays the winner.
        val workers = Executors.newFixedThreadPool(6) { task -> Thread(task, "Sakura-Line-Probe").apply { isDaemon = true } }
        val completion = ExecutorCompletionService<SakuraStream?>(workers)
        val futures = candidates.filter { it !== selected }.map { stream -> completion.submit(java.util.concurrent.Callable { check(stream) }) }
        try {
            repeat(futures.size) {
                if (cancelled.get()) throw InterruptedException()
                completion.take().get()?.let { return source(it) }
            }
        } finally { futures.forEach { it.cancel(true) }; workers.shutdownNow(); http.dispatcher.cancelAll() }
        throw SakuraFailure("该剧集的线路均暂时不可用，请换集或稍后重试")
    }
    fun cancel() { cancelled.set(true); NetworkCleanup.execute { http.dispatcher.cancelAll(); http.connectionPool.evictAll(); http.dispatcher.executorService.shutdown() } }
}

class SakuraPlaybackResolver : PlaybackResolver {
    private val api = SakuraClient()
    override fun resolve(request: PlaybackRequest, transcoded: Boolean, quality: String, excluded: Set<String>) = api.playback(request, quality, excluded)
    override fun cancel() = api.cancel()
}
