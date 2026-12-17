package com.laoda.launcher.playback

import com.laoda.launcher.bili.BiliVideo

/** Bounded, process-only references. Neither media URLs nor viewing history are stored. */
class ShortVideoQueue {
    private val items = mutableListOf<BiliVideo>()
    private val seen = linkedSetOf<Pair<Long, Long>>()
    private var index = -1
    val current: BiliVideo? get() = items.getOrNull(index)
    val upcoming: BiliVideo? get() = items.getOrNull(index + 1)
    val remaining: Int get() = (items.lastIndex - index).coerceAtLeast(0)
    fun append(videos: List<BiliVideo>) {
        videos.forEach { video ->
            if (seen.add(video.aid to video.cid)) items += video
        }
        trim()
        while (seen.size > 300) seen.remove(seen.first())
    }
    private fun trim() {
        // Keep the current item, up to 20 previous items, and the prefetched tail.
        val remove = (index - 20).coerceAtLeast(0)
        if (remove > 0) { items.subList(0, remove).clear(); index -= remove }
    }
    fun next(): BiliVideo? = items.getOrNull(index + 1)?.also { index++; trim() }
    fun previous(): BiliVideo? = if (index > 0) items[--index] else null
}
