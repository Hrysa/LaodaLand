package com.laoda.launcher.playback

import com.laoda.launcher.bili.BiliVideo
import org.junit.Assert.*
import org.junit.Test

class ShortVideoPreloadWindowTest {
    private fun video(id: Int) = BiliVideo(id.toLong(), id * 10L, "视频 $id")
    private class Preparation { var canceled = false }
    private fun window() = ShortVideoPreloadWindow({ _: BiliVideo -> Preparation() }, { it.canceled = true })

    @Test fun selectingNextPromotesItsPendingPreparationWithoutCancelingOrDuplicatingIt() {
        val window = window()
        val first = window.select(video(1))
        val next = window.offer(video(2))!!
        assertSame(next, window.offer(video(2).copy(title = "更新标题")))
        assertSame(next, window.select(video(2)))
        assertTrue(first.canceled)
        assertFalse(next.canceled)
        assertSame(next, window.current!!.value)
        assertNull(window.next)
    }

    @Test fun rapidChangesDiscardObsoleteWorkAndRejectItsLateResult() {
        val window = window()
        val first = window.select(video(1))
        val staleNext = window.offer(video(2))!!
        val third = window.select(video(3))
        assertTrue(first.canceled); assertTrue(staleNext.canceled)
        assertFalse(window.contains(staleNext))
        assertTrue(window.contains(third))
        val fourth = window.offer(video(4))!!
        window.offer(video(5))
        assertTrue(fourth.canceled)
        assertFalse(third.canceled)
        assertEquals(video(5), window.next!!.video)
    }

    @Test fun backgroundDropsPrefetchButRetainsTheCurrentPlaybackPreparation() {
        val window = window()
        val current = window.select(video(1))
        val next = window.offer(video(2))!!
        window.clearNext()
        assertFalse(current.canceled); assertTrue(next.canceled)
        assertTrue(window.contains(current)); assertFalse(window.contains(next))
        assertNotSame(next, window.offer(video(2)))
        window.close()
        assertTrue(current.canceled); assertNull(window.current); assertNull(window.next)
    }

    @Test fun currentItemIsNeverAlsoPreparedAsTheNextItem() {
        val window = window()
        val current = window.select(video(1))
        assertNull(window.offer(video(1)))
        assertSame(current, window.select(video(1)))
        assertFalse(current.canceled)
        window.offer(video(2))
        window.offer(null)
        assertNull(window.next)
        assertFalse(current.canceled)
    }
}
