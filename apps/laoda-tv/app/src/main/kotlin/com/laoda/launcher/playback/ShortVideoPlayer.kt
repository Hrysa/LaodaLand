package com.laoda.launcher.playback

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Base64
import android.util.Log
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.analytics.AnalyticsListener
import androidx.media3.exoplayer.source.ConcatenatingMediaSource2
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.preload.DefaultPreloadManager
import androidx.media3.exoplayer.source.preload.PreloadException
import androidx.media3.exoplayer.source.preload.PreloadManagerListener
import androidx.media3.exoplayer.source.preload.TargetPreloadStatusControl
import com.laoda.launcher.bili.BiliFailure
import com.laoda.launcher.bili.BiliVideo
import com.laoda.launcher.bili.BiliVideoPlaybackResolver
import org.json.JSONArray
import java.util.concurrent.Executors
import java.util.concurrent.Future

/** One decoder/player; Media3 prepares and buffers only the next source, without playing it. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
internal class ShortVideoPlayer(context: Context, private val shouldPlay: () -> Boolean,
    private val onResolved: () -> Unit, private val onFirstFrame: () -> Unit,
    private val onEnded: () -> Unit, private val onPlaying: (Boolean) -> Unit,
    private val onError: (String) -> Unit) {
    private val context = context.applicationContext
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newFixedThreadPool(2) { task -> Thread({
        android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND); task.run()
    }, "Launcher-Short-Prepare") }
    // Bili streams are deliberately cookie-free and use the same referer/connection pool for preloading.
    private val network = PlaybackNetwork(PlayableSource("https://www.bilibili.com/", null, "", true,
        JSONArray(), provider = "bilibili"))
    private val sourceFactory = DefaultMediaSourceFactory(DefaultDataSource.Factory(context, network.factory))
    private var active = false
    private var rendered = false
    private var closed = false
    private var sequence = 0
    private var upcoming: BiliVideo? = null
    private var switchAt = 0L
    private var refreshAttempted = false
    private class Slot(val video: BiliVideo, val rank: Int) {
        var resolver: PlaybackResolver? = null
        var task: Future<*>? = null
        var media: MediaItem? = null
        var resolvedAt = 0L
        var failed = false
    }
    private val window = ShortVideoPreloadWindow({ video -> Slot(video, sequence++) }, ::dispose)
    private val builder = DefaultPreloadManager.Builder(context,
        TargetPreloadStatusControl<Int, DefaultPreloadManager.PreloadStatus> { rank ->
            if (active && rendered && window.next?.value?.rank == rank)
                DefaultPreloadManager.PreloadStatus.specifiedRangeLoaded(3_000L)
            else DefaultPreloadManager.PreloadStatus.PRELOAD_STATUS_NOT_PRELOADED
        }).setMediaSourceFactory(sourceFactory)
        .setRenderersFactory(DefaultRenderersFactory(context).setEnableDecoderFallback(true))
        .setLoadControl(DefaultLoadControl.Builder().setBufferDurationsMs(5_000, 15_000, 500, 1_000)
            .setTargetBufferBytes(12 * 1024 * 1024)
            .setPlayerTargetBufferBytes("preload", 4 * 1024 * 1024)
            .setPrioritizeTimeOverSizeThresholds(false).build())
    private val preload = builder.build()
    val player: ExoPlayer = builder.buildExoPlayer()

    init {
        player.setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA)
            .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
        player.setHandleAudioBecomingNoisy(true)
        preload.addListener(object : PreloadManagerListener {
            override fun onCompleted(mediaItem: MediaItem) { Log.i(TAG, "Short next buffer ready") }
            override fun onError(error: PreloadException) {
                window.next?.value?.takeIf { it.media == error.mediaItem }?.failed = true
                Log.i(TAG, "Short next preload failed; retry on selection")
            }
        })
        player.addListener(object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) {
                if (isPlaying && !shouldPlay()) player.pause()
                onPlaying(isPlaying && shouldPlay())
            }
            override fun onPlaybackStateChanged(state: Int) {
                if (state == Player.STATE_ENDED && active) onEnded()
            }
            override fun onPlayerError(error: PlaybackException) {
                Log.w(TAG, "Short playback error code=${error.errorCode}")
                // A prefetched signed address can expire or be rejected; resolve it afresh once.
                if (error.errorCode in setOf(PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS,
                        PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
                        PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT) && !refreshAttempted) {
                    refreshAttempted = true
                    window.current?.value?.let { slot ->
                        player.stop(); player.clearMediaItems(); reset(slot); resolve(slot); return
                    }
                }
                window.current?.value?.failed = true
                onError("视频播放失败，按确认键重试或按下键继续")
            }
        })
        player.addAnalyticsListener(object : AnalyticsListener {
            override fun onRenderedFirstFrame(eventTime: AnalyticsListener.EventTime, output: Any, renderTimeMs: Long) {
                if (player.currentMediaItem?.mediaId != window.current?.value?.media?.mediaId) return
                rendered = true
                Log.i(TAG, "Short first frame switch_ms=${SystemClock.elapsedRealtime() - switchAt}")
                onFirstFrame(); prepareNext()
            }
        })
    }

    fun play(video: BiliVideo) {
        if (closed) return
        switchAt = SystemClock.elapsedRealtime(); rendered = false; refreshAttempted = false
        player.stop(); player.clearMediaItems()
        val slot = window.select(video)
        preload.setCurrentPlayingIndex(slot.rank)
        if (slot.failed || (slot.media != null && SystemClock.elapsedRealtime() - slot.resolvedAt > 120_000)) reset(slot)
        if (slot.media != null) attach(slot) else resolve(slot)
        preload.invalidate()
    }
    fun prefetch(video: BiliVideo?) {
        upcoming = video
        if (active && rendered) prepareNext() else window.clearNext()
    }
    fun setActive(value: Boolean) {
        active = value
        if (value) prepareNext() else { window.clearNext(); preload.invalidate() }
    }
    private fun prepareNext() {
        if (closed || !active || !rendered) return
        window.offer(upcoming)?.let { if (!it.failed) resolve(it) }
        preload.invalidate()
    }
    private fun resolve(slot: Slot) {
        if (slot.task != null || slot.media != null || closed) return
        val resolver = BiliVideoPlaybackResolver(context); slot.resolver = resolver
        slot.task = worker.submit {
            try {
                val source = resolver.resolve(slot.video.request(), true)
                main.post {
                    if (closed || !window.contains(slot) || slot.resolver !== resolver) return@post
                    slot.task = null; slot.resolver = null; slot.resolvedAt = SystemClock.elapsedRealtime()
                    val address = source.dashManifest?.let { "data:application/dash+xml;base64," +
                        Base64.encodeToString(it.toByteArray(Charsets.UTF_8), Base64.NO_WRAP) } ?: source.url
                    val media = MediaItem.Builder().setMediaId("short:${slot.video.aid}:${slot.video.cid}")
                        .setUri(address).apply { source.mime?.let { setMimeType(it) } }.build()
                    slot.media = media
                    val mediaSource = if (source.segments.size > 1) {
                        ConcatenatingMediaSource2.Builder().setMediaSourceFactory(sourceFactory).setMediaItem(media).apply {
                            source.segments.forEach { (url, duration) -> add(MediaItem.fromUri(url), duration.takeIf { it > 0 } ?: C.TIME_UNSET) }
                        }.build()
                    } else sourceFactory.createMediaSource(media)
                    preload.add(mediaSource, slot.rank)
                    if (window.current?.value === slot) attach(slot)
                    preload.invalidate()
                }
            } catch (error: Exception) {
                main.post {
                    if (closed || !window.contains(slot) || slot.resolver !== resolver) return@post
                    slot.task = null; slot.resolver = null; slot.failed = true
                    if (window.current?.value === slot) onError((error as? BiliFailure)?.userMessage
                        ?: "视频加载失败，按确认键重试或按下键继续")
                    else Log.i(TAG, "Short next resolve failed; retry on selection")
                }
            } finally { resolver.cancel() }
        }
    }
    private fun attach(slot: Slot) {
        val media = slot.media ?: return
        val source = preload.getMediaSource(media) ?: return
        Log.i(TAG, "Short source attached preloaded=${slot.resolvedAt < switchAt}")
        onResolved()
        player.setMediaSource(source)
        player.playWhenReady = shouldPlay(); player.prepare()
    }
    private fun reset(slot: Slot) {
        slot.resolver?.cancel(); slot.resolver = null; slot.task?.cancel(true); slot.task = null
        slot.media?.let { preload.remove(it) }; slot.media = null; slot.failed = false
    }
    private fun dispose(slot: Slot) = reset(slot)
    fun close() {
        closed = true; active = false
        player.release(); window.close(); preload.release()
        main.removeCallbacksAndMessages(null); worker.shutdownNow(); network.close()
    }
    companion object { private const val TAG = "LaodaPlayback" }
}
