package com.laoda.launcher.playback

import com.laoda.launcher.bili.BiliVideo

/** Two owned entries only. Promotion preserves a pending resolve and already buffered samples. */
internal class ShortVideoPreloadWindow<T>(private val create: (BiliVideo) -> T, private val dispose: (T) -> Unit) {
    class Entry<T>(val video: BiliVideo, val value: T)
    var current: Entry<T>? = null
        private set
    var next: Entry<T>? = null
        private set
    fun select(video: BiliVideo): T {
        val selected = current?.takeIf { same(it.video, video) }
            ?: next?.takeIf { same(it.video, video) } ?: Entry(video, create(video))
        val obsolete = listOfNotNull(current, next).filter { it !== selected }
        current = selected; next = null
        obsolete.forEach { dispose(it.value) }
        return selected.value
    }
    fun offer(video: BiliVideo?): T? {
        val target = video?.takeUnless { current?.let { entry -> same(entry.video, it) } == true }
        if (target != null && next?.let { same(it.video, target) } == true) return next?.value
        val obsolete = next; next = null
        obsolete?.let { dispose(it.value) }
        next = target?.let { Entry(it, create(it)) }
        return next?.value
    }
    fun contains(value: T) = current?.value === value || next?.value === value
    fun clearNext() { val obsolete = next; next = null; obsolete?.let { dispose(it.value) } }
    fun close() {
        val obsolete = listOfNotNull(current, next)
        current = null; next = null
        obsolete.forEach { dispose(it.value) }
    }
    private fun same(a: BiliVideo, b: BiliVideo) = a.aid == b.aid && a.cid == b.cid
}
