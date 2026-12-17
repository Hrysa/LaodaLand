package com.laoda.launcher.playback

object SeekBehavior {
    const val TAP_MS = 15_000L
    const val HOLD_DELAY_MS = 150L
    const val PREVIEW_INTERVAL_MS = 25L
    private const val CRUISE_AFTER_MS = 400L

    enum class Profile(val tapMs: Long, val holdSpeed: Long) {
        MOVIE(TAP_MS, 600L),
        SHORT_VIDEO(5_000L, 30L),
    }

    fun target(origin: Long, duration: Long, heldMs: Long, forward: Boolean, profile: Profile = Profile.MOVIE): Long {
        val end = duration.coerceAtLeast(0)
        val start = origin.coerceIn(0, end)
        val elapsed = heldMs.coerceAtLeast(0)
        val speed = profile.holdSpeed
        val distance = when {
            elapsed <= HOLD_DELAY_MS -> profile.tapMs
            elapsed >= CRUISE_AFTER_MS -> elapsed.coerceAtMost(Long.MAX_VALUE / speed) * speed
            else -> {
                val rampMs = CRUISE_AFTER_MS - HOLD_DELAY_MS
                val progress = (elapsed - HOLD_DELAY_MS).toDouble() / rampMs
                val cruiseDistance = CRUISE_AFTER_MS * speed
                // Ease out of the tap position and reach the old distance and speed at 400 ms.
                profile.tapMs + (progress * progress * ((3 - 2 * progress) * (cruiseDistance - profile.tapMs) +
                    (progress - 1) * rampMs * speed)).toLong()
            }
        }
        // Bound the distance before adding, so even extreme timestamps cannot overflow.
        return if (forward) start + minOf(distance, end - start) else start - minOf(distance, start)
    }
}

/** Some remotes emit a burst of brief down/up pairs in place of a held key. */
internal class SeekKeyHold(val key: Int, val deviceId: Int, val startedAt: Long) {
    private var lastDownAt = startedAt
    var releasedAt: Long? = null
        private set
    var pulses = 1
        private set
    // The phone allows a longer grace period before its first repeat for menu navigation.
    val repeatGapMs: Long get() = if (pulses == 1) 200L else 125L

    fun matches(key: Int, deviceId: Int): Boolean = this.key == key && this.deviceId == deviceId

    fun continueBurst(key: Int, deviceId: Int, at: Long): Boolean {
        val up = releasedAt ?: return false
        if (!matches(key, deviceId) || at - up !in 0..repeatGapMs) return false
        lastDownAt = at
        releasedAt = null
        pulses++
        return true
    }

    fun release(at: Long): Boolean {
        releasedAt = at
        return pulses > 1 || at - lastDownAt in 0..PULSE_MS
    }

    fun elapsedAt(now: Long): Long = (minOf(releasedAt ?: now, now) - startedAt).coerceAtLeast(0)

    companion object {
        private const val PULSE_MS = 45L
    }
}
