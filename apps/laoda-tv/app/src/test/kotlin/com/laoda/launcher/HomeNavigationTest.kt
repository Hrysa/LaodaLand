package com.laoda.launcher

import org.junit.Assert.*
import org.junit.Test

class HomeNavigationTest {
    @Test fun homeFromPlayerPreservesStateAndNextHomeResetsFocus() {
        val state = HomeNavigation()
        state.resumed(); state.leftDesktop()
        assertFalse(state.resetOnHome())
        assertTrue(state.resumed())
        assertTrue(state.resetOnHome())
    }
    @Test fun temporaryPauseToDeliverForegroundHomeDoesNotCountAsLeaving() {
        val state = HomeNavigation(); state.resumed()
        // Android pauses the Activity to deliver onNewIntent, without stopping/leaving it.
        assertTrue(state.resetOnHome())
        assertFalse(state.resumed())
        assertTrue(state.resetOnHome())
    }
    @Test fun explicitLaunchCoversAnImmediateHomeBeforeOnStop() {
        val state = HomeNavigation(); state.resumed(); state.leftDesktop()
        assertFalse(state.isDesktopForeground); assertFalse(state.resetOnHome())
        assertTrue(state.resumed()); assertTrue(state.resetOnHome())
    }
    @Test fun duplicateRequestsBeforeResumingDoNotPrematurelyReset() {
        val state = HomeNavigation(); state.resumed(); state.leftDesktop()
        repeat(2) { assertFalse(state.resetOnHome()) }
        assertTrue(state.resumed()); assertTrue(state.resetOnHome())
    }
    @Test fun ordinaryReturnAndFailedLaunchKeepNormalDesktopHomeBehavior() {
        val state = HomeNavigation(); state.resumed(); state.leftDesktop()
        assertTrue(state.resumed())
        state.leftDesktop(); state.resumed() // A failed start restores the previous foreground state.
        assertTrue(state.resetOnHome())
    }
    @Test fun coldStartBeginsAtDefaultAndDoesNotResetTwice() {
        val state = HomeNavigation()
        assertFalse(state.resetOnHome())
        assertTrue(state.resumed()); assertTrue(state.resetOnHome())
    }
}
