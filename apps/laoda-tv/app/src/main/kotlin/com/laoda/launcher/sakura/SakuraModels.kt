package com.laoda.launcher.sakura

import com.laoda.launcher.playback.PlaybackLine
import org.jsoup.Jsoup
import org.json.JSONObject
import java.net.URI

class SakuraFailure(val userMessage: String) : Exception(userMessage)
data class SakuraShow(val id: String, val title: String, val cover: String, val update: String)
data class SakuraPage(val shows: List<SakuraShow>, val hasNext: Boolean)
data class SakuraEpisode(val id: String, val title: String)
data class SakuraDetail(val title: String, val episodes: List<SakuraEpisode>)
// Media addresses deliberately have no generated toString().
class SakuraStream(val id: String, val label: String, val url: String)

object SakuraHtml {
    const val ORIGIN = "https://yhdm.one/"
    private val showPath = Regex("/vod/(\\d+)\\.html")
    private val latestPath = Regex("/vod-play/(\\d+)/[A-Za-z0-9_-]{1,48}\\.html")
    fun page(html: String, page: Int): SakuraPage {
        val doc = Jsoup.parse(html, ORIGIN)
        val shows = doc.select("a[href]").mapNotNull { link ->
            val id = (showPath.matchEntire(link.attr("href")) ?: latestPath.matchEntire(link.attr("href")))?.groupValues?.get(1)
                ?: return@mapNotNull null
            val box = link.closest("li") ?: return@mapNotNull null
            val image = box.selectFirst("img")
            val title = link.attr("title").ifBlank { link.selectFirst(".name")?.text().orEmpty() }
                .ifBlank { image?.attr("alt").orEmpty() }.ifBlank { link.text() }
            if (title.isBlank()) return@mapNotNull null
            val cover = image?.let { it.absUrl("data-original").ifEmpty { it.absUrl("src") } }.orEmpty()
                .ifBlank { "${ORIGIN}cover2/$id.jpg" }
            SakuraShow(id, title, cover, box.selectFirst(".ep-tip, .ep_name")?.text().orEmpty())
        }.distinctBy { it.id }.take(48)
        val hasNext = doc.select("a[href]").any { link ->
            Regex("(?:[?&])page=(\\d+)").find(link.attr("href"))?.groupValues?.get(1)?.toIntOrNull()?.let { it > page } == true
        }
        return SakuraPage(shows, hasNext)
    }
    fun detail(html: String, show: String): SakuraDetail {
        require(show.matches(Regex("\\d+")))
        val doc = Jsoup.parse(html, ORIGIN)
        val path = Regex("/vod-play/$show/([A-Za-z0-9_-]{1,48})\\.html")
        val episodes = doc.select(".ep-panel a[href]").mapNotNull { link ->
            val id = path.matchEntire(link.attr("href"))?.groupValues?.get(1) ?: return@mapNotNull null
            SakuraEpisode(id, link.attr("title").ifBlank { link.text() }.ifBlank { id })
        }.distinctBy { it.id }
        return SakuraDetail(doc.selectFirst("h1")?.text().orEmpty(), episodes)
    }
    fun streams(data: JSONObject): List<SakuraStream> {
        val plays = data.optJSONArray("video_plays") ?: return emptyList()
        val seen = mutableMapOf<String, Int>()
        return (0 until plays.length()).mapNotNull { index ->
            val item = plays.optJSONObject(index) ?: return@mapNotNull null
            val url = item.optString("play_data")
            val uri = runCatching { URI(url) }.getOrNull() ?: return@mapNotNull null
            if (uri.scheme != "https" || uri.host.isNullOrBlank() || uri.rawUserInfo != null || !uri.path.endsWith(".m3u8")) return@mapNotNull null
            val source = item.optString("src_site").take(32)
            val name = when (source) { "ikzy" -> "爱坤"; "mdzy" -> "魔都"; "lzzy" -> "量子"; "ffzy" -> "非凡"; "wjzy2" -> "无尽"; else -> "线路 ${index + 1}" }
            val key = source.lowercase().replace(Regex("[^a-z0-9_-]"), "").ifBlank { "source" }
            val count = seen.getOrDefault(key, 0); seen[key] = count + 1
            SakuraStream("$key-$count", name, url)
        }
    }
    fun lines(streams: List<SakuraStream>, failures: Map<String, String>) = streams.map {
        PlaybackLine(it.id, it.label, !failures.containsKey(it.id), failures[it.id].orEmpty())
    }
}
