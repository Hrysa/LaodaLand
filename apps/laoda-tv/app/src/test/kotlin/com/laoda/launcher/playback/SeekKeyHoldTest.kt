package com.laoda.launcher.playback

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SeekKeyHoldTest {
    @Test fun shortPulsesAtEitherRepeatRateUseOneHoldAndStopAtTheLastRelease() {
        val hold = SeekKeyHold(key = 22, deviceId = 3, startedAt = 1_000)
        assertTrue(hold.release(1_012))
        for (time in listOf(1_100L, 1_200L, 1_250L, 1_300L, 1_350L)) {
            assertTrue(hold.continueBurst(key = 22, deviceId = 3, at = time))
            assertTrue(hold.release(time + 13))
        }
        assertEquals(6, hold.pulses)
        assertEquals(363L, hold.elapsedAt(1_500))
        assertFalse(hold.continueBurst(key = 22, deviceId = 3, at = 1_500))
    }

    @Test fun aSeparateTapOrAnotherButtonCannotExtendTheBurst() {
        val hold = SeekKeyHold(key = 22, deviceId = 3, startedAt = 1_000)
        assertTrue(hold.release(1_015))
        assertFalse(hold.continueBurst(key = 22, deviceId = 4, at = 1_050))
        assertFalse(hold.continueBurst(key = 21, deviceId = 3, at = 1_055))
        assertFalse(hold.continueBurst(key = 22, deviceId = 3, at = 1_500))
        assertEquals(1, hold.pulses)
    }

    @Test fun theFirstRepeatMayArriveLaterThanSubsequentRepeats() {
        val hold = SeekKeyHold(key = 22, deviceId = 3, startedAt = 1_000)
        assertTrue(hold.release(1_012))
        assertTrue(hold.continueBurst(key = 22, deviceId = 3, at = 1_182))
        assertTrue(hold.release(1_194))
        assertFalse(hold.continueBurst(key = 22, deviceId = 3, at = 1_364))
        assertTrue(hold.continueBurst(key = 22, deviceId = 3, at = 1_267))
    }

    @Test fun realLongPressCommitsOnReleaseWithoutWaitingForMoreEvents() {
        val hold = SeekKeyHold(key = 22, deviceId = 3, startedAt = 1_000)
        assertEquals(500L, hold.elapsedAt(1_500))
        assertFalse(hold.release(1_900))
        assertEquals(900L, hold.elapsedAt(2_000))
    }
}
