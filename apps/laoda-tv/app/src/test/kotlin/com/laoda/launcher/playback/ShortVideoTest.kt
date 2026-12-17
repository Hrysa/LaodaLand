package com.laoda.launcher.playback

import com.laoda.launcher.bili.BiliVideo
import com.laoda.launcher.bili.BiliVideos
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class ShortVideoTest {
    private fun video(id: Int) = BiliVideo(id.toLong(), id * 10L, "视频 $id")

    @Test fun listExcludesPgcMissingIdsAndDuplicateArchives() {
        val items = JSONArray()
            .put(JSONObject().put("aid", 1).put("cid", 10).put("title", "视频"))
            .put(JSONObject().put("aid", 1).put("cid", 10))
            .put(JSONObject().put("aid", 2).put("cid", 20).put("season_type", 2))
            .put(JSONObject().put("aid", 3).put("cid", 30).put("is_ogv", true))
            .put(JSONObject().put("aid", 4))
        val result = BiliVideos.page(JSONObject().put("list", items).put("no_more", false))
        assertEquals(listOf(BiliVideo(1, 10, "视频")), result.videos)
        assertTrue(result.hasNext)
        assertFalse(BiliVideos.page(JSONObject().put("list", items).put("no_more", true)).hasNext)
    }

    @Test fun upAndDownNavigateExistingVideosWithoutWrappingOrDroppingCurrentAtTheEnd() {
        val queue = ShortVideoQueue()
        queue.append(listOf(video(1), video(2), video(3)))
        assertNull(queue.current)
        assertEquals(video(1), queue.next())
        assertNull(queue.previous())
        assertEquals(video(1), queue.current)
        assertEquals(video(2), queue.next())
        assertEquals(video(1), queue.previous())
        queue.next(); queue.next()
        assertNull(queue.next())
        assertEquals(video(3), queue.current)
        queue.append(listOf(video(3), video(4)))
        assertEquals(video(4), queue.next())
    }

    @Test fun aNewBatchKeepsCurrentAndTwentyPreviousReferences() {
        val queue = ShortVideoQueue()
        queue.append((1..40).map(::video))
        repeat(35) { queue.next() }
        queue.append((35..50).map(::video))
        assertEquals(video(35), queue.current)
        assertEquals(15, queue.remaining)
        repeat(20) { assertNotNull(queue.previous()) }
        assertEquals(video(15), queue.current)
        assertNull(queue.previous())
    }

    @Test fun lookingAheadDoesNotAdvanceAndTracksBackNavigationAndNewPages() {
        val queue = ShortVideoQueue()
        queue.append(listOf(video(1), video(2)))
        queue.next()
        repeat(3) { assertEquals(video(2), queue.upcoming) }
        assertEquals(video(1), queue.current)
        queue.next(); assertNull(queue.upcoming)
        queue.append(listOf(video(3)))
        assertEquals(video(3), queue.upcoming)
        queue.previous()
        assertEquals(video(2), queue.upcoming)
    }

    @Test fun shortVideosNeverEnterProgressOrHistoryEvenIfAWriteIsRequested() {
        val request = video(1).request()
        assertTrue(request.validOrigin()); assertFalse(request.storesProgress)
        val normal = PlaybackRequest("bilibili", "bili-1", "123", "电影")
        val data = PlaybackHistory.update(JSONObject(), normal, 1000, 100_000, 1, true)
        val original = data.toString()
        for (recordHistory in listOf(true, false)) {
            PlaybackHistory.update(data, request, 20_000, 60_000, 2, recordHistory)
            assertEquals(original, data.toString())
        }
        assertEquals(0L, PlaybackHistory.resume(JSONObject().put(PlaybackHistory.key(request), JSONObject().put("position", 2000)), request))
        assertTrue(runCatching { PlaybackHistory.source(request) }.isFailure)
        assertEquals(listOf(normal), PlaybackHistory.records(data).map { it.request })
    }

    @Test fun videoOriginsRequireBothArchiveAndContentIds() {
        val request = video(1).request()
        for (bad in listOf(request.copy(fileId = ""), request.copy(collectionId = ""),
            request.copy(collectionId = "https://cdn.test/video"), request.copy(fileId = "-10"))) assertFalse(bad.validOrigin())
    }
}
