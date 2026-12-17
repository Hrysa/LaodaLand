package com.laoda.launcher.playback

import org.junit.Assert.*
import org.junit.Test

class MenuPressTest {
    @Test fun tapTriggersExactlyOnceOnRelease() {
        val press = MenuPress(); press.down(1000, 0, false)
        assertTrue(press.release(1100, false, 500)); assertFalse(press.release(1100, false, 500))
    }
    @Test fun repeatAndLongHoldAreNotTaps() {
        val press = MenuPress(); press.down(1000, 0, false); press.down(1100, 1, false)
        assertFalse(press.release(1200, false, 500))
        press.down(2000, 0, false); assertFalse(press.release(2500, false, 500))
        press.down(3000, 0, true); assertFalse(press.release(3100, false, 500))
    }
    @Test fun canceledOrAbandonedPressDoesNotOpenHistoryInAnotherScreen() {
        val press = MenuPress(); press.down(1000, 0, false)
        assertFalse(press.release(1100, true, 500))
        press.down(2000, 0, false); press.reset(); assertFalse(press.release(2100, false, 500))
    }
}
