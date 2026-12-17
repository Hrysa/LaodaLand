package com.laoda.launcher.playback

import android.app.Activity
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.Gravity
import android.view.KeyEvent
import android.view.LayoutInflater
import android.view.View
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ImageButton
import android.widget.SeekBar
import android.widget.TextView
import androidx.media3.common.C
import androidx.media3.common.PlaybackParameters
import androidx.media3.common.Player
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import com.laoda.launcher.R
import androidx.media3.ui.R as MediaUiR
import java.util.Locale
import kotlin.math.abs

/** TV controller independent of PlayerView's default controller and focus/key dispatch. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class TvPlaybackControls(
    private val activity: Activity,
    private val onQuality: () -> Unit,
    private val onAudio: () -> Unit,
    private val onSubtitles: () -> Unit,
    private val onSpeed: () -> Unit,
    private val onFullVisibility: (Boolean) -> Unit,
    private val onFocusVideo: () -> Unit,
    private val seekProfile: SeekBehavior.Profile = SeekBehavior.Profile.MOVIE,
) {
    val view = FrameLayout(activity).apply { visibility = View.GONE }
    private val main = Handler(Looper.getMainLooper())
    private val panel = LinearLayout(activity).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(dp(24), dp(22), dp(24), dp(18))
        background = GradientDrawable(GradientDrawable.Orientation.BOTTOM_TOP,
            intArrayOf(0xEE000000.toInt(), 0xC0000000.toInt(), Color.TRANSPARENT))
    }
    private val elapsed = text("00:00", 16f)
    private val total = text("--:--", 14f).apply { setTextColor(0xFFBDCBD5.toInt()); gravity = Gravity.END or Gravity.CENTER_VERTICAL }
    private val timeline = SeekBar(activity).apply {
        id = R.id.playback_progress; max = 10_000; isFocusable = false
        contentDescription = "播放进度"
        progressTintList = ColorStateList.valueOf(Color.WHITE)
        secondaryProgressTintList = ColorStateList.valueOf(0x887B8D9B.toInt())
        thumbTintList = ColorStateList.valueOf(Color.WHITE)
        splitTrack = false
    }
    private val hint = text("", 14f).apply { gravity = Gravity.CENTER; visibility = View.GONE; id = R.id.playback_seek_hint }
    private val buttons = LinearLayout(activity).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
    private val pause = iconButton("暂停", R.id.playback_pause, MediaUiR.drawable.exo_styled_controls_pause) { togglePlayback() }
    private val audio = iconButton("音轨", R.id.playback_audio, MediaUiR.drawable.exo_ic_audiotrack) { onAudio() }
    private val subtitles = iconButton("字幕", R.id.playback_subtitles, MediaUiR.drawable.exo_styled_controls_subtitle_off) { onSubtitles() }
    private val quality = textButton("—", R.id.playback_quality) { onQuality() }.apply { contentDescription = "选择画质与码率" }
    private val speed = textButton("1×", R.id.playback_speed) { onSpeed() }
    private val actions get() = listOf(pause, audio, subtitles, speed, quality).filter { it.isEnabled && it.visibility == View.VISIBLE }
    private var player: Player? = null
    private var fullVisible = false
    private var buttonMode = false
    private var lastButton: View = pause
    private var modalOpen = false
    private var hostActive = true
    private var initialReadyShown = false
    private var seeking = false
    private var touchSeeking = false
    private var keyHold: SeekKeyHold? = null
    private var holdOrigin = 0L
    private var seekOrigin = 0L
    private var seekTarget = 0L
    private var seekWasPlaying = false

    private val autoHide = Runnable { if (!seeking && !modalOpen && player?.playWhenReady == true) hide() }
    private val hidePreview = Runnable { if (!seeking && !fullVisible) hide() }
    private val tick = object : Runnable {
        override fun run() {
            if (!hostActive || view.visibility != View.VISIBLE) return
            update()
            main.postDelayed(this, 500)
        }
    }
    private val repeatSeek = object : Runnable {
        override fun run() {
            if (!hostActive || !seeking || keyHold == null || touchSeeking) return
            updateHeldSeek()
            main.postDelayed(this, SeekBehavior.PREVIEW_INTERVAL_MS)
        }
    }
    private val finishKeySeek = Runnable {
        if (keyHold?.releasedAt != null) {
            updateHeldSeek()
            commitSeek()
        }
    }
    private val listener = object : Player.Listener {
        override fun onPlaybackStateChanged(state: Int) {
            update()
            if (state == Player.STATE_READY && !initialReadyShown) {
                initialReadyShown = true
                if (!seeking) show()
            } else if (state == Player.STATE_ENDED) show()
        }
        override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) { update(); if (fullVisible) scheduleHide() }
        override fun onTracksChanged(tracks: Tracks) { update() }
        override fun onPlaybackParametersChanged(playbackParameters: PlaybackParameters) { update() }
        override fun onVideoSizeChanged(videoSize: VideoSize) { setResolution(videoSize.width, videoSize.height) }
    }

    init {
        val times = LinearLayout(activity).apply { orientation = LinearLayout.HORIZONTAL }
        times.addView(elapsed, LinearLayout.LayoutParams(0, dp(26), 1f))
        times.addView(total, LinearLayout.LayoutParams(-2, dp(26)))
        panel.addView(times)
        panel.addView(timeline, LinearLayout.LayoutParams(-1, dp(28)))
        panel.addView(hint, LinearLayout.LayoutParams(-1, dp(26)))
        buttons.addView(pause, LinearLayout.LayoutParams(dp(48), dp(48)))
        buttons.addView(audio, LinearLayout.LayoutParams(dp(48), dp(48)).apply { leftMargin = dp(8) })
        buttons.addView(subtitles, LinearLayout.LayoutParams(dp(48), dp(48)).apply { leftMargin = dp(8) })
        buttons.addView(View(activity), LinearLayout.LayoutParams(0, 1, 1f))
        buttons.addView(speed, LinearLayout.LayoutParams(-2, dp(48)))
        buttons.addView(quality, LinearLayout.LayoutParams(-2, dp(48)))
        panel.addView(buttons, LinearLayout.LayoutParams(-1, dp(56)).apply { topMargin = dp(6) })
        view.addView(panel, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM))
        timeline.setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onStartTrackingTouch(seekBar: SeekBar) {
                touchSeeking = true
                if (!beginSeek()) { touchSeeking = false; return }
                clearKeyHold()
            }
            override fun onProgressChanged(seekBar: SeekBar, progress: Int, fromUser: Boolean) {
                if (fromUser && seeking && touchSeeking) {
                    seekTarget = ((player?.duration ?: 0).coerceAtLeast(0) * progress / 10_000).coerceAtLeast(0)
                    update()
                }
            }
            override fun onStopTrackingTouch(seekBar: SeekBar) { if (seeking && touchSeeking) commitSeek() }
        })
    }

    fun bind(next: Player?) {
        cancelSeeking(restorePlayback = false)
        player?.removeListener(listener)
        player = next; initialReadyShown = false
        next?.addListener(listener)
        if (next == null) { setResolution(0, 0); hide() } else update()
    }
    fun setResolution(width: Int, height: Int) {
        quality.text = if (width > 0 && height > 0) "${width}×${height}" else "—"
        quality.contentDescription = if (width > 0 && height > 0) "画质与码率，当前分辨率 ${width}×${height}" else "选择画质与码率"
    }
    fun onHostResume() { hostActive = true; if (view.visibility == View.VISIBLE) startTick() }
    /** Returns the user's play intent if a preview had temporarily paused the player. */
    fun onHostPause(): Boolean? {
        val intent = cancelSeeking(restorePlayback = false)
        hostActive = false; hide()
        return intent
    }
    fun dispose() { hostActive = false; bind(null); main.removeCallbacksAndMessages(null) }
    fun onModalOpened() { cancelSeeking(); if (!fullVisible) hide(); modalOpen = true; main.removeCallbacks(autoHide); main.removeCallbacks(hidePreview) }
    fun onModalClosed() { modalOpen = false; if (fullVisible) scheduleHide() }
    fun show() {
        if (!hostActive || seekProfile == SeekBehavior.Profile.SHORT_VIDEO) return
        fullVisible = true; hint.visibility = View.GONE; buttons.visibility = View.VISIBLE
        view.visibility = View.VISIBLE; onFullVisibility(true); update(); startTick(); scheduleHide()
    }
    fun dismissIfVisible(): Boolean {
        if (view.visibility != View.VISIBLE) return false
        hide()
        return true
    }
    fun hide() {
        if (seeking) cancelSeeking()
        fullVisible = false; buttonMode = false; view.visibility = View.GONE
        main.removeCallbacks(autoHide); main.removeCallbacks(hidePreview); main.removeCallbacks(tick)
        onFullVisibility(false); onFocusVideo()
    }
    fun cancelSeeking(restorePlayback: Boolean = true): Boolean? {
        if (!seeking) return null
        val intent = seekWasPlaying
        seeking = false; touchSeeking = false; clearKeyHold()
        if (restorePlayback) player?.playWhenReady = intent
        hint.visibility = View.GONE
        return intent
    }
    fun confirmSeek(): Boolean {
        if (!seeking) return false
        updateHeldSeek()
        commitSeek()
        return true
    }
    fun handle(event: KeyEvent): Boolean {
        val key = event.keyCode
        if (key == KeyEvent.KEYCODE_DPAD_LEFT || key == KeyEvent.KEYCODE_DPAD_RIGHT) {
            if (buttonMode && fullVisible && !seeking) {
                if (event.action == KeyEvent.ACTION_DOWN) scheduleHide()
                return false // Let the focused native button and Android focus navigation handle the row.
            } else if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
                val hold = keyHold
                if (hold?.continueBurst(key, event.deviceId, event.eventTime) == true) {
                    main.removeCallbacks(finishKeySeek)
                    updateHeldSeek()
                    return true
                }
                if (hold?.releasedAt != null) finishKeySeek.run()
                else if (hold?.matches(key, event.deviceId) == true) return true
                if (!seeking && !beginSeek()) return true
                keyHold = SeekKeyHold(key, event.deviceId, event.eventTime)
                holdOrigin = seekTarget
                moveTarget(if (key == KeyEvent.KEYCODE_DPAD_LEFT) -seekProfile.tapMs else seekProfile.tapMs)
                main.removeCallbacks(repeatSeek); main.postDelayed(repeatSeek, SeekBehavior.HOLD_DELAY_MS)
            } else if (event.action == KeyEvent.ACTION_UP) {
                val hold = keyHold
                if (hold == null || !hold.matches(key, event.deviceId) || hold.releasedAt != null) return true
                if (event.isCanceled) hide() else {
                    val waitForBurst = hold.release(event.eventTime)
                    updateHeldSeek(event.eventTime)
                    if (waitForBurst) {
                        main.postAtTime(finishKeySeek, event.eventTime + hold.repeatGapMs)
                    } else commitSeek()
                }
            }
            return true
        }
        if (key in intArrayOf(KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER)) {
            if (buttonMode && fullVisible && !seeking) return false // Activate the focused native button.
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
                if (!confirmSeek()) togglePlayback()
            }
            return true
        }
        if (key == KeyEvent.KEYCODE_DPAD_DOWN || key == KeyEvent.KEYCODE_DPAD_UP) {
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
                if (seeking) commitSeek()
                show()
                if (key == KeyEvent.KEYCODE_DPAD_DOWN) {
                    buttonMode = true
                    (lastButton.takeIf { it.isEnabled } ?: pause).requestFocus()
                    scheduleHide()
                } else { buttonMode = false; onFocusVideo(); scheduleHide() }
            }
            return true
        }
        if (key in intArrayOf(KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_MEDIA_PLAY, KeyEvent.KEYCODE_MEDIA_PAUSE,
                KeyEvent.KEYCODE_MEDIA_FAST_FORWARD, KeyEvent.KEYCODE_MEDIA_REWIND)) {
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) when (key) {
                KeyEvent.KEYCODE_MEDIA_PLAY -> { cancelSeeking(); player?.play(); show() }
                KeyEvent.KEYCODE_MEDIA_PAUSE -> { cancelSeeking(); player?.pause(); show() }
                KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE -> togglePlayback()
                else -> { if (beginSeek()) { moveTarget(if (key == KeyEvent.KEYCODE_MEDIA_REWIND) -seekProfile.tapMs else seekProfile.tapMs); commitSeek() } }
            }
            return true
        }
        return false
    }
    private fun beginSeek(): Boolean {
        val active = player ?: return false
        if (!active.isCurrentMediaItemSeekable || active.duration <= 0 || active.duration == C.TIME_UNSET) {
            showPreview(); hint.text = "当前内容暂不可快进/快退"
            main.removeCallbacks(hidePreview); main.postDelayed(hidePreview, 1_200)
            return false
        }
        if (!seeking) {
            seekOrigin = active.currentPosition.coerceAtLeast(0); seekTarget = seekOrigin
            seekWasPlaying = active.playWhenReady; seeking = true; active.pause()
            android.util.Log.i("LaodaPlayback", "Seek preview started position_ms=$seekOrigin")
        }
        showPreview(); return true
    }
    private fun showPreview() {
        fullVisible = false; buttonMode = false; buttons.visibility = if (touchSeeking) View.INVISIBLE else View.GONE; hint.visibility = if (touchSeeking) View.GONE else View.VISIBLE
        view.visibility = View.VISIBLE; main.removeCallbacks(autoHide); main.removeCallbacks(hidePreview)
        onFullVisibility(false); onFocusVideo(); update(); startTick()
    }
    private fun moveTarget(delta: Long) {
        val duration = player?.duration?.coerceAtLeast(0) ?: 0
        seekTarget = (seekTarget + delta).coerceIn(0, duration)
        updateTimeline()
    }
    private fun updateHeldSeek(now: Long = SystemClock.uptimeMillis()) {
        val hold = keyHold ?: return
        val heldFor = hold.elapsedAt(now)
        if (heldFor < SeekBehavior.HOLD_DELAY_MS) return
        val target = SeekBehavior.target(holdOrigin, player?.duration ?: 0, heldFor,
            hold.key == KeyEvent.KEYCODE_DPAD_RIGHT, seekProfile)
        if (target != seekTarget) {
            seekTarget = target
            updateTimeline()
        }
    }
    private fun commitSeek() {
        if (!seeking) return
        val target = seekTarget; val intent = seekWasPlaying
        val hold = keyHold
        val heldFor = hold?.elapsedAt(SystemClock.uptimeMillis()) ?: 0
        seeking = false; touchSeeking = false; clearKeyHold()
        android.util.Log.i("LaodaPlayback", "Seek preview committed target_ms=$target delta_ms=${target - seekOrigin} " +
            "held_ms=$heldFor pulses=${hold?.pulses ?: 0} device=${hold?.deviceId ?: -1}")
        player?.let { it.seekTo(target); it.playWhenReady = intent }
        update(); hint.text = "已跳转至 ${time(target)}"
        main.removeCallbacks(hidePreview); main.postDelayed(hidePreview, 1_000)
    }
    private fun clearKeyHold() {
        keyHold = null
        main.removeCallbacks(repeatSeek)
        main.removeCallbacks(finishKeySeek)
    }
    private fun togglePlayback() {
        cancelSeeking()
        player?.let { if (it.playWhenReady) it.pause() else it.play() }
        show()
    }
    private fun update() {
        val active = player
        updateTimeline()
        val playing = active?.playWhenReady == true
        pause.setImageResource(if (playing) MediaUiR.drawable.exo_styled_controls_pause else MediaUiR.drawable.exo_styled_controls_play)
        pause.contentDescription = if (playing) "暂停" else "播放"
        pause.tooltipText = pause.contentDescription
        audio.isEnabled = active?.currentTracks?.groups?.any { it.type == C.TRACK_TYPE_AUDIO } == true
        subtitles.isEnabled = active?.currentTracks?.groups?.any { it.type == C.TRACK_TYPE_TEXT } == true
        audio.alpha = if (audio.isEnabled) 1f else .4f
        subtitles.alpha = if (subtitles.isEnabled) 1f else .4f
        speed.isEnabled = active?.isCommandAvailable(Player.COMMAND_SET_SPEED_AND_PITCH) == true
        speed.alpha = if (speed.isEnabled) 1f else .4f
        speed.text = PlaybackSpeeds.label(active?.playbackParameters?.speed ?: 1f)
        speed.contentDescription = "播放倍速 ${speed.text}"
        val captionsOn = active?.currentTracks?.groups?.any { it.type == C.TRACK_TYPE_TEXT && it.isSelected } == true
        subtitles.setImageResource(if (captionsOn) MediaUiR.drawable.exo_styled_controls_subtitle_on else MediaUiR.drawable.exo_styled_controls_subtitle_off)
        val enabled = actions
        enabled.forEachIndexed { index, button ->
            button.nextFocusLeftId = enabled[(index - 1).coerceAtLeast(0)].id
            button.nextFocusRightId = enabled[(index + 1).coerceAtMost(enabled.lastIndex)].id
            button.nextFocusUpId = R.id.playback_view
        }
    }
    private fun updateTimeline() {
        val active = player
        val duration = active?.duration?.takeIf { it > 0 && it != C.TIME_UNSET } ?: 0
        val current = if (seeking) seekTarget else active?.currentPosition?.coerceAtLeast(0) ?: 0
        elapsed.text = time(current); total.text = if (duration > 0) time(duration) else "--:--"
        timeline.isEnabled = duration > 0 && active?.isCurrentMediaItemSeekable == true
        timeline.progress = if (duration > 0) (current.coerceAtMost(duration) * 10_000 / duration).toInt() else 0
        timeline.secondaryProgress = if (duration > 0) ((active?.bufferedPosition ?: 0).coerceIn(0, duration) * 10_000 / duration).toInt() else 0
        if (seeking) {
            val delta = seekTarget - seekOrigin
            hint.text = (if (delta < 0) "快退 −" else "快进 +") + time(abs(delta)) + "  ·  松开跳转"
        }
    }
    private fun scheduleHide() {
        main.removeCallbacks(autoHide)
        if (fullVisible && !modalOpen && player?.playWhenReady == true) main.postDelayed(autoHide, 4_000)
    }
    private fun startTick() { main.removeCallbacks(tick); if (hostActive) main.post(tick) }
    private fun text(value: String, size: Float) = TextView(activity).apply {
        text = value; textSize = size; setTextColor(Color.WHITE); gravity = Gravity.CENTER_VERTICAL
    }
    private fun iconButton(title: String, resource: Int, drawable: Int, action: () -> Unit): ImageButton =
        (LayoutInflater.from(activity).inflate(R.layout.tv_player_icon_button, null, false) as ImageButton).apply {
            id = resource; contentDescription = title; tooltipText = title
            setImageResource(drawable)
            configureButton(this, action)
        }
    private fun textButton(value: String, resource: Int, action: () -> Unit) = text(value, 15f).apply {
        id = resource; gravity = Gravity.CENTER; minWidth = dp(90); maxLines = 1
        setPadding(dp(14), 0, dp(14), 0)
        val attributes = activity.obtainStyledAttributes(intArrayOf(android.R.attr.selectableItemBackground))
        try { background = attributes.getDrawable(0)?.mutate() } finally { attributes.recycle() }
        configureButton(this, action)
    }
    private fun configureButton(button: View, action: () -> Unit) {
        button.isFocusable = true; button.isFocusableInTouchMode = false; button.isClickable = true
        button.setOnClickListener { action() }
        button.setOnFocusChangeListener { focusedButton, focused ->
            if (focused) { buttonMode = true; lastButton = focusedButton; scheduleHide() }
        }
        button.setOnKeyListener { focusedButton, keyCode, _ ->
            val enabled = actions
            (keyCode == KeyEvent.KEYCODE_DPAD_LEFT && enabled.firstOrNull() === focusedButton) ||
                (keyCode == KeyEvent.KEYCODE_DPAD_RIGHT && enabled.lastOrNull() === focusedButton)
        }
    }
    private fun time(milliseconds: Long): String {
        val seconds = milliseconds.coerceAtLeast(0) / 1_000
        return if (seconds >= 3_600) String.format(Locale.ROOT, "%d:%02d:%02d", seconds / 3_600, seconds / 60 % 60, seconds % 60)
        else String.format(Locale.ROOT, "%02d:%02d", seconds / 60, seconds % 60)
    }
    private fun dp(value: Int) = (value * activity.resources.displayMetrics.density + .5f).toInt()
}
