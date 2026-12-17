package com.laoda.launcher.playback

/** A paused background player preserves user intent without becoming audible during async resolution. */
class PlaybackLifecycle {
    var playIntent = true
    var foreground = false
        private set
    private var sourceRequested = false
    private var initialOpeningCompleted = false
    var awaitingOpening = false
        private set
    val shouldPlay: Boolean get() = foreground && playIntent && !awaitingOpening

    fun needsInitialSource(): Boolean {
        if (sourceRequested) return false
        sourceRequested = true
        return true
    }
    fun resume() { foreground = true }
    fun beginOpening() { awaitingOpening = true }
    fun completeOpening() {
        awaitingOpening = false
        initialOpeningCompleted = true
    }
    fun canRestartOpening(resolvingSource: Boolean, resumePosition: Long): Boolean =
        !initialOpeningCompleted && (resolvingSource || awaitingOpening) && resumePosition > 0
    fun captureIntent(actual: Boolean?) {
        if (foreground && !awaitingOpening && actual != null) playIntent = actual
    }
    fun pause(actual: Boolean?) { captureIntent(actual); foreground = false }
}
