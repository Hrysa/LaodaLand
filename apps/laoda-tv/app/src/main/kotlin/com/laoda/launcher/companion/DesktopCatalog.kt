package com.laoda.launcher.companion

import android.content.Context
import android.content.Intent
import android.os.SystemClock
import com.laoda.launcher.bili.BiliAccountStore
import com.laoda.launcher.bili.BiliCategory
import com.laoda.launcher.bili.BiliClient
import com.laoda.launcher.bili.BiliCookies
import com.laoda.launcher.bili.BiliMovie
import com.laoda.launcher.bili.BiliVideo
import com.laoda.launcher.cloud.CloudAccountStore
import com.laoda.launcher.cloud.QuarkClient
import com.laoda.launcher.cloud.QuarkCookies
import com.laoda.launcher.playback.PlaybackActivity
import com.laoda.launcher.playback.PlaybackRequest
import com.laoda.launcher.sakura.SakuraClient
import org.json.JSONArray
import org.json.JSONObject
import java.net.URI
import java.util.UUID

/** Browses using the same providers and TV accounts as the desktop. Only display metadata leaves the TV. */
internal class DesktopCatalog(private val context: Context, private val launch: (Intent) -> Unit) {
    private val cloud = CloudAccountStore(context)
    private val actions = LinkedHashMap<String, Ticket>()

    fun request(input: JSONObject): JSONObject {
        val tab = input.optString("tab")
        val category = categories[tab]
        return when (input.optString("op")) {
            "catalog" -> browse(tab, category, input)
            "filters" -> filters(tab, category)
            "hot" -> if (category == null) page(emptyList()) else bili { page(it.hot(category).take(20).map(::movie)) }
            "details" -> details(action(input))
            "play" -> play(action(input))
            else -> throw CompanionFailure("此版本不支持该操作")
        }
    }

    private fun browse(tab: String, category: BiliCategory?, input: JSONObject): JSONObject {
        val number = input.optInt("page", 1).takeIf { it in 1..1_000 } ?: throw CompanionFailure("页码无效")
        val query = input.optString("query").trim().take(100)
        val rawFilters = input.optJSONObject("filters") ?: JSONObject()
        val filters = rawFilters.keys().asSequence().take(20).filter { it.matches(filterField) }.mapNotNull { field ->
            rawFilters.optString(field).takeIf { it.length in 1..60 }?.let { field to it }
        }.toMap()
        return when {
            category != null -> bili { client ->
                val result = if (query.isBlank()) client.catalog(number, filters, category) else client.search(query, number, category)
                page(result.movies.map(::movie), result.hasNext)
            }
            tab == "sakura" -> sakura { client ->
                val region = rawFilters.optString("country").takeIf { it in countries } ?: "latest"
                val result = client.page(region, number, query)
                page(result.shows.map { row(Sakura(it.id), it.title, it.update, it.cover) }, result.hasNext)
            }
            tab == "videos" -> bili { client ->
                val result = client.popularVideos(number)
                page(result.videos.map { row(Short(it), it.title, image = it.cover) }, result.hasNext)
            }
            tab == "cloud" -> cloudPage(input.optString("folder"), number)
            else -> throw CompanionFailure("栏目无效")
        }
    }

    private fun filters(tab: String, category: BiliCategory?): JSONObject {
        val values = when {
            category != null -> bili { client -> client.filters(category).map { filter ->
                filter(filter.field, filter.name, filter.options.associate { it.value to it.name })
            } }
            tab == "sakura" -> listOf(filter("country", "地区", countries))
            else -> emptyList()
        }
        return JSONObject().put("filters", JSONArray(values))
    }

    private fun filter(id: String, title: String, options: Map<String, String>) = JSONObject()
        .put("id", id).put("title", title).put("options", JSONArray(options.map { (id, title) ->
            JSONObject().put("id", id).put("title", title)
        }))

    private fun cloudPage(folder: String, number: Int): JSONObject {
        if (folder.isEmpty()) return page(cloud.load().map { row(Folder(it.id, "0", it.name), it.name, "夸克网盘") })
        val ref = lookup(folder) as? Folder ?: throw CompanionFailure("目录已失效，请重新打开")
        val account = cloud.load().firstOrNull { it.id == ref.account } ?: throw CompanionFailure("此网盘账号已移除")
        val api = QuarkClient(QuarkCookies(account.cookies))
        return try {
            val result = api.list(ref.id, number)
            cloud.updateCookies(account.id, api.cookies.snapshot())
            page(result.entries.mapNotNull { entry ->
                when {
                    entry.directory -> row(Folder(account.id, entry.id, "${ref.path} / ${entry.name}".take(4096)), entry.name, "文件夹")
                    entry.video -> row(Playable(PlaybackRequest.quark(account.id, entry, ref.path, account.userId)), entry.name)
                    else -> null
                }
            }, result.hasMore)
        } finally { api.cancel() }
    }

    private fun details(action: Action): JSONObject = when (action) {
        is Movie -> {
            val account = BiliAccountStore(context).load()
            val api = BiliClient(BiliCookies(account?.cookies ?: JSONArray()))
            try {
                val detail = api.detail(action.id)
                page(detail.episodes.map { episode ->
                    row(Playable(PlaybackRequest("bilibili", "bili-${account?.uid ?: 0}", episode.id.toString(),
                        "${detail.title} · ${episode.title}", collectionId = action.id.toString())), episode.title, episode.badge)
                }).put("title", detail.title).put("description", detail.description.take(2048))
            } finally { api.cancel() }
        }
        is Sakura -> sakura { api ->
            val detail = api.detail(action.id)
            page(detail.episodes.map { episode ->
                row(Playable(PlaybackRequest("sakura", "sakura-public", episode.id, "${detail.title} · ${episode.title}",
                    collectionId = action.id)), episode.title)
            }).put("title", detail.title)
        }
        else -> throw CompanionFailure("此项目没有剧集")
    }

    private fun play(action: Action): JSONObject {
        val session = UUID.randomUUID().toString()
        val intent = when (action) {
            is Short -> PlaybackActivity.shortVideoIntent(context, action.video)
            is Playable -> {
                if (!action.request.validOrigin()) throw CompanionFailure("这个视频的播放信息无效")
                action.request.intent(context)
            }
            else -> throw CompanionFailure("请选择要播放的视频")
        }
        launch(intent.putExtra(PlaybackActivity.COMPANION_SESSION, session))
        return JSONObject().put("session", session)
    }

    private fun movie(movie: BiliMovie) = row(Movie(movie.id), movie.title, image = movie.cover)
    private fun row(action: Action, title: String, subtitle: String = "", image: String = ""): JSONObject {
        val kind = when (action) { is Folder -> "folder"; is Movie, is Sakura -> "details"; else -> "play" }
        val id = remember(action)
        return JSONObject().put("id", id).put("kind", kind).put("title", title.take(300)).put("subtitle", subtitle.take(200))
            .put("image", safeImage(image))
    }
    private fun page(rows: List<JSONObject>, more: Boolean = false) = JSONObject().put("items", JSONArray(rows)).put("hasMore", more)
    private fun action(input: JSONObject): Action = lookup(input.optString("id"))
        ?: throw CompanionFailure("此项目已过期，请刷新列表")

    @Synchronized private fun remember(action: Action): String {
        val now = SystemClock.elapsedRealtime()
        while (actions.isNotEmpty() && (actions.size >= 4_096 || actions.values.first().expires <= now)) {
            actions.remove(actions.keys.first())
        }
        val id = UUID.randomUUID().toString()
        actions[id] = Ticket(action, now + 3_600_000)
        return id
    }
    @Synchronized private fun lookup(id: String): Action? = actions[id]?.takeIf { it.expires > SystemClock.elapsedRealtime() }?.action

    private inline fun <T> bili(block: (BiliClient) -> T): T {
        val client = BiliClient()
        return try { block(client) } finally { client.cancel() }
    }
    private inline fun <T> sakura(block: (SakuraClient) -> T): T {
        val client = SakuraClient()
        return try { block(client) } finally { client.cancel() }
    }

    private sealed interface Action
    private data class Movie(val id: Long) : Action
    private data class Sakura(val id: String) : Action
    private data class Folder(val account: String, val id: String, val path: String) : Action
    private data class Short(val video: BiliVideo) : Action
    private data class Playable(val request: PlaybackRequest) : Action
    private data class Ticket(val action: Action, val expires: Long)

    companion object {
        private val categories = mapOf("movies" to BiliCategory.MOVIES, "series" to BiliCategory.SERIES,
            "documentaries" to BiliCategory.DOCUMENTARIES, "variety" to BiliCategory.VARIETY)
        private val countries = linkedMapOf("latest" to "最新更新", "all" to "全部", "jp" to "日本", "cn" to "国产", "us" to "欧美")
        private val filterField = Regex("[a-zA-Z_]{1,32}")

        private fun safeImage(raw: String): String {
            val https = if (raw.startsWith("//")) "https:$raw" else raw.replaceFirst("http://", "https://")
            val uri = runCatching { URI(https) }.getOrNull()
            return https.takeIf { uri?.scheme == "https" && !uri.host.isNullOrBlank() && uri.rawUserInfo == null } ?: ""
        }
    }
}
