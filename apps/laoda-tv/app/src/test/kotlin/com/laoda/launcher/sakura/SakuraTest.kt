package com.laoda.launcher.sakura

import com.laoda.launcher.playback.PlaybackHistory
import com.laoda.launcher.playback.PlaybackRequest
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class SakuraTest {
    @Test fun latestUpdateRowsWithOnlyEpisodeLinksProduceShowsAndCoverReferences() {
        val page = SakuraHtml.page("""<ul class="latest-ul"><li><a class="names" href="/vod-play/123/qiang_xian_ban.html"><span class="name">动漫名称</span><span class="ep_name">抢先版</span></a></li></ul>""", 1)
        assertEquals("动漫名称", page.shows.single().title)
        assertEquals("123", page.shows.single().id)
        assertEquals("抢先版", page.shows.single().update)
        assertEquals("https://yhdm.one/cover2/123.jpg", page.shows.single().cover)
    }
    @Test fun catalogExtractsCardsWithoutExecutingScriptsOrAcceptingExternalShowLinks() {
        val page = SakuraHtml.page("""<ul><li><a href="/vod-play/123/ep1.html"><img src="/cover2/123.jpg" alt="动漫 &amp; 名称"></a><a href="/vod/123.html">动漫</a><span class="ep-tip">更新第1集</span></li><li><a href="https://other.test/vod/999.html">外链</a></li></ul><a href="/list/?country=jp&amp;page=2">下一页</a><script>location='https://ads.test';</script>""", 1)
        assertEquals("123", page.shows.single().id)
        assertEquals("动漫 & 名称", page.shows.single().title)
        assertEquals("https://yhdm.one/cover2/123.jpg", page.shows.single().cover)
        assertTrue(page.hasNext)
    }
    @Test fun episodeReferencesRemainInTheOriginalShow() {
        val detail = SakuraHtml.detail("""<h1>动漫</h1><div class="ep-panel"><a href="/vod-play/123/ep2.html">第2集</a><a href="/vod-play/123/ep1.html">第1集</a><a href="/vod-play/456/ep1.html">其他节目</a><a href="/vod-play/123/ep1.html">重复</a></div>""", "123")
        assertEquals("动漫", detail.title)
        assertEquals(listOf("ep2", "ep1"), detail.episodes.map { it.id })
    }
    @Test fun onlyDirectHttpsHlsStreamsAreAcceptedAndProviderIdsSurviveReordering() {
        val first = JSONObject("""{"video_plays":[{"play_data":"https://cdn.test/v/index.m3u8","src_site":"ikzy"},{"play_data":"https://cdn.test/w/index.m3u8?token=test","src_site":"mdzy"},{"play_data":"javascript:test","src_site":"ads"},{"play_data":"http://cdn.test/index.m3u8","src_site":"http"},{"play_data":"https://user:password@cdn.test/index.m3u8","src_site":"bad"}]}""")
        val streams = SakuraHtml.streams(first)
        assertEquals(listOf("ikzy-0", "mdzy-0"), streams.map { it.id })
        val reordered = JSONObject("""{"video_plays":[{"play_data":"https://cdn.test/w/index.m3u8","src_site":"mdzy"},{"play_data":"https://cdn.test/v/index.m3u8","src_site":"ikzy"}]}""")
        assertEquals(setOf("ikzy-0", "mdzy-0"), SakuraHtml.streams(reordered).map { it.id }.toSet())
        val lines = SakuraHtml.lines(streams, mapOf("ikzy-0" to "HTTP 404"))
        assertFalse(lines.first().available); assertEquals("HTTP 404", lines.first().restriction)
        assertTrue(lines.last().available)
    }
    @Test fun historySeparatesTheSameEpisodeNameAcrossDifferentShowsAndStoresNoMediaUrl() {
        val first = PlaybackRequest("sakura", "sakura-public", "ep1", "动漫1", collectionId = "123")
        val second = first.copy(title = "动漫2", collectionId = "456")
        val data = PlaybackHistory.update(JSONObject(), first, 1000, 100_000, 1, true)
        PlaybackHistory.update(data, second, 2000, 100_000, 2, true)
        assertTrue(first.validOrigin()); assertTrue(first.storesProgress)
        assertFalse(PlaybackHistory.sameSource(first, second))
        assertEquals(2, PlaybackHistory.records(data).size)
        assertEquals(1000L, PlaybackHistory.resume(data, first)); assertEquals(2000L, PlaybackHistory.resume(data, second))
        assertFalse(data.toString().contains("https://"))
    }
    @Test fun invalidOriginalReferencesAndImageHostConfusionAreRejected() {
        val origin = PlaybackRequest("sakura", "sakura-public", "ep1", "动漫", collectionId = "123")
        for (bad in listOf(origin.copy(fileId = "../ep1"), origin.copy(collectionId = ""), origin.copy(fileId = "https://cdn.test/x.m3u8"))) assertFalse(bad.validOrigin())
        assertTrue(com.laoda.launcher.bili.BiliImages.Source.SAKURA.accepts("yhdm.one"))
        assertFalse(com.laoda.launcher.bili.BiliImages.Source.SAKURA.accepts("yhdm.one.attacker.test"))
        assertFalse(com.laoda.launcher.bili.BiliImages.Source.BILIBILI.accepts("yhdm.one"))
    }
}
