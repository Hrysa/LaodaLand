package com.laoda.launcher.playback

import org.junit.Assert.*
import org.junit.Test

class RemoteMenuMappingTest {
    @Test fun ordinaryAndroidMenuRemainsSupported() {
        assertTrue(RemoteMenuMapping.matches(82, 139, 0, 0))
        assertTrue(RemoteMenuMapping.matches(82, 0, 0, 0))
    }
    @Test fun capturedXiaomiPhysicalKeyIsRecognizedEvenWithADifferentLogicalCode() {
        assertTrue(RemoteMenuMapping.matches(0, 127, 0x2717, 0x32b8))
        assertTrue(RemoteMenuMapping.matches(204, 127, 0x2717, 0x32b8))
        assertFalse(RemoteMenuMapping.matches(204, 127, 1, 1))
        assertFalse(RemoteMenuMapping.matches(204, 127, 0x2717, 0x1234))
    }
    @Test fun homeBackArrowsVoiceAndVolumeAreNotRemapped() {
        for ((code, scan) in listOf(3 to 102, 4 to 158, 19 to 103, 20 to 108, 21 to 105, 22 to 106, 24 to 115, 25 to 114, 231 to 0))
            assertFalse(RemoteMenuMapping.matches(code, scan, 0x2717, 0x32b8))
    }
    @Test fun observedMiTvCanceledMenuProxyIsDistinctFromARealCanceledPress() {
        assertTrue(RemoteMenuMapping.isMiTvProxy("MiTV-ASTP0", 82, 0, true, 0))
        assertFalse(RemoteMenuMapping.isMiTvProxy("MiTV-ASTP0", 82, 127, true, 0))
        assertFalse(RemoteMenuMapping.isMiTvProxy("MiTV-ASTP0", 82, 0, false, 0))
        assertFalse(RemoteMenuMapping.isMiTvProxy("MiTV-ASTP0", 82, 0, true, 500))
        assertFalse(RemoteMenuMapping.isMiTvProxy("Pixel", 82, 0, true, 0))
        assertFalse(RemoteMenuMapping.isMiTvProxy("MiTV-ASTP0", 3, 0, true, 0))
    }
    @Test fun firmwareDuplicatesAreSuppressedAcrossScreenChanges() {
        val gate = MenuGestureGate()
        assertTrue(gate.accept(1000))
        assertFalse(gate.accept(1000)); assertFalse(gate.accept(1100))
        assertTrue(gate.accept(1400)); assertTrue(gate.accept(2400))
    }
}
