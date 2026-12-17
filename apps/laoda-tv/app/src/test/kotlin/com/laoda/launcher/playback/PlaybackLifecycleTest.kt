package com.laoda.launcher.playback

import org.junit.Assert.*
import org.junit.Test

class PlaybackLifecycleTest {
    @Test fun restartIsOfferedOnlyWhileInitiallyLoadingAResumePosition() {
        val state = PlaybackLifecycle()
        assertFalse(state.canRestartOpening(resolvingSource = true, resumePosition = 0))
        assertTrue(state.canRestartOpening(resolvingSource = true, resumePosition = 30_000))
        state.beginOpening()
        assertTrue(state.canRestartOpening(resolvingSource = false, resumePosition = 30_000))
        assertFalse(state.canRestartOpening(resolvingSource = false, resumePosition = 0))
        state.completeOpening()
        state.beginOpening() // Later quality changes and retries use the normal Back behavior.
        assertFalse(state.canRestartOpening(resolvingSource = true, resumePosition = 30_000))
    }

    @Test fun preparingFirstFrameKeepsAudioPausedWithoutForgettingPlaybackIntent() {
        val state = PlaybackLifecycle()
        state.resume()
        state.beginOpening()
        assertFalse(state.shouldPlay)
        state.pause(false)
        assertTrue(state.playIntent)
        state.completeOpening()
        assertFalse(state.shouldPlay)
        state.resume()
        assertTrue(state.shouldPlay)
    }

    @Test fun returningFromHomeDoesNotRequestAnotherSource() {
        val state = PlaybackLifecycle()
        assertTrue(state.needsInitialSource())
        state.resume(); assertTrue(state.shouldPlay)
        state.pause(true); assertFalse(state.shouldPlay)
        repeat(3) {
            assertFalse(state.needsInitialSource())
            state.resume(); assertTrue(state.shouldPlay)
            state.pause(true)
        }
    }
    @Test fun videoPausedByUserStaysPausedAfterReturning() {
        val state = PlaybackLifecycle()
        state.resume(); state.pause(false); state.resume()
        assertFalse(state.shouldPlay)
    }
    @Test fun resolvingSourceWhileOnHomeCannotStartBackgroundAudio() {
        val state = PlaybackLifecycle()
        state.needsInitialSource(); state.resume()
        state.pause(null) // Home pressed before the asynchronous source has produced a player.
        assertTrue(state.playIntent)
        assertFalse(state.shouldPlay)
        state.resume(); assertTrue(state.shouldPlay)
    }
    @Test fun backgroundFallbackDoesNotReplaceTheOriginalPlayIntentWithPausedState() {
        val state = PlaybackLifecycle()
        state.resume(); state.pause(true)
        state.captureIntent(false) // Background player is paused while a source/quality is replaced.
        assertTrue(state.playIntent); assertFalse(state.shouldPlay)
        state.resume(); assertTrue(state.shouldPlay)
    }
    @Test fun leavingSeekPreviewPreservesTheUsersOriginalPlayIntent() {
        val state = PlaybackLifecycle()
        state.resume()
        state.pause(true) // Controller supplies original intent, rather than its temporary preview pause.
        state.resume(); assertTrue(state.shouldPlay)
        state.captureIntent(false); state.pause(false); state.resume()
        assertFalse(state.shouldPlay)
    }
}
