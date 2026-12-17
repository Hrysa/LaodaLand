package com.laoda.launcher.playback

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class PlaybackHistoryTest {
    private val bili = PlaybackRequest("bilibili", "bili-123", "840282", "创：战纪 · 原版", collectionId = "48774")
    private val cloud = PlaybackRequest("quark", "local-account-a", "file_123", "电影.mkv", "/电影/电影.mkv", "stable-user")
    private fun add(data: JSONObject, request: PlaybackRequest, position: Long = 42_000, duration: Long = 7_200_000,
        stamp: Long = 1, played: Boolean = true, preview: Boolean = false) = PlaybackHistory.update(data, request, position, duration, stamp, played, preview)

    @Test fun biliRoundTripRetainsOriginalEpisodeSeasonAndProgress() {
        val encoded = add(JSONObject(), bili)
        val restored = PlaybackHistory.records(JSONObject(encoded.toString())).single()
        assertEquals(bili, restored.request); assertEquals(42_000L, restored.resumePosition); assertEquals(7_200_000L, restored.duration)
        val origin = encoded.getJSONObject(PlaybackHistory.key(bili)).getJSONObject("origin")
        assertEquals(setOf("provider", "account", "id", "title", "path", "accountIdentity", "collection"), origin.keys().asSequence().toSet())
        assertFalse(encoded.toString().contains("playurl")); assertFalse(encoded.toString().contains("Cookie"))
    }
    @Test fun cloudRoundTripKeepsFileIdPathAndStableAccountIdentity() {
        val record = PlaybackHistory.records(JSONObject(add(JSONObject(), cloud).toString())).single()
        assertEquals("file_123", record.request.fileId); assertEquals("/电影/电影.mkv", record.request.originPath)
        assertEquals("stable-user", record.request.accountIdentity)
        assertTrue(record.request.validOrigin())
    }
    @Test fun updatedPositionAndRenamedFileMergeRatherThanDuplicate() {
        val data = add(JSONObject(), cloud)
        add(data, cloud.copy(title = "新片名.mkv", originPath = "/新目录/新片名.mkv"), 100_000, stamp = 2)
        val rows = PlaybackHistory.records(data)
        assertEquals(1, rows.size); assertEquals(100_000L, rows.single().resumePosition)
        assertEquals("新片名.mkv", rows.single().request.title)
    }
    @Test fun readdingTheSameCloudAccountKeepsSourceIdentityAndResumePosition() {
        val addedAgain = cloud.copy(accountId = "new-local-account")
        val data = add(JSONObject(), cloud)
        assertEquals(42_000L, PlaybackHistory.resume(data, addedAgain))
        assertTrue(PlaybackHistory.sameSource(cloud, addedAgain))
        add(data, addedAgain, 80_000, stamp = 2)
        assertEquals(1, data.length()); assertEquals("new-local-account", PlaybackHistory.records(data).single().request.accountId)
    }
    @Test fun legacyAnonymousProgressIsReadableButIsNotInventedIntoHistory() {
        val data = JSONObject().put(PlaybackHistory.legacyKey(cloud), JSONObject().put("position", 90_000).put("updated", 1))
        assertEquals(90_000L, PlaybackHistory.resume(data, cloud)); assertTrue(PlaybackHistory.records(data).isEmpty())
        add(data, cloud, 95_000, stamp = 2)
        assertFalse(data.has(PlaybackHistory.legacyKey(cloud))); assertEquals(1, PlaybackHistory.records(data).size)
        assertEquals(95_000L, PlaybackHistory.resume(data, cloud))
    }
    @Test fun failedOrUnrenderedOpenDoesNotCreateAHistoryEntry() {
        val data = add(JSONObject(), bili, played = false)
        assertTrue(PlaybackHistory.records(data).isEmpty()); assertEquals(42_000L, PlaybackHistory.resume(data, bili))
        add(data, bili, stamp = 2)
        add(data, bili.copy(title = "暂未播放的新标题"), position = 50_000, stamp = 3, played = false)
        val record = PlaybackHistory.records(data).single()
        assertEquals(2L, record.updated); assertEquals(bili.title, record.request.title); assertEquals(42_000L, record.position)
    }
    @Test fun providerAndAccountIsolationArePreserved() {
        val data = add(JSONObject(), cloud)
        val other = cloud.copy(accountId = "other-account", accountIdentity = "other-user")
        add(data, other, stamp = 2); add(data, bili, stamp = 3)
        assertEquals(3, PlaybackHistory.records(data).size)
        assertFalse(PlaybackHistory.sameSource(cloud, other))
        assertFalse(PlaybackHistory.sameSource(cloud, cloud.copy(accountIdentity = "contradicting-user")))
        assertFalse(PlaybackHistory.sameSource(cloud, bili))
    }
    @Test fun completedFilmResumesFromStartButShortClipsAreNotCompletedAtFirstFrame() {
        val data = add(JSONObject(), bili, 7_199_000)
        val record = PlaybackHistory.records(data).single()
        assertTrue(record.completed); assertEquals(0L, record.resumePosition); assertEquals(0L, PlaybackHistory.resume(data, bili))
        val short = PlaybackHistory.records(add(JSONObject(), cloud, 0, 10_000)).single()
        assertFalse(short.completed)
        val trial = PlaybackHistory.records(add(JSONObject(), bili, 59_900, 60_000, preview = true)).single()
        assertTrue(trial.preview); assertTrue(trial.completed)
    }
    @Test fun historyIsNewestFirstAndBoundedToTwoHundredSources() {
        val data = JSONObject()
        for (i in 0..204) add(data, cloud.copy(fileId = "file_$i"), stamp = i.toLong())
        val records = PlaybackHistory.records(data)
        assertEquals(200, records.size); assertEquals(200, data.length())
        assertEquals("file_204", records.first().request.fileId); assertEquals("file_5", records.last().request.fileId)
    }
    @Test fun temporarySourceRefreshDoesNotEraseKnownMovieDuration() {
        val data = add(JSONObject(), bili)
        add(data, bili, position = 55_000, duration = -9223372036854775807L, stamp = 2)
        val record = PlaybackHistory.records(data).single()
        assertEquals(7_200_000L, record.duration); assertEquals(55_000L, record.resumePosition)
    }
    @Test fun signedMediaAddressesCannotBeUsedAsOriginalIdsOrPaths() {
        for (request in listOf(cloud.copy(fileId = "https://cdn.test/video.mp4?sign=secret"),
            cloud.copy(originPath = "https://cdn.test/transcode.m3u8"), bili.copy(fileId = "https://bili.test/video"),
            cloud.copy(provider = "unknown"))) {
            assertFalse(request.validOrigin()); assertTrue(runCatching { add(JSONObject(), request) }.isFailure)
        }
        val valid = add(JSONObject(), bili)
        valid.put("bad", JSONObject().put("origin", JSONObject().put("provider", "quark").put("account", "a").put("id", "https://cdn.test/expired")))
        assertEquals(1, PlaybackHistory.records(valid).size)
    }
}
