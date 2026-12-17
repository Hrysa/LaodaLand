package com.laoda.launcher.bili

import com.laoda.launcher.playback.QualitySelection
import com.laoda.launcher.playback.SeekBehavior
import okhttp3.Cookie
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayInputStream
import javax.xml.parsers.DocumentBuilderFactory

class BiliContractTest {
    private fun stream(id: Int, video: Boolean = true, codec: String = if (video) "avc1.640028" else "mp4a.40.2") = JSONObject()
        .put("id", id).put("codecs", codec).put("width", if (id == 64) 1280 else 1920).put("height", if (id == 64) 544 else 816)
        .put("bandwidth", if (video) 2_000_000 else 192_000).put("base_url", "http://cdn.bilivideo.com/$id.m4s?x=1&y=2")
        .put("segment_base", JSONObject().put("index_range", "1000-2000").put("initialization", "0-999"))
    private fun dash() = JSONObject().put("is_preview", 0).put("dash", JSONObject().put("duration", 7200)
        .put("video", JSONArray().put(stream(80)).put(stream(64))).put("audio", JSONArray().put(stream(30280, false))))
        .put("support_formats", JSONArray().put(JSONObject().put("quality", 120).put("new_description", "4K"))
            .put(JSONObject().put("quality", 80).put("new_description", "1080P 高清")))

    @Test fun acceptsBothResponseEnvelopes() {
        assertEquals(1, BiliJson.data(JSONObject("{\"code\":0,\"data\":{\"n\":1}}")).getInt("n"))
        assertEquals(2, BiliJson.data(JSONObject("{\"code\":0,\"result\":{\"n\":2}}")).getInt("n"))
    }
    @Test fun explainsLoginAndRateLimitFailures() {
        for (code in listOf(-101, -352, -412, -10403)) {
            val error = runCatching { BiliJson.data(JSONObject().put("code", code)) }.exceptionOrNull() as BiliFailure
            assertEquals(code, error.code); assertTrue(error.userMessage.isNotBlank())
        }
    }
    @Test fun parsesCatalogRankAndSearchWithoutMarkup() {
        val list = BiliJson.movies(JSONArray().put(JSONObject().put("season_id", 10).put("title", "<em>电影</em>")
            .put("rank", 3).put("new_ep", JSONObject().put("cover", "https://i0.hdslb.com/x.jpg"))))
        assertEquals("电影", list.single().title); assertEquals(3, list.single().rank)
        assertTrue(list.single().horizontal.endsWith("x.jpg"))
        assertTrue(BiliJson.movies(JSONArray().put(JSONObject().put("season_id", 0))).isEmpty())
    }
    @Test fun retainsServerFilterValuesIncludingCommaAndDateRange() {
        val filters = BiliJson.filters(JSONObject("""{"filter":[{"field":"area","name":"地区","values":[{"keyword":"6,7","name":"中国港台"}]},{"field":"release_date","name":"年份","values":[{"keyword":"[2026-01-01 00:00:00,2027-01-01 00:00:00)","name":"2026"}]}],"order":[{"field":"4","name":"最高评分"}]}"""))
        assertEquals("order", filters.first().field)
        assertEquals("6,7", filters[1].options.single().value)
        assertTrue(filters[2].options.single().value.endsWith(")"))
    }
    @Test fun loginCookiesReachOnlyMatchingBilibiliDomains() {
        val jar = BiliCookies(); val passport = "https://passport.bilibili.com/".toHttpUrl()
        jar.saveFromResponse(passport, listOf(Cookie.Builder().name("SESSDATA").value("test-session").domain("bilibili.com").path("/").secure().build()))
        assertEquals(1, jar.loadForRequest("https://api.bilibili.com/pgc/".toHttpUrl()).size)
        for (address in listOf("https://bilibili.com.attacker.test/", "https://cdn.bilivideo.com/", "https://i0.hdslb.com/", "http://api.bilibili.com/")) assertTrue(jar.loadForRequest(address.toHttpUrl()).isEmpty())
        val restored = BiliCookies(jar.snapshot())
        assertEquals("test-session", restored.loadForRequest("https://api.bilibili.com/".toHttpUrl()).single().value)
    }
    @Test fun cookieHostPathAndExpiryArePreserved() {
        val jar = BiliCookies(); val url = "https://passport.bilibili.com/login/".toHttpUrl()
        jar.saveFromResponse(url, listOf(Cookie.Builder().name("host").value("v").hostOnlyDomain("passport.bilibili.com").path("/login").build()))
        assertTrue(jar.loadForRequest("https://api.bilibili.com/login/".toHttpUrl()).isEmpty())
        assertTrue(jar.loadForRequest("https://passport.bilibili.com/logins/".toHttpUrl()).isEmpty())
        assertEquals(1, jar.loadForRequest(url).size)
        jar.saveFromResponse(url, listOf(Cookie.Builder().name("host").value("deleted").hostOnlyDomain("passport.bilibili.com").path("/login").expiresAt(1).build()))
        assertTrue(jar.loadForRequest(url).isEmpty())
    }
    @Test fun rejectsPoisonedCookieDomain() {
        val jar = BiliCookies(JSONArray().put(JSONObject().put("name", "SESSDATA").put("value", "v").put("domain", "attacker.test").put("path", "/").put("expires", Long.MAX_VALUE)))
        assertTrue(jar.snapshot().length() == 0)
    }
    @Test fun producesTwoTrackSeekableDashAndEscapesSignedQuery() {
        val source = BiliStreams.parse(dash(), "auto")
        assertEquals("80", source.quality!!.id); assertEquals(2_192_000L, source.quality.bitrate)
        assertTrue(source.dashManifest!!.contains("x=1&amp;y=2"))
        val doc = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(ByteArrayInputStream(source.dashManifest.toByteArray()))
        assertEquals(2, doc.getElementsByTagName("AdaptationSet").length)
        assertEquals(2, doc.getElementsByTagName("SegmentBase").length)
        assertEquals("PT7200.000S", doc.documentElement.getAttribute("mediaPresentationDuration"))
        assertTrue(source.url.startsWith("https://"))
    }
    @Test fun selectionFallsBackToActualAvailableTier() {
        val source = BiliStreams.parse(dash(), "120")
        assertEquals("80", source.quality!!.id)
        assertFalse(source.qualities.first { it.id == "120" }.available)
        assertEquals("64", BiliStreams.parse(dash(), "80", setOf("80")).quality!!.id)
        assertEquals("64", QualitySelection.lower(source.qualities, source.quality, emptySet())!!.id)
    }
    @Test fun prefersAvcToAv1AndRetainsWidevineInitialization() {
        val data = dash()
        val videos = data.getJSONObject("dash").getJSONArray("video")
        videos.put(stream(80, codec = "av01.0.08M.08"))
        videos.getJSONObject(0).put("widevine_pssh", "AAAAcHNzaA==")
        val source = BiliStreams.parse(data, "auto")
        assertTrue(source.dashManifest!!.contains("avc1.640028"))
        assertFalse(source.dashManifest.contains("av01"))
        assertTrue(source.dashManifest.contains("edef8ba9-79d6-4ace-a3c8-27dcd51d21ed"))
        assertTrue(source.dashManifest.contains("AAAAcHNzaA=="))
    }
    @Test fun rejectsMissingAudioRatherThanSilentlyPlayingMute() {
        val data = dash(); data.getJSONObject("dash").put("audio", JSONArray())
        assertTrue(runCatching { BiliStreams.parse(data, "auto") }.exceptionOrNull() is BiliFailure)
    }
    @Test fun preservesAllProgressiveSegmentsAndPreviewStatus() {
        val data = JSONObject().put("is_preview", 1).put("durl", JSONArray()
            .put(JSONObject().put("url", "http://cdn.bilivideo.com/a.mp4").put("length", 60_000))
            .put(JSONObject().put("url", "https://cdn.bilivideo.com/b.mp4").put("length", 30_000)))
        val source = BiliStreams.parse(data, "auto")
        assertTrue(source.preview); assertEquals(2, source.segments.size); assertEquals(90_000L, source.segments.sumOf { it.second })
        assertTrue(source.label.contains("试看")); assertTrue(source.url.startsWith("https://"))
    }
    @Test fun refusesMissingStreamAndUnsafeUrl() {
        assertTrue(runCatching { BiliStreams.parse(JSONObject(), "auto") }.exceptionOrNull() is BiliFailure)
        for (url in listOf("file:///etc/passwd", "https://user:password@cdn.test/a", "javascript:test")) assertTrue(runCatching { BiliStreams.https(url) }.isFailure)
    }
    @Test fun shortPressSeeksFifteenSecondsInEitherDirection() {
        assertEquals(75_000L, SeekBehavior.target(60_000, 7_200_000, 0, true))
        assertEquals(45_000L, SeekBehavior.target(60_000, 7_200_000, SeekBehavior.HOLD_DELAY_MS - 1, false))
    }
    @Test fun openingStepsAreProgressiveAndLongHoldKeepsTheOriginalSpeed() {
        val origin = 1_800_000L
        val targets = (SeekBehavior.HOLD_DELAY_MS..400L step SeekBehavior.PREVIEW_INTERVAL_MS).map {
            SeekBehavior.target(origin, 7_200_000, it, true)
        }
        assertEquals(origin + 15_000L, targets.first())
        assertTrue(targets.zipWithNext().all { (before, after) -> after - before in 1L..50_000L })
        assertEquals(origin + 240_000L, SeekBehavior.target(origin, 7_200_000, 400, true))
        assertEquals(15_000L, SeekBehavior.target(origin, 7_200_000, 425, true) - targets.last())
        assertEquals(origin + 600_000L, SeekBehavior.target(origin, 7_200_000, 1_000, true))
        assertEquals(origin - 600_000L, SeekBehavior.target(origin, 7_200_000, 1_000, false))
        assertEquals(origin + 1_200_000L, SeekBehavior.target(origin, 7_200_000, 2_000, true))
    }
    @Test fun shortVideosSeekWithinTheCurrentClip() {
        val profile = SeekBehavior.Profile.SHORT_VIDEO
        assertEquals(25_000L, SeekBehavior.target(20_000, 95_000, 100, true, profile))
        assertEquals(50_000L, SeekBehavior.target(20_000, 95_000, 1_000, true, profile))
        assertEquals(0L, SeekBehavior.target(20_000, 95_000, 1_000, false, profile))
        assertEquals(95_000L, SeekBehavior.target(90_000, 95_000, 1_000, true, profile))
    }
    @Test fun seekTargetsStayInsideMovieBoundsAndNeverOverflow() {
        assertEquals(0L, SeekBehavior.target(10_000, 120_000, 0, false))
        assertEquals(120_000L, SeekBehavior.target(115_000, 120_000, 0, true))
        assertEquals(120_000L, SeekBehavior.target(60_000, 120_000, Long.MAX_VALUE, true))
        assertEquals(0L, SeekBehavior.target(60_000, 120_000, Long.MAX_VALUE, false))
        assertEquals(0L, SeekBehavior.target(0, -1, 1_000, true))
    }
}
