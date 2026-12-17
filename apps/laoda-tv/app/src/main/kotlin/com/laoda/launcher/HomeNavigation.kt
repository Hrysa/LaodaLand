package com.laoda.launcher

/** A Home intent temporarily pauses even an already visible Activity, so onPause is not an exit. */
class HomeNavigation {
    private var away = true
    val isDesktopForeground: Boolean get() = !away
    fun leftDesktop() { away = true }
    fun resumed(): Boolean {
        val returning = away
        away = false
        return returning
    }
    fun resetOnHome(): Boolean = !away
}
