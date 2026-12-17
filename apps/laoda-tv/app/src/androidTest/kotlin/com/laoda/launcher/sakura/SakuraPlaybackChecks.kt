package com.laoda.launcher.sakura

import android.app.Activity
import android.app.Instrumentation
import android.graphics.SurfaceTexture
import android.opengl.EGL14
import android.opengl.EGLConfig
import android.opengl.EGLContext
import android.opengl.EGLDisplay
import android.opengl.EGLSurface
import android.opengl.GLES20
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Surface
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.analytics.AnalyticsListener
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import okhttp3.CookieJar
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** Isolated .checks process, silent offscreen surface. Never opens an Activity or injects TV keys. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class SakuraPlaybackChecks : Instrumentation() {
    private lateinit var arguments: Bundle
    override fun onCreate(arguments: Bundle?) { this.arguments = arguments ?: Bundle(); super.onCreate(arguments); start() }
    override fun onStart() {
        if (arguments.getString("mode") == "resolver") { probeResolver(); return }
        val report = JSONArray()
        val client = OkHttpClient.Builder().cookieJar(CookieJar.NO_COOKIES)
            .connectTimeout(8, TimeUnit.SECONDS).readTimeout(15, TimeUnit.SECONDS).callTimeout(25, TimeUnit.SECONDS)
            .followSslRedirects(false).addNetworkInterceptor { chain ->
                check(chain.request().url.isHttps); chain.proceed(chain.request())
            }.build()
        try {
            androidx.media3.common.util.Log.setLogLevel(androidx.media3.common.util.Log.LOG_LEVEL_OFF)
            val episodes = arguments.getString("episodes", "2023684335:ep170,2026216849:ep36")
            for (episode in episodes.split(',')) {
                require(episode.matches(Regex("\\d+:ep\\d+")))
                val (show, ep) = episode.split(':')
                val url = "https://yhdm.one/_get_plays/$show/$ep"
                val request = Request.Builder().url(url).header("User-Agent", "Mozilla/5.0")
                    .header("Referer", "https://yhdm.one/vod-play/$show/$ep.html").build()
                val data = client.newCall(request).execute().use { response ->
                    check(response.isSuccessful); JSONObject(requireNotNull(response.body).string())
                }
                val plays = data.getJSONArray("video_plays")
                val probes = Executors.newFixedThreadPool(6)
                try {
                    val futures = (0 until plays.length()).map { index -> probes.submit(java.util.concurrent.Callable {
                        val play = plays.getJSONObject(index)
                        val address = play.getString("play_data")
                        val row = JSONObject().put("show", show).put("episode", ep).put("line", play.optString("src_site"))
                        var available = false
                        if (address.startsWith("https://") && address.substringBefore('?').endsWith(".m3u8")) {
                            try {
                                available = client.newCall(Request.Builder().url(address).header("User-Agent", "Mozilla/5.0")
                                    .header("Referer", "https://yhdm.one/").build()).execute().use { response ->
                                    row.put("manifest_http", response.code)
                                    response.isSuccessful && requireNotNull(response.body).source().readUtf8Line()?.removePrefix("\uFEFF") == "#EXTM3U"
                                }
                            } catch (error: Exception) { row.put("manifest_failure_type", error.javaClass.simpleName) }
                        }
                        Triple(row, address, available)
                    }) }
                    for (future in futures) {
                        val (row, address, available) = future.get()
                        if (available) row.put("decode", probe(address, client))
                        report.put(row)
                    }
                } finally { probes.shutdownNow() }
            }
            val result = Bundle().apply { putString("report", report.toString()); putString("result", "COMPLETE") }
            finish(Activity.RESULT_OK, result)
        } catch (failure: Exception) {
            finish(Activity.RESULT_CANCELED, Bundle().apply {
                putString("result", "FAIL"); putString("failure_type", failure.javaClass.simpleName)
                putString("report", report.toString())
            })
        } finally { client.dispatcher.cancelAll(); client.connectionPool.evictAll(); client.dispatcher.executorService.shutdown() }
    }
    private fun probeResolver() {
        val api = SakuraClient()
        val started = android.os.SystemClock.elapsedRealtime()
        val report = JSONObject()
        var phase = "latest"
        try {
            val catalog = api.page("latest", 1)
            report.put("latest_items", catalog.shows.size)
            phase = "japanese"
            val japanese = api.page("jp", 1)
            report.put("japanese_items", japanese.shows.size)
            phase = "search"
            val search = api.page("all", 1, "公主")
            report.put("search_items", search.shows.size)
            phase = "episodes"
            val detail = api.detail("2026216849")
            report.put("episode_count", detail.episodes.size)
            phase = "assert_catalog"
            check(catalog.shows.isNotEmpty() && japanese.shows.isNotEmpty() && search.shows.isNotEmpty() && detail.episodes.isNotEmpty())
            val resolveStarted = android.os.SystemClock.elapsedRealtime()
            phase = "resolve"
            val source = api.playback(com.laoda.launcher.playback.PlaybackRequest("sakura", "sakura-public", "ep36", "probe", collectionId = "2026216849"), "auto", emptySet())
            report.put("result", "PASS").put("selected_line", source.lineId)
                .put("elapsed_ms", android.os.SystemClock.elapsedRealtime() - started).put("max_concurrent_line_probes", 6)
                .put("resolver_elapsed_ms", android.os.SystemClock.elapsedRealtime() - resolveStarted)
                .put("latest_items", catalog.shows.size).put("japanese_items", japanese.shows.size)
                .put("search_items", search.shows.size).put("episode_count", detail.episodes.size)
                .put("line_count", source.lines.size).put("ready_lines", source.lines.count { it.available })
                .put("native_hls_source", source.mime == "application/x-mpegURL").put("signed_urls_saved", false)
            finish(Activity.RESULT_OK, Bundle().apply { putString("report", report.toString()); putString("result", "PASS") })
        } catch (failure: Exception) {
            report.put("result", "FAIL").put("failure_type", failure.javaClass.simpleName).put("phase", phase)
            finish(Activity.RESULT_CANCELED, Bundle().apply { putString("result", "FAIL"); putString("report", report.toString()) })
        } finally { api.cancel() }
    }
    private fun probe(url: String, client: OkHttpClient): JSONObject {
        val result = JSONObject()
        val done = CountDownLatch(1)
        val main = Handler(Looper.getMainLooper())
        var player: ExoPlayer? = null
        var surface: OffscreenSurface? = null
        var first = false
        var audio = false
        var ready = false
        var seeking = false
        var seekTarget = 0L
        var completed = false
        fun finish() { if (!completed) { completed = true; done.countDown() } }
        runOnMainSync {
            try {
                surface = OffscreenSurface()
                val factory = OkHttpDataSource.Factory(client).setUserAgent("Mozilla/5.0")
                    .setDefaultRequestProperties(mapOf("Referer" to "https://yhdm.one/"))
                val exo = ExoPlayer.Builder(targetContext, DefaultRenderersFactory(targetContext).setEnableDecoderFallback(true))
                    .setMediaSourceFactory(DefaultMediaSourceFactory(factory))
                    .setLoadControl(DefaultLoadControl.Builder().setBufferDurationsMs(5_000, 15_000, 500, 1_000)
                        .setTargetBufferBytes(12 * 1024 * 1024).setPrioritizeTimeOverSizeThresholds(false).build()).build()
                player = exo
                fun checkPlayback() {
                    if (completed || !first || !audio || !ready) return
                    if (!seeking && exo.duration > 0 && exo.isCurrentMediaItemSeekable) {
                        seeking = true; ready = false
                        seekTarget = minOf(120_000L, exo.duration / 2)
                        result.put("seek_target_ms", seekTarget)
                        exo.seekTo(seekTarget)
                    } else if (seeking && exo.playbackState == Player.STATE_READY && exo.currentPosition >= seekTarget) {
                        result.put("seek_ready", true); result.put("seek_position_ms", exo.currentPosition); finish()
                    }
                }
                exo.volume = 0f
                exo.setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).build(), false)
                exo.setVideoSurface(surface.surface)
                exo.addListener(object : Player.Listener {
                    override fun onPlaybackStateChanged(state: Int) {
                        ready = state == Player.STATE_READY
                        if (ready) { result.put("ready", true).put("duration_ms", exo.duration); checkPlayback() }
                    }
                    override fun onPlayerError(error: PlaybackException) { result.put("error_code", error.errorCode); finish() }
                })
                exo.addAnalyticsListener(object : AnalyticsListener {
                    override fun onRenderedFirstFrame(eventTime: AnalyticsListener.EventTime, output: Any, renderTimeMs: Long) {
                        first = true; result.put("first_frame", true); checkPlayback()
                    }
                    override fun onAudioPositionAdvancing(eventTime: AnalyticsListener.EventTime, playoutStartSystemTimeMs: Long) {
                        audio = true; result.put("audio_output", true); checkPlayback()
                    }
                    override fun onVideoInputFormatChanged(eventTime: AnalyticsListener.EventTime, format: Format,
                        decoderReuseEvaluation: androidx.media3.exoplayer.DecoderReuseEvaluation?) {
                        result.put("width", format.width).put("height", format.height).put("video_mime", format.sampleMimeType)
                    }
                    override fun onAudioInputFormatChanged(eventTime: AnalyticsListener.EventTime, format: Format,
                        decoderReuseEvaluation: androidx.media3.exoplayer.DecoderReuseEvaluation?) {
                        result.put("audio_mime", format.sampleMimeType)
                    }
                    override fun onVideoDecoderInitialized(eventTime: AnalyticsListener.EventTime, decoderName: String,
                        initializedTimestampMs: Long, initializationDurationMs: Long) { result.put("video_decoder", decoderName) }
                })
                exo.setMediaItem(MediaItem.Builder().setUri(url).setMimeType("application/x-mpegURL").build())
                exo.playWhenReady = true; exo.prepare()
                main.postDelayed(object : Runnable {
                    override fun run() { if (!completed) { checkPlayback(); main.postDelayed(this, 200) } }
                }, 200)
            } catch (error: Exception) { result.put("setup_failure_type", error.javaClass.simpleName); finish() }
        }
        val finished = done.await(40, TimeUnit.SECONDS)
        runOnMainSync {
            completed = true; main.removeCallbacksAndMessages(null)
            player?.release(); surface?.close()
        }
        result.put("timed_out", !finished)
        result.put("passed", first && audio && result.optBoolean("seek_ready") && !result.has("error_code"))
        return result
    }
}

/** Drain decoded frames into a 1x1 EGL pbuffer; nothing is attached to the TV display. */
private class OffscreenSurface {
    private val display: EGLDisplay = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY)
    private val context: EGLContext
    private val pbuffer: EGLSurface
    private val texture: SurfaceTexture
    val surface: Surface
    init {
        check(EGL14.eglInitialize(display, IntArray(2), 0, IntArray(2), 0))
        val configs = arrayOfNulls<EGLConfig>(1)
        check(EGL14.eglChooseConfig(display, intArrayOf(EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
            EGL14.EGL_SURFACE_TYPE, EGL14.EGL_PBUFFER_BIT, EGL14.EGL_NONE), 0, configs, 0, 1, IntArray(1), 0))
        context = EGL14.eglCreateContext(display, configs[0], EGL14.EGL_NO_CONTEXT, intArrayOf(EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE), 0)
        pbuffer = EGL14.eglCreatePbufferSurface(display, configs[0], intArrayOf(EGL14.EGL_WIDTH, 1, EGL14.EGL_HEIGHT, 1, EGL14.EGL_NONE), 0)
        check(EGL14.eglMakeCurrent(display, pbuffer, pbuffer, context))
        val names = IntArray(1); GLES20.glGenTextures(1, names, 0)
        texture = SurfaceTexture(names[0]).apply {
            setDefaultBufferSize(1920, 1080)
            setOnFrameAvailableListener({ try { updateTexImage() } catch (_: RuntimeException) { /* May race teardown. */ } }, Handler(Looper.getMainLooper()))
        }
        surface = Surface(texture)
    }
    fun close() {
        texture.setOnFrameAvailableListener(null); surface.release(); texture.release()
        EGL14.eglMakeCurrent(display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_CONTEXT)
        EGL14.eglDestroySurface(display, pbuffer); EGL14.eglDestroyContext(display, context); EGL14.eglReleaseThread(); EGL14.eglTerminate(display)
    }
}
