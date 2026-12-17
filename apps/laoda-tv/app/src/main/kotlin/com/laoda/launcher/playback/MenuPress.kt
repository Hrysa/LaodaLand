package com.laoda.launcher.playback

/** Shared by desktop, player and history; key repeats or canceled releases never count as taps. */
class MenuPress {
    private var downAt = -1L
    private var held = false
    fun down(time: Long, repeat: Int, longPress: Boolean) {
        if (repeat == 0) { downAt = time; held = false }
        if (longPress || repeat > 0) held = true
    }
    fun release(time: Long, canceled: Boolean, timeout: Int): Boolean {
        val short = downAt >= 0 && !held && !canceled && time - downAt in 0L until timeout.toLong()
        reset(); return short
    }
    fun reset() { downAt = -1L; held = false }
}
