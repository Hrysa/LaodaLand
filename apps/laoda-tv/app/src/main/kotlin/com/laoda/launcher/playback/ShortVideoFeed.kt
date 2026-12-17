package com.laoda.launcher.playback

import android.os.Handler
import android.os.Looper
import com.laoda.launcher.bili.BiliClient
import com.laoda.launcher.bili.BiliFailure
import com.laoda.launcher.bili.BiliVideo
import java.util.concurrent.Executors

/** Main-thread navigation; one background pager fetches the next batch before it is needed. */
class ShortVideoFeed(private val onVideo: (BiliVideo) -> Unit, private val onError: (String) -> Unit,
    private val onUpcoming: (BiliVideo?) -> Unit) {
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor { task -> Thread({
        android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND); task.run()
    }, "Launcher-Video-Feed") }
    private val api = BiliClient()
    private val queue = ShortVideoQueue()
    private var page = 0
    private var loading = false
    private var closed = false
    private var hasNext = true
    private var pendingNext = false

    fun start(selected: BiliVideo? = null) {
        if (selected != null) queue.append(listOf(selected))
        next()
    }
    fun next() {
        val video = queue.next()
        if (video != null) { pendingNext = false; onVideo(video); prefetch() }
        else if (hasNext) { pendingNext = true; loadMore() }
        else onError("暂时没有更多视频，按上键回看")
    }
    fun previous() {
        if (queue.current == null) return
        pendingNext = false
        queue.previous()?.let(onVideo)
        onUpcoming(queue.upcoming)
    }
    fun retry() {
        if (pendingNext || queue.current == null) {
            if (!hasNext && queue.current == null) { page = 0; hasNext = true }
            pendingNext = true; loadMore()
        } else { queue.current?.let(onVideo); onUpcoming(queue.upcoming) }
    }
    private fun prefetch() {
        onUpcoming(queue.upcoming)
        if (queue.remaining <= 4 && hasNext) loadMore()
    }
    private fun loadMore() {
        if (loading || closed || !hasNext) return
        loading = true
        val target = page + 1
        worker.execute {
            try {
                // Public popular videos are available without personalized-recommendation credentials.
                val result = api.popularVideos(target)
                main.post {
                    if (closed) return@post
                    loading = false; page = target; hasNext = result.hasNext
                    queue.append(result.videos)
                    if (!pendingNext) onUpcoming(queue.upcoming)
                    if (pendingNext) {
                        val video = queue.next()
                        if (video != null) { pendingNext = false; onVideo(video); prefetch() }
                        else if (hasNext && result.videos.isNotEmpty()) loadMore()
                        else { pendingNext = false; onError("暂时没有可播放的视频，按确认键重试") }
                    }
                }
            } catch (error: Exception) { main.post {
                if (closed) return@post
                loading = false
                if (pendingNext) onError((error as? BiliFailure)?.userMessage ?: "视频加载失败，按确认键重试或按下键继续")
            } }
        }
    }
    fun close() { closed = true; api.cancel(); worker.shutdownNow(); main.removeCallbacksAndMessages(null) }
}
