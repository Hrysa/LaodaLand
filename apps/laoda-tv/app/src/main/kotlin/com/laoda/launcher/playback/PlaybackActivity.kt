package com.laoda.launcher.playback

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import androidx.media3.common.TrackGroup
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.exoplayer.DecoderReuseEvaluation
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.datasource.HttpDataSource
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.analytics.AnalyticsListener
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.PlayerView
import com.laoda.launcher.R
import com.laoda.launcher.cloud.CloudFailure
import java.util.concurrent.Executors

/** One shared playback screen; providers resolve sources off-main and never own the decoder. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class PlaybackActivity : Activity() {
    private val companionSession by lazy { intent.getStringExtra(COMPANION_SESSION) ?: java.util.UUID.randomUUID().toString() }
    private var companionError: String? = null
    internal val acceptsCompanionControl: Boolean get() = lifecycle.foreground && !isFinishing && !isDestroyed
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor { task -> Thread({
        android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND); task.run()
    }, "Launcher-Playback") }
    private var request: PlaybackRequest? = null
    private var shortMode = false
    internal val isShortVideoMode: Boolean get() = shortMode
    private var shortFeed: ShortVideoFeed? = null
    private var shortPlayer: ShortVideoPlayer? = null
    private var shortFailed = false
    private var shortToast: Toast? = null
    private lateinit var controls: TvPlaybackControls
    private lateinit var video: PlayerView
    private lateinit var heading: LinearLayout
    private lateinit var sourceLabel: TextView
    private lateinit var overlay: LinearLayout
    private lateinit var status: TextView
    private lateinit var retry: TextView
    private lateinit var compatibility: TextView
    private lateinit var loading: View
    private lateinit var restartHint: TextView
    private var resolvingSource = false
    private var player: ExoPlayer? = null
    private var network: PlaybackNetwork? = null
    private var resolver: PlaybackResolver? = null
    private var generation = 0
    private var started = false
    private var position = 0L
    private val lifecycle = PlaybackLifecycle()
    private var progressLoaded = false
    private var hasRenderedVideo = false
    private val menuPress = MenuPress()
    private var transcoded = true
    private var compatibilityAttempted = false
    private var requestedQuality = "auto"
    private var playbackSpeed = 1f
    private var qualityLoaded = false
    private var currentSource: PlayableSource? = null
    private var verifiedQualityId: String? = null
    private var qualityValidationFailed = false
    private val attemptedQualities = mutableSetOf<String>()
    private var qualityChangeRequested = false
    private var fallbackNotice: String? = null
    private var lastRefresh = -60_000L
    private var menu: AlertDialog? = null
    private var subtitlesOff = false
    private var manualSubtitle: Format? = null
    private var lastBackAt = -1L
    private var exitToast: Toast? = null
    private val checkpoint = object : Runnable {
        override fun run() { saveProgress(); if (started) main.postDelayed(this, 30_000) }
    }
    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        shortMode = intent.getBooleanExtra(SHORT_MODE, false)
        request = PlaybackRequest.from(intent)
        if (!shortMode && (request == null || request?.provider == "bilibili_video")) { finish(); return }
        PlaybackTask.attach(this)
        position = state?.getLong("position") ?: intent.getLongExtra("start_position", 0).coerceAtLeast(0)
        lifecycle.playIntent = state?.getBoolean("playing", true) ?: true
        progressLoaded = shortMode || state != null || intent.hasExtra("start_position")
        transcoded = state?.getBoolean("transcoded", true) ?: true
        requestedQuality = state?.getString("quality") ?: "auto"
        qualityLoaded = state != null
        playbackSpeed = state?.getFloat("speed", 1f)?.takeIf { it in PlaybackSpeeds.values } ?: 1f
        androidx.media3.common.util.Log.setLogLevel(androidx.media3.common.util.Log.LOG_LEVEL_OFF)
        fullscreen(); createLayout()
        if (shortMode) {
            shortPlayer = ShortVideoPlayer(this, { lifecycle.shouldPlay },
                { resolvingSource = false }, { hasRenderedVideo = true },
                {
                    val completed = player?.currentMediaItem?.mediaId
                    main.post {
                        if (!isDestroyed && lifecycle.foreground && player?.playbackState == Player.STATE_ENDED &&
                            player?.currentMediaItem?.mediaId == completed) shortFeed?.next()
                    }
                },
                { playing ->
                    if (playing) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                }, { message -> showError(message) })
            player = shortPlayer!!.player.apply { setPlaybackSpeed(playbackSpeed) }; video.player = player
            controls.bind(player)
            shortFeed = ShortVideoFeed(::switchShortVideo, ::shortError) { shortPlayer?.prefetch(it) }
        }
        if (Build.VERSION.SDK_INT >= 33) onBackInvokedDispatcher.registerOnBackInvokedCallback(0) { back() }
    }
    override fun onStart() {
        super.onStart(); if (!shortMode && request == null) return
        started = true
        if (lifecycle.needsInitialSource()) {
            if (shortMode) {
                val selected = request?.takeIf { it.provider == "bilibili_video" }?.let {
                    com.laoda.launcher.bili.BiliVideo(it.collectionId.toLong(), it.fileId.toLong(), it.title)
                }
                shortFeed?.start(selected)
            } else loadSource(transcoded)
        }
        if (!shortMode) main.postDelayed(checkpoint, 30_000)
    }
    override fun onResume() {
        super.onResume(); fullscreen()
        lifecycle.resume()
        if (::controls.isInitialized) controls.onHostResume()
        player?.playWhenReady = lifecycle.shouldPlay
        shortPlayer?.setActive(true)
        if (shortMode && player?.playbackState == Player.STATE_ENDED) shortFeed?.next()
        if (resolvingSource) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }
    override fun onPause() {
        menuPress.reset()
        shortToast?.cancel()
        resetExitConfirmation()
        val intended = if (::controls.isInitialized) controls.onHostPause() else null
        lifecycle.pause(intended ?: player?.playWhenReady)
        player?.let { position = it.currentPosition; it.pause() }
        shortPlayer?.setActive(false)
        super.onPause()
    }
    override fun onStop() {
        started = false
        main.removeCallbacks(checkpoint); menu?.dismiss(); saveProgress()
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        super.onStop()
    }
    override fun onDestroy() {
        generation++; shortFeed?.close(); shortToast?.cancel(); PlaybackTask.detach(this)
        resetExitConfirmation()
        if (::controls.isInitialized) controls.dispose()
        main.removeCallbacksAndMessages(null); resolver?.cancel()
        if (shortPlayer != null) {
            video.player = null; player = null; shortPlayer?.close(); shortPlayer = null
        } else releasePlayer()
        worker.shutdown()
        super.onDestroy()
    }
    override fun onSaveInstanceState(state: Bundle) {
        state.putFloat("speed", playbackSpeed)
        if (shortMode) { super.onSaveInstanceState(state); return }
        state.putLong("position", player?.currentPosition ?: position)
        state.putBoolean("playing", lifecycle.playIntent); state.putBoolean("transcoded", transcoded); state.putString("quality", requestedQuality)
        super.onSaveInstanceState(state)
    }
    private fun createLayout() {
        val root = FrameLayout(this).apply { setBackgroundColor(Color.BLACK) }
        video = PlayerView(this).apply {
            id = R.id.playback_view
            setShowBuffering(if (shortMode) PlayerView.SHOW_BUFFERING_NEVER else PlayerView.SHOW_BUFFERING_ALWAYS)
            setShowSubtitleButton(false)
            useController = false
            setKeepContentOnPlayerReset(false)
            // Use the same near-black background until the first frame, regardless of source.
            setShutterBackgroundColor(0xFF2C3239.toInt())
            isFocusable = true; isFocusableInTouchMode = true
        }
        root.addView(video, FrameLayout.LayoutParams(-1, -1))
        loading = requireNotNull(video.findViewById<View>(androidx.media3.ui.R.id.exo_buffering)).apply {
            contentDescription = "正在加载"
        }
        restartHint = label("按返回键从头播放", 18f).apply {
            id = R.id.playback_restart_hint
            setPadding(dp(18), dp(8), dp(18), dp(8))
            background = GradientDrawable().apply {
                setColor(0xCC000000.toInt())
                cornerRadius = dp(8).toFloat()
            }
            visibility = View.GONE
        }
        root.addView(restartHint, FrameLayout.LayoutParams(-2, -2, Gravity.BOTTOM or Gravity.CENTER_HORIZONTAL).apply {
            bottomMargin = dp(44)
        })
        heading = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL; setPadding(dp(24), dp(12), dp(24), dp(12))
            background = GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, intArrayOf(0xCC000000.toInt(), Color.TRANSPARENT))
        }
        val titleBar = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
        titleBar.addView(label(request?.title.orEmpty(), 21f).apply { maxLines = 1; ellipsize = android.text.TextUtils.TruncateAt.END }, LinearLayout.LayoutParams(0, dp(38), 1f))
        heading.addView(titleBar, LinearLayout.LayoutParams(-1, dp(38)))
        sourceLabel = label("", 13f)
        heading.addView(sourceLabel)
        root.addView(heading, FrameLayout.LayoutParams(-1, dp(82), Gravity.TOP))
        controls = TvPlaybackControls(this, ::showQualities,
            { showTracks(C.TRACK_TYPE_AUDIO) }, { showTracks(C.TRACK_TYPE_TEXT) }, ::showSpeeds,
            { visible ->
                if (visible) resetExitConfirmation()
                heading.visibility = if (!shortMode && ((::overlay.isInitialized && overlay.visibility == View.VISIBLE) || visible)) View.VISIBLE else View.GONE
            },
            { video.requestFocus() },
            seekProfile = if (shortMode) SeekBehavior.Profile.SHORT_VIDEO else SeekBehavior.Profile.MOVIE)
        root.addView(controls.view, FrameLayout.LayoutParams(-1, -1))
        video.setOnClickListener {
            resetExitConfirmation()
            if (shortMode) toggleShortVideo()
            else if (!resolvingSource && !lifecycle.awaitingOpening && overlay.visibility != View.VISIBLE) controls.show()
        }
        overlay = LinearLayout(this).apply {
            visibility = View.GONE
            orientation = LinearLayout.VERTICAL; gravity = Gravity.CENTER
            setPadding(dp(40), dp(16), dp(40), dp(16)); setBackgroundColor(0xE6000000.toInt())
            id = R.id.playback_overlay
        }
        status = label("", 19f).apply { gravity = Gravity.CENTER; maxLines = 4; id = R.id.playback_status }
        overlay.addView(status, LinearLayout.LayoutParams(-1, dp(100)))
        val actions = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER }
        retry = button("重试", R.id.playback_retry) {
            if (request?.provider == "sakura") { attemptedQualities.clear(); fallbackNotice = null; requestedQuality = "auto" }
            lastRefresh = -60_000; lifecycle.playIntent = true; loadSource(transcoded)
        }
        compatibility = button("在线播放", R.id.playback_compatibility) { lifecycle.playIntent = true; loadSource(true) }
        actions.addView(retry, LinearLayout.LayoutParams(dp(110), dp(44)).apply { rightMargin = dp(12) })
        actions.addView(compatibility, LinearLayout.LayoutParams(dp(120), dp(44)).apply { rightMargin = dp(12) })
        actions.addView(button(when (request?.provider) { "bilibili" -> "返回影视"; "sakura" -> "返回樱花动漫"; else -> "返回网盘" }, R.id.playback_back) { finish() }, LinearLayout.LayoutParams(dp(120), dp(44)))
        overlay.addView(actions)
        root.addView(overlay, FrameLayout.LayoutParams(-1, -1))
        setContentView(root); controls.hide(); video.requestFocus()
    }
    private fun switchShortVideo(item: com.laoda.launcher.bili.BiliVideo) {
        if (isDestroyed || isFinishing) return
        controls.cancelSeeking(restorePlayback = false)
        resetExitConfirmation(); shortToast?.cancel(); shortFailed = false
        generation++; resolver?.cancel(); resolver = null
        request = item.request(); position = 0; hasRenderedVideo = false; currentSource = null
        progressLoaded = true; qualityLoaded = true; requestedQuality = "auto"
        attemptedQualities.clear(); fallbackNotice = null; lastRefresh = -60_000
        lifecycle.playIntent = true
        showLoading(); shortPlayer?.play(item)
    }
    private fun toggleShortVideo() {
        if (shortFailed) { shortFailed = false; shortFeed?.retry(); return }
        if (controls.confirmSeek()) return
        lifecycle.playIntent = !lifecycle.playIntent
        player?.playWhenReady = lifecycle.shouldPlay
    }
    private fun shortError(message: String) {
        companionError = message
        shortFailed = true
        if (lifecycle.foreground) {
            shortToast?.cancel()
            shortToast = Toast.makeText(this, message, Toast.LENGTH_SHORT).also { it.show() }
        }
    }
    private fun loadSource(useTranscode: Boolean, selectedQuality: String = requestedQuality, excluded: Set<String> = emptySet()) {
        if (shortMode) return
        val item = request ?: return
        verifiedQualityId = null; qualityValidationFailed = false
        compatibilityAttempted = useTranscode
        val intended = if (::controls.isInitialized) controls.cancelSeeking(restorePlayback = false) else null
        player?.let { position = it.currentPosition; lifecycle.captureIntent(intended ?: it.playWhenReady) }
        saveProgress(); releasePlayer(); resolver?.cancel()
        generation++; val stamp = generation
        val sourceResolver: PlaybackResolver = when (item.provider) {
            "bilibili" -> com.laoda.launcher.bili.BiliPlaybackResolver(applicationContext)
            "sakura" -> com.laoda.launcher.sakura.SakuraPlaybackResolver()
            else -> QuarkPlaybackResolver(applicationContext)
        }
        resolver = sourceResolver
        showLoading()
        Log.i(TAG, "Resolve source compatibility=$useTranscode requested=$selectedQuality")
        val readQuality = !qualityLoaded && item.provider != "sakura"
        val readProgress = !progressLoaded
        worker.execute {
            try {
                if (readProgress) {
                    val saved = PlaybackIO.read { PlaybackProgressStore(applicationContext).read(item) }
                    main.post {
                        if (!isDestroyed && !isFinishing && stamp == generation && !progressLoaded) {
                            position = saved
                            progressLoaded = true
                            updateRestartHint()
                        }
                    }
                }
                val preference = if (readQuality) PlaybackQualityStore(applicationContext).read(item.accountId) else selectedQuality
                val source = sourceResolver.resolve(item, useTranscode, preference, excluded)
                main.post {
                    if (isDestroyed || isFinishing || stamp != generation) return@post
                    resolver = null
                    requestedQuality = preference; qualityLoaded = true
                    transcoded = source.transcoded; currentSource = source
                    source.quality?.let { attemptedQualities += it.id }
                    if (source.lineId.isNotEmpty()) attemptedQualities += source.lineId
                    preparePlayer(source)
                }
            } catch (failure: Exception) {
                main.post {
                    if (isDestroyed || isFinishing || stamp != generation) return@post
                    resolver = null
                    val text = (failure as? CloudFailure)?.userMessage ?: (failure as? com.laoda.launcher.bili.BiliFailure)?.userMessage
                        ?: (failure as? com.laoda.launcher.sakura.SakuraFailure)?.userMessage
                        ?: "无法连接${if (item.provider.startsWith("bilibili")) "B 站" else if (item.provider == "sakura") "樱花动漫" else "夸克"}，请检查网络后重试"
                    showError(text)
                    Log.w(TAG, "Source resolution failed type=${failure.javaClass.simpleName}")
                }
            } finally { sourceResolver.cancel() }
        }
    }
    private fun preparePlayer(source: PlayableSource) {
        val http = PlaybackNetwork(source); network = http
        val renderers = OpeningAudioRenderers(this)
        val loadControl = DefaultLoadControl.Builder()
            .setBufferDurationsMs(15_000, 45_000, 1_500, 3_000)
            .setTargetBufferBytes(24 * 1024 * 1024)
            .setPrioritizeTimeOverSizeThresholds(false).build()
        val selector = androidx.media3.exoplayer.trackselection.DefaultTrackSelector(this)
        val dataSources = androidx.media3.datasource.DefaultDataSource.Factory(this, http.factory)
        val sourceFactory = DefaultMediaSourceFactory(dataSources)
        source.drmCertificate?.let { cert ->
            val manager = com.laoda.launcher.bili.BiliDrm.manager(cert)
            sourceFactory.setDrmSessionManagerProvider { manager }
        }
        val exo = ExoPlayer.Builder(this, renderers)
            .setTrackSelector(selector)
            .setMediaSourceFactory(sourceFactory)
            .setLoadControl(loadControl).setSeekBackIncrementMs(SeekBehavior.TAP_MS).setSeekForwardIncrementMs(SeekBehavior.TAP_MS).build()
        lifecycle.beginOpening()
        exo.volume = 0f
        exo.setPlaybackSpeed(playbackSpeed)
        player = exo; video.player = exo
        controls.bind(exo)
        if (subtitlesOff) {
            exo.trackSelectionParameters = exo.trackSelectionParameters.buildUpon()
                .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true).build()
        }
        source.quality?.takeIf { source.mime == "application/x-mpegURL" && it.width > 0 && it.height > 0 }?.let { quality ->
            // A Quark HLS URL may be a master playlist. Pin the selected tier instead of letting
            // startup adaptation silently pick another tier and misreport the user's selection.
            selector.parameters = selector.buildUponParameters()
                .setMinVideoSize((quality.width - 16).coerceAtLeast(1), (quality.height - 16).coerceAtLeast(1))
                .setMaxVideoSize(quality.width + 16, quality.height + 16)
                .setForceHighestSupportedBitrate(true).setExceedVideoConstraintsIfNecessary(false).build()
        }
        exo.setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
        exo.setHandleAudioBecomingNoisy(true)
        var readyOnce = false
        var rendered = false
        var qualityConfirmed = false
        var formatWidth = 0
        var formatHeight = 0
        var formatRate = 0
        var audioAverageRate = 0
        fun startAfterOpening() {
            if (player !== exo || !lifecycle.awaitingOpening || exo.playbackState != Player.STATE_READY) return
            if (!rendered && exo.currentTracks.groups.any { it.type == C.TRACK_TYPE_VIDEO && it.isSelected }) return
            lifecycle.completeOpening()
            updateRestartHint()
            exo.volume = 1f
            exo.playWhenReady = lifecycle.shouldPlay
            Log.i(TAG, "Opening ready video_frame=$rendered")
        }
        fun confirmQuality() {
            if (player !== exo || !rendered || exo.playbackState != Player.STATE_READY || formatWidth <= 0 || qualityConfirmed) return
            qualityConfirmed = true
            if (source.provider == "sakura") {
                sourceLabel.text = "${source.label} · ${formatWidth}×${formatHeight}"
                if (fallbackNotice != null || (source.requestedQuality != "auto" && source.requestedQuality != source.lineId)) {
                    Toast.makeText(this, "已切换至 ${source.label}", Toast.LENGTH_SHORT).show()
                }
                fallbackNotice = null; qualityChangeRequested = false
                return
            }
            val quality = source.quality
            if (quality != null && (!quality.matches(formatWidth, formatHeight) || !quality.matchesRate(formatRate.toLong(), audioAverageRate.toLong()))) {
                main.post { if (player === exo && !fallbackQuality("返回的视频规格与所选画质不一致")) {
                    qualityValidationFailed = true
                    sourceLabel.text = "实际视频 ${formatWidth}×${formatHeight}，所选档位未验证，不保存设置"
                    controls.show()
                    android.widget.Toast.makeText(this, "所选画质/码率未能验证，原设置未覆盖", android.widget.Toast.LENGTH_LONG).show()
                    Log.w(TAG, "Quality mismatch width=$formatWidth height=$formatHeight")
                } }
                return
            }
            if (quality == null) {
                sourceLabel.text = if (source.provider == "bilibili") source.label + " · ${formatWidth}×${formatHeight}"
                    else "原画 · ${formatWidth}×${formatHeight} · 菜单可切回在线播放"
                return
            }
            verifiedQualityId = quality.id
            val fallback = fallbackNotice != null || (source.requestedQuality != "auto" && source.requestedQuality != quality.id)
            val rate = if (formatRate > 0) String.format(java.util.Locale.CHINA, "视频 %.2f Mbps", formatRate / 1_000_000.0) else quality.rateLabel + "（源标称）"
            val verification = if (formatRate > 0 && quality.bitrate > 0) "规格/码率已生效" else "规格已验证，码率以源标称为准"
            sourceLabel.text = (if (source.provider == "bilibili") "B 站${if (source.preview) " · 试看" else "电影"}" else "在线播放") +
                " · ${quality.label} · $rate · " + (if (fallback) "已回退 · " else "") + verification
            Log.i(TAG, "Quality applied requested=${source.requestedQuality} actual=${quality.id} width=$formatWidth height=$formatHeight bitrate=${quality.bitrate} fallback=$fallback")
            val preference = if (fallback) quality.id else source.requestedQuality
            requestedQuality = preference
            worker.execute { try { PlaybackQualityStore(applicationContext).write(request!!.accountId, preference) } catch (_: Exception) { Log.w(TAG, "Quality preference save failed") } }
            if (fallback || qualityChangeRequested) android.widget.Toast.makeText(this,
                if (fallback) "已回退到 ${quality.label}，实际播放已验证" else "${quality.label} 已生效", android.widget.Toast.LENGTH_SHORT).show()
            qualityChangeRequested = false; fallbackNotice = null
        }
        exo.addListener(object : Player.Listener {
            override fun onPlaybackStateChanged(state: Int) {
                if (player !== exo) return
                if (state == Player.STATE_READY) {
                    readyOnce = true
                    overlay.visibility = View.GONE
                    Log.i(TAG, "Ready duration_ms=${exo.duration} seekable=${exo.isCurrentMediaItemSeekable}")
                    startAfterOpening()
                    confirmQuality()
                } else if (state == Player.STATE_BUFFERING && readyOnce) {
                    Log.i(TAG, "Buffering position_ms=${exo.currentPosition} buffered_ms=${exo.totalBufferedDuration}")
                } else if (state == Player.STATE_ENDED) {
                    position = 0; saveProgress(); window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                    controls.show()
                }
            }
            override fun onTracksChanged(tracks: Tracks) {
                if (player !== exo) return
                selectSubtitle(exo, tracks)
                val videoGroups = tracks.groups.filter { it.type == C.TRACK_TYPE_VIDEO }
                if (videoGroups.none { it.isSelected } && tracks.groups.any { it.type == C.TRACK_TYPE_AUDIO && it.isSelected }) {
                    renderers.allowOpeningOutput()
                }
                if (source.quality != null && videoGroups.isNotEmpty() && videoGroups.none { it.isSelected }) {
                    main.post { if (player === exo && !fallbackQuality("当前档位没有可选的视频轨道")) showError("当前画质无法播放，请选择其他可用档位") }
                }
            }
            override fun onIsPlayingChanged(playing: Boolean) {
                if (player !== exo) return
                if (playing && !lifecycle.foreground) { exo.pause(); return }
                Log.i(TAG, "Playing=$playing position_ms=${exo.currentPosition}")
                if (playing && lifecycle.foreground) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            }
            override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) {
                Log.i(TAG, "PlayWhenReady=$playWhenReady")
            }
            override fun onPositionDiscontinuity(oldPosition: Player.PositionInfo, newPosition: Player.PositionInfo, reason: Int) {
                if (player === exo && reason == Player.DISCONTINUITY_REASON_SEEK) {
                    Log.i(TAG, "Seek position_ms=${newPosition.positionMs}"); saveProgress()
                }
            }
            override fun onPlayerError(error: PlaybackException) { if (player === exo) handleError(error) }
        })
        exo.addAnalyticsListener(object : AnalyticsListener {
            override fun onAudioPositionAdvancing(eventTime: AnalyticsListener.EventTime, playoutStartSystemTimeMs: Long) {
                Log.i(TAG, "Audio output started")
            }
            override fun onRenderedFirstFrame(eventTime: AnalyticsListener.EventTime, output: Any, renderTimeMs: Long) {
                if (player !== exo) return
                rendered = true; hasRenderedVideo = true
                updateRestartHint()
                Log.i(TAG, "First video frame")
                renderers.allowOpeningOutput()
                saveProgress(); confirmQuality()
                startAfterOpening()
            }
            override fun onVideoInputFormatChanged(eventTime: AnalyticsListener.EventTime, format: Format, decoderReuseEvaluation: DecoderReuseEvaluation?) {
                if (player !== exo) return
                formatWidth = format.width; formatHeight = format.height
                controls.setResolution(formatWidth, formatHeight)
                formatRate = format.averageBitrate
                Log.i(TAG, "Video format width=$formatWidth height=$formatHeight bitrate=$formatRate")
                confirmQuality()
            }
            override fun onAudioInputFormatChanged(eventTime: AnalyticsListener.EventTime, format: Format, decoderReuseEvaluation: DecoderReuseEvaluation?) {
                if (player === exo) audioAverageRate = format.averageBitrate.coerceAtLeast(0)
            }
            override fun onVideoDecoderInitialized(eventTime: AnalyticsListener.EventTime, decoderName: String, initializedTimestampMs: Long, initializationDurationMs: Long) {
                Log.i(TAG, "Video decoder=$decoderName")
            }
            override fun onAudioDecoderInitialized(eventTime: AnalyticsListener.EventTime, decoderName: String, initializedTimestampMs: Long, initializationDurationMs: Long) {
                Log.i(TAG, "Audio decoder=$decoderName")
            }
        })
        val address = source.dashManifest?.let { "data:application/dash+xml;base64," + android.util.Base64.encodeToString(it.toByteArray(Charsets.UTF_8), android.util.Base64.NO_WRAP) } ?: source.url
        val media = MediaItem.Builder().setUri(address).apply { source.mime?.let { setMimeType(it) } }.build()
        sourceLabel.text = "${source.label} · 正在验证实际视频规格…"
        Log.i(TAG, "Source domain=${java.net.URI(source.url).host.split('.').takeLast(2).joinToString(".")} compatibility=${source.transcoded} mime=${source.mime} resume_ms=$position")
        if (source.segments.size > 1) {
            val joined = androidx.media3.exoplayer.source.ConcatenatingMediaSource2.Builder().setMediaSourceFactory(sourceFactory)
            source.segments.forEach { (url, duration) -> joined.add(MediaItem.fromUri(url), duration.takeIf { it > 0 } ?: C.TIME_UNSET) }
            exo.setMediaSource(joined.build(), position)
        } else exo.setMediaItem(media, position)
        resolvingSource = false
        updateRestartHint()
        exo.playWhenReady = lifecycle.shouldPlay; exo.prepare()
        video.requestFocus()
    }
    private fun handleError(error: PlaybackException) {
        Log.w(TAG, "Playback error code=${error.errorCode}") // Never log error/cause: signed URLs may be inside.
        if (request?.provider == "sakura") {
            saveProgress()
            if (fallbackQuality("当前线路播放失败")) return
            showError("当前剧集的可用线路播放失败（${error.errorCode}），可重试检测或返回换集")
            return
        }
        val http = generateSequence<Throwable>(error) { it.cause }.filterIsInstance<HttpDataSource.InvalidResponseCodeException>().firstOrNull()
        val expired = http?.responseCode in setOf(401,403,410)
        if (expired && SystemClock.elapsedRealtime() - lastRefresh >= 60_000) {
            lastRefresh = SystemClock.elapsedRealtime(); loadSource(transcoded); return
        }
        val codecFailure = error.errorCode in setOf(PlaybackException.ERROR_CODE_AUDIO_TRACK_INIT_FAILED, PlaybackException.ERROR_CODE_AUDIO_TRACK_WRITE_FAILED, PlaybackException.ERROR_CODE_DECODER_INIT_FAILED,
            PlaybackException.ERROR_CODE_DECODING_FAILED, PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
            PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES, PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED)
        if (codecFailure && !transcoded && !compatibilityAttempted) { loadSource(true); return }
        if ((expired || codecFailure) && fallbackQuality(if (expired) "当前档位被服务器拒绝" else "当前档位无法解码")) return
        val message = when {
            error.errorCode in 6000..6999 -> "电影授权失败（${error.errorCode}），请确认 B 站账号权限和电视 DRM 状态"
            expired -> "播放地址无法访问，请重试获取新地址；若仍失败，请检查账号权限"
            codecFailure -> "电视无法解码此视频或音轨，请尝试在线播放"
            error.errorCode == PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED || error.errorCode == PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT -> "播放网络连接中断，请重试"
            else -> "播放失败（${error.errorCode}），可重试或切换在线播放"
        }
        saveProgress(); showError(message)
    }
    private fun showLoading() {
        companionError = null
        resolvingSource = true; menu?.dismiss()
        overlay.visibility = View.GONE
        controls.hide(); heading.visibility = View.GONE
        loading.visibility = if (shortMode) View.GONE else View.VISIBLE
        updateRestartHint()
        if (lifecycle.foreground) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        video.requestFocus()
    }
    private fun showError(text: String) {
        companionError = text
        resolvingSource = false; loading.visibility = View.GONE
        restartHint.visibility = View.GONE
        menu?.dismiss()
        if (::controls.isInitialized) controls.hide()
        if (shortMode) {
            overlay.visibility = View.GONE; heading.visibility = View.GONE
            player?.pause()
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            shortError("$text · 按下切换，确认重试")
            return
        }
        overlay.visibility = View.VISIBLE; heading.visibility = View.VISIBLE
        status.text = text; retry.visibility = View.VISIBLE
        compatibility.visibility = if (!transcoded) View.VISIBLE else View.INVISIBLE
        retry.requestFocus()
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }
    private fun saveProgress() {
        val item = request ?: return
        if (shortMode || !item.storesProgress) return
        val current = player?.currentPosition ?: position
        val duration = player?.duration ?: C.TIME_UNSET
        if (!progressLoaded || current < 0) return
        val record = hasRenderedVideo
        val preview = currentSource?.preview == true
        val context = applicationContext
        PlaybackIO.execute { try { PlaybackProgressStore(context).write(item, current, duration, record, preview) } catch (_: Exception) { Log.w(TAG, "Progress save failed") } }
    }
    internal fun matchesSource(target: PlaybackRequest): Boolean = request?.let { PlaybackHistory.sameSource(it, target) } == true

    internal fun companionSnapshot(): org.json.JSONObject {
        val active = player
        return org.json.JSONObject().put("session", companionSession).put("media", request?.fileId.orEmpty())
            .put("title", request?.title ?: "短视频").put("shortVideo", shortMode)
            .put("playing", active?.isPlaying == true).put("playIntent", active?.playWhenReady == true ||
                ((resolvingSource || lifecycle.awaitingOpening) && lifecycle.playIntent))
            .put("loading", companionError == null && (resolvingSource || lifecycle.awaitingOpening || active?.playbackState == Player.STATE_BUFFERING))
            .put("positionMs", (active?.currentPosition ?: position).coerceAtLeast(0))
            .put("durationMs", (active?.duration ?: 0L).coerceAtLeast(0))
            .put("seekable", active?.isCurrentMediaItemSeekable == true && active.duration > 0)
            .putOpt("error", companionError)
            .put("settings", org.json.JSONObject()
                .put("audio", trackChoices(C.TRACK_TYPE_AUDIO).map { it.option }.asCompanionChoices())
                .put("subtitles", trackChoices(C.TRACK_TYPE_TEXT).map { it.option }.asCompanionChoices())
                .put("quality", qualityChoices(includeModes = true).asCompanionChoices())
                .put("qualityTitle", if (currentSource?.provider == "sakura") "线路" else "画质")
                .put("speed", speedChoices().asCompanionChoices())
                .put("speedLabel", PlaybackSpeeds.label(active?.playbackParameters?.speed ?: playbackSpeed)))
    }

    internal fun companionControl(input: org.json.JSONObject) {
        if (input.optString("session") != companionSession || input.optString("media") != request?.fileId.orEmpty()) {
            throw com.laoda.launcher.companion.CompanionFailure("电视已切换到另一个视频")
        }
        val active = player
        when (input.optString("command")) {
            "play", "pause" -> {
                controls.cancelSeeking(restorePlayback = false)
                lifecycle.playIntent = input.optString("command") == "play"
                if (lifecycle.playIntent && companionError != null) {
                    if (shortMode) shortFeed?.retry() else loadSource(transcoded)
                } else active?.playWhenReady = lifecycle.shouldPlay
            }
            "seek", "skip" -> {
                if (active == null || !active.isCurrentMediaItemSeekable || active.duration <= 0) {
                    throw com.laoda.launcher.companion.CompanionFailure("当前视频暂不可快进或快退")
                }
                val intent = controls.cancelSeeking(restorePlayback = false) ?: active.playWhenReady
                val target = if (input.optString("command") == "skip") {
                    active.currentPosition + input.optLong("positionMs").coerceIn(-60_000L, 60_000L)
                } else input.optLong("positionMs")
                active.seekTo(target.coerceIn(0, active.duration))
                active.playWhenReady = intent
            }
            "next", "previous" -> {
                if (!shortMode) throw com.laoda.launcher.companion.CompanionFailure("当前视频没有连续播放列表")
                if (input.optString("command") == "next") shortFeed?.next() else shortFeed?.previous()
            }
            "audio", "subtitles", "quality", "speed" -> {
                val id = input.optString("option")
                val applied = when (input.optString("command")) {
                    "audio" -> chooseTrack(C.TRACK_TYPE_AUDIO, id)
                    "subtitles" -> chooseTrack(C.TRACK_TYPE_TEXT, id)
                    "quality" -> chooseQuality(id)
                    else -> chooseSpeed(id)
                }
                if (!applied) throw com.laoda.launcher.companion.CompanionFailure("这个选项现在不可用，请重新选择")
            }
            "stop" -> finish()
            else -> throw com.laoda.launcher.companion.CompanionFailure("不支持此播放控制")
        }
    }
    private fun showHistory() {
        resetExitConfirmation(); saveProgress()
        startActivity(PlaybackHistoryActivity.intent(this))
    }
    private fun releasePlayer() {
        resolvingSource = false
        if (::controls.isInitialized) controls.bind(null)
        if (::video.isInitialized) video.player = null
        val oldPlayer = player; player = null
        oldPlayer?.release(); network?.close(); network = null
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }
    private fun fallbackQuality(reason: String): Boolean {
        val source = currentSource ?: return false
        if (source.provider == "sakura") {
            val line = source.lines.firstOrNull { it.available && it.id !in attemptedQualities } ?: return false
            fallbackNotice = reason
            loadSource(true, line.id, attemptedQualities.toSet())
            return true
        }
        val quality = source.quality ?: return false
        val next = QualitySelection.lower(source.qualities, quality, attemptedQualities) ?: return false
        fallbackNotice = reason
        Log.i(TAG, "Quality fallback from=${quality.id} to=${next.id}")
        loadSource(true, next.id, attemptedQualities.toSet())
        return true
    }
    private fun qualityChoices(includeModes: Boolean = false): List<PlaybackChoice> {
        val source = currentSource ?: return emptyList()
        if (source.provider == "sakura") return source.lines.map { line ->
            val detail = when {
                !line.available -> line.restriction
                line.id == source.lineId -> "当前播放"
                else -> "切换时检测"
            }
            PlaybackChoice(line.id, "${line.label} · $detail", line.available, line.id == source.lineId)
        }
        val choices = mutableListOf<PlaybackChoice>()
        if (source.qualities.isNotEmpty()) {
            choices += PlaybackChoice("auto", "自动（推荐，优先超清）", selected = !qualityValidationFailed && requestedQuality == "auto")
            choices += source.qualities.map { quality ->
                val detail = when {
                    !quality.available -> " · ${quality.restriction}"
                    quality.id == verifiedQualityId -> " · 当前播放"
                    quality.id == source.quality?.id -> if (qualityValidationFailed) " · 未能验证" else " · 验证中"
                    else -> ""
                }
                PlaybackChoice(quality.id, "${quality.label} · ${quality.rateLabel}$detail", quality.available,
                    !qualityValidationFailed && requestedQuality == quality.id)
            }
        }
        if (includeModes && source.provider == "quark") {
            if (choices.isEmpty()) choices += PlaybackChoice("transcode", "在线播放", selected = source.transcoded)
            choices += PlaybackChoice("original", "原画播放", selected = !source.transcoded)
        }
        return choices
    }

    private fun chooseQuality(id: String): Boolean {
        if (qualityChoices(includeModes = true).none { it.id == id && it.available }) return false
        val source = currentSource ?: return false
        attemptedQualities.clear(); fallbackNotice = null
        when (id) {
            "original" -> loadSource(false)
            "transcode" -> loadSource(true)
            else -> {
                requestedQuality = id
                qualityLoaded = true
                qualityChangeRequested = source.provider != "sakura"
                loadSource(true, requestedQuality)
            }
        }
        return true
    }

    private fun showQualities() {
        val source = currentSource ?: return
        val choices = qualityChoices()
        if (choices.isEmpty()) {
            if (source.provider != "sakura") options()
            return
        }
        val title = if (source.provider == "sakura") "樱花动漫 · 播放线路"
            else "画质 / 码率 · 以${if (source.provider == "bilibili") " B 站" else "夸克"}账号权限为准"
        val dialog = showChoiceMenu(title, choices) { chooseQuality(it) }
        if (source.provider != "sakura") dialog.window?.setLayout(dp(550), -2)
    }

    private fun speedChoices(): List<PlaybackChoice> {
        val active = player?.takeIf { it.isCommandAvailable(Player.COMMAND_SET_SPEED_AND_PITCH) } ?: return emptyList()
        return PlaybackSpeeds.values.map { speed ->
            PlaybackChoice(speed.toString(), PlaybackSpeeds.label(speed), selected = active.playbackParameters.speed == speed)
        }
    }

    private fun chooseSpeed(id: String): Boolean {
        val speed = id.toFloatOrNull()?.takeIf { it in PlaybackSpeeds.values } ?: return false
        val active = player?.takeIf { it.isCommandAvailable(Player.COMMAND_SET_SPEED_AND_PITCH) } ?: return false
        playbackSpeed = speed
        active.setPlaybackSpeed(speed)
        Log.i(TAG, "Playback speed set to $speed")
        return true
    }

    private fun showSpeeds() {
        val choices = speedChoices()
        if (choices.isNotEmpty()) showChoiceMenu("播放倍速", choices) { chooseSpeed(it) }
    }

    private fun selectSubtitle(active: Player, tracks: Tracks) {
        if (subtitlesOff) return
        data class Candidate(val group: TrackGroup, val index: Int, val format: Format)
        val candidates = tracks.groups.filter { it.type == C.TRACK_TYPE_TEXT }.flatMap { group ->
            (0 until group.length).filter { group.isTrackSupported(it) }.map { index ->
                Candidate(group.mediaTrackGroup, index, group.getTrackFormat(index))
            }
        }
        val manual = manualSubtitle?.let { saved ->
            candidates.firstOrNull { it.format === saved || it.format == saved }
                ?: candidates.singleOrNull {
                    !saved.label.isNullOrBlank() && it.format.label == saved.label && it.format.language == saved.language
                }
        }
        val preferred = manual ?: candidates.map { candidate ->
            val format = candidate.format
            candidate to ChineseSubtitles.preference(format.language, format.label,
                format.selectionFlags and C.SELECTION_FLAG_FORCED != 0,
                format.selectionFlags and C.SELECTION_FLAG_DEFAULT != 0)
        }.filter { it.second.language != ChineseSubtitles.Language.OTHER }.maxByOrNull { it.second }?.first
        val parameters = active.trackSelectionParameters
        val override = preferred?.let { TrackSelectionOverride(it.group, it.index) }
        val previous = parameters.overrides.values.firstOrNull { it.type == C.TRACK_TYPE_TEXT }
        if (previous == override) return
        val builder = parameters.buildUpon().clearOverridesOfType(C.TRACK_TYPE_TEXT)
        override?.let { builder.setOverrideForType(it) }
        active.trackSelectionParameters = builder.build()
    }
    private data class TrackChoice(val option: PlaybackChoice, val group: TrackGroup? = null, val index: Int = -1)

    private fun trackChoices(type: Int): List<TrackChoice> {
        val active = player ?: return emptyList()
        val groups = active.currentTracks.groups.filter { it.type == type }
        if (groups.isEmpty()) return emptyList()
        val subtitles = type == C.TRACK_TYPE_TEXT
        val overrides = active.trackSelectionParameters.overrides.values
        val automatic = if (subtitles) !subtitlesOff && manualSubtitle == null else overrides.none { it.type == type }
        val choices = mutableListOf(TrackChoice(PlaybackChoice("auto",
            if (subtitles) "自动选择中文字幕" else "自动选择音轨", selected = automatic)))
        if (subtitles) choices += TrackChoice(PlaybackChoice("off", "关闭字幕", selected = subtitlesOff))
        var trackNumber = 0
        groups.forEachIndexed { groupIndex, group ->
            val mediaGroup = group.mediaTrackGroup
            for (index in 0 until group.length) {
                trackNumber++
                val format = group.getTrackFormat(index)
                val language = format.language?.takeIf { it.isNotBlank() && it != "und" }
                    ?.let { java.util.Locale.forLanguageTag(it).getDisplayLanguage(java.util.Locale.CHINA) }
                val name = format.label?.takeIf { it.isNotBlank() } ?: language
                    ?: (if (subtitles) "字幕" else "音轨") + " $trackNumber"
                val channels = if (subtitles) "" else when (format.channelCount) {
                    1 -> " · 单声道"; 2 -> " · 立体声"; 6 -> " · 5.1 声道"; 8 -> " · 7.1 声道"; else -> ""
                }
                val supported = group.isTrackSupported(index)
                val state = if (!supported) " · 设备不支持" else if (group.isTrackSelected(index)) " · 当前" else ""
                val selected = !automatic && overrides.any { it.mediaTrackGroup == mediaGroup && index in it.trackIndices }
                val id = "$groupIndex:$index:${mediaGroup.hashCode()}"
                choices += TrackChoice(PlaybackChoice(id, name + channels + state, supported, selected), mediaGroup, index)
            }
        }
        return choices
    }

    private fun chooseTrack(type: Int, id: String): Boolean {
        val active = player ?: return false
        val choice = trackChoices(type).firstOrNull { it.option.id == id && it.option.available } ?: return false
        val subtitles = type == C.TRACK_TYPE_TEXT
        if (subtitles) {
            subtitlesOff = id == "off"
            manualSubtitle = choice.group?.getFormat(choice.index)
        }
        val params = active.trackSelectionParameters.buildUpon().clearOverridesOfType(type)
            .setTrackTypeDisabled(type, subtitles && subtitlesOff)
        choice.group?.let { params.setOverrideForType(TrackSelectionOverride(it, choice.index)) }
        active.trackSelectionParameters = params.build()
        if (subtitles && id == "auto") selectSubtitle(active, active.currentTracks)
        return true
    }

    private fun showTracks(type: Int) {
        val choices = trackChoices(type).map { it.option }
        if (choices.isEmpty()) {
            Toast.makeText(this, if (type == C.TRACK_TYPE_AUDIO) "没有可选择的音轨" else "没有内嵌字幕", Toast.LENGTH_SHORT).show()
            return
        }
        showChoiceMenu(if (type == C.TRACK_TYPE_AUDIO) "音轨" else "字幕", choices) { id ->
            if (chooseTrack(type, id)) controls.show()
        }
    }

    private fun showChoiceMenu(title: String, choices: List<PlaybackChoice>, action: (String) -> Unit): AlertDialog {
        val labels = choices.map { it.label }
        val adapter = object : android.widget.ArrayAdapter<String>(this, android.R.layout.select_dialog_singlechoice, labels) {
            override fun areAllItemsEnabled() = false
            override fun isEnabled(position: Int) = choices[position].available
            override fun getView(position: Int, convertView: View?, parent: android.view.ViewGroup): View = super.getView(position, convertView, parent).apply {
                (this as TextView).setTextColor(if (isEnabled(position)) Color.WHITE else 0xFF7E8B95.toInt())
            }
        }
        val dialog = AlertDialog.Builder(this).setTitle(title)
            .setSingleChoiceItems(adapter, choices.indexOfFirst { it.selected }) { dialog, index ->
                if (!adapter.isEnabled(index)) return@setSingleChoiceItems
                dialog.dismiss()
                action(choices[index].id)
            }.setNegativeButton("取消", null).create()
        showMenu(dialog)
        return dialog
    }
    private fun showMenu(dialog: AlertDialog) {
        resetExitConfirmation(); controls.onModalOpened()
        menu = dialog
        dialog.setOnDismissListener {
            if (menu === dialog) { menu = null; controls.onModalClosed() }
        }
        dialog.show()
    }
    private fun options() {
        if (resolvingSource || overlay.visibility == View.VISIBLE) return
        if (request?.provider == "bilibili") {
            if (currentSource?.qualities?.isNotEmpty() == true) showQualities()
            else Toast.makeText(this, "当前使用 B 站提供的${if (currentSource?.preview == true) "试看" else "视频"}档位", Toast.LENGTH_SHORT).show()
            return
        }
        val dialog = AlertDialog.Builder(this).setTitle("播放设置")
            .setItems(arrayOf("画质 / 码率", "原画播放")) { _, which ->
                if (which == 0 && currentSource?.qualities?.isNotEmpty() == true) showQualities()
                else { attemptedQualities.clear(); fallbackNotice = null; loadSource(which == 0) }
            }.setNegativeButton("取消", null).create()
        showMenu(dialog)
    }
    private fun resetExitConfirmation() {
        lastBackAt = -1L; exitToast?.cancel(); exitToast = null
    }
    private fun canRestartOpening(): Boolean =
        !shortMode && !hasRenderedVideo && ::overlay.isInitialized && overlay.visibility != View.VISIBLE &&
            lifecycle.canRestartOpening(resolvingSource, position)

    private fun updateRestartHint() {
        restartHint.visibility = if (canRestartOpening()) View.VISIBLE else View.GONE
    }

    private fun back() {
        menu?.takeIf { it.isShowing }?.let {
            resetExitConfirmation(); it.dismiss(); return
        }
        if (canRestartOpening()) {
            resetExitConfirmation()
            position = 0
            progressLoaded = true
            controls.dismissIfVisible()
            updateRestartHint()
            player?.seekTo(0L)
            Log.i(TAG, "Opening restart from beginning")
            return
        }
        if (::controls.isInitialized && controls.dismissIfVisible()) {
            resetExitConfirmation()
            return
        }
        val now = SystemClock.elapsedRealtime()
        if (lastBackAt >= 0 && now - lastBackAt <= 2_000) {
            Log.i(TAG, "Exit confirmed")
            resetExitConfirmation(); finish(); return
        }
        lastBackAt = now
        Log.i(TAG, "Exit armed")
        exitToast?.cancel()
        exitToast = Toast.makeText(this, "再按一次返回退出播放", Toast.LENGTH_SHORT).also { it.show() }
    }
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) resetExitConfirmation()
        return super.dispatchTouchEvent(event)
    }
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.keyCode == KeyEvent.KEYCODE_BACK && Build.VERSION.SDK_INT < 33) {
            if (event.action == KeyEvent.ACTION_UP && !event.isCanceled) back()
            return true
        }
        if (event.action == KeyEvent.ACTION_DOWN && event.keyCode != KeyEvent.KEYCODE_BACK) resetExitConfirmation()
        if (RemoteMenuKey.matches(event)) {
            if (RemoteMenuKey.shortRelease(event, menuPress, "player")) showHistory()
            return true
        }
        if (shortMode) {
            val key = event.keyCode
            if (key == KeyEvent.KEYCODE_DPAD_LEFT || key == KeyEvent.KEYCODE_DPAD_RIGHT ||
                key == KeyEvent.KEYCODE_MEDIA_FAST_FORWARD || key == KeyEvent.KEYCODE_MEDIA_REWIND) {
                if (!resolvingSource && !shortFailed) controls.handle(event)
                return true
            }
            val videoKey = key in intArrayOf(KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN,
                KeyEvent.KEYCODE_DPAD_CENTER,
                KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_MEDIA_PLAY,
                KeyEvent.KEYCODE_MEDIA_PAUSE, KeyEvent.KEYCODE_MEDIA_NEXT, KeyEvent.KEYCODE_MEDIA_PREVIOUS)
            if (videoKey) {
                if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) when (key) {
                    KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_MEDIA_NEXT -> shortFeed?.next()
                    KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_MEDIA_PREVIOUS -> shortFeed?.previous()
                    KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> toggleShortVideo()
                    KeyEvent.KEYCODE_MEDIA_PLAY -> {
                        controls.dismissIfVisible()
                        lifecycle.playIntent = true; player?.playWhenReady = lifecycle.shouldPlay
                    }
                    KeyEvent.KEYCODE_MEDIA_PAUSE -> {
                        controls.dismissIfVisible()
                        lifecycle.playIntent = false; player?.pause()
                    }
                }
                return true
            }
        }
        if (lifecycle.awaitingOpening && !shortMode) {
            val key = event.keyCode
            if (key == KeyEvent.KEYCODE_MEDIA_PLAY || key == KeyEvent.KEYCODE_MEDIA_PAUSE ||
                key == KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE || key == KeyEvent.KEYCODE_DPAD_CENTER || key == KeyEvent.KEYCODE_ENTER) {
                if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
                    lifecycle.playIntent = when (key) {
                        KeyEvent.KEYCODE_MEDIA_PLAY -> true
                        KeyEvent.KEYCODE_MEDIA_PAUSE -> false
                        else -> !lifecycle.playIntent
                    }
                }
                return true
            }
        }
        if (!resolvingSource && !lifecycle.awaitingOpening && ::controls.isInitialized && ::overlay.isInitialized &&
            overlay.visibility != View.VISIBLE && controls.handle(event)) return true
        return super.dispatchKeyEvent(event)
    }
    private fun fullscreen() {
        if (Build.VERSION.SDK_INT >= 30) window.insetsController?.apply {
            hide(WindowInsets.Type.statusBars() or WindowInsets.Type.navigationBars())
            systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_LAYOUT_STABLE
        }
    }
    private fun label(value: String, size: Float) = TextView(this).apply { text = value; textSize = size; setTextColor(Color.WHITE); gravity = Gravity.CENTER_VERTICAL }
    private fun button(value: String, resource: Int, action: () -> Unit) = label(value, 16f).apply {
        id = resource; gravity = Gravity.CENTER; isFocusable = true; isFocusableInTouchMode = true; isClickable = true
        background = background(false)
        setOnFocusChangeListener { view, focused -> view.background = background(focused); setTextColor(if (focused) Color.BLACK else Color.WHITE) }
        setOnClickListener { action() }
    }
    private fun background(focused: Boolean) = GradientDrawable().apply { setColor(if (focused) Color.WHITE else 0xFF304050.toInt()); cornerRadius = dp(8).toFloat() }
    private fun dp(value: Int) = (value * resources.displayMetrics.density + .5f).toInt()
    companion object {
        private const val TAG = "LaodaPlayback"
        private const val SHORT_MODE = "short_video_mode"
        internal const val COMPANION_SESSION = "desktop_companion_session"
        fun shortVideoIntent(context: Context, selected: com.laoda.launcher.bili.BiliVideo? = null) =
            (selected?.request()?.intent(context) ?: Intent(context, PlaybackActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)).putExtra(SHORT_MODE, true)
    }
}
