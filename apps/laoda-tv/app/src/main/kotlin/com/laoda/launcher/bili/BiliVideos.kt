package com.laoda.launcher.bili

import android.content.Context
import com.laoda.launcher.playback.PlayableSource
import com.laoda.launcher.playback.PlaybackRequest
import com.laoda.launcher.playback.PlaybackResolver
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicBoolean

data class BiliVideo(val aid: Long, val cid: Long, val title: String, val cover: String = "") {
    fun request() = PlaybackRequest("bilibili_video", "bili-feed", cid.toString(), title, collectionId = aid.toString())
}

data class BiliVideoPage(val videos: List<BiliVideo>, val hasNext: Boolean)

object BiliVideos {
    fun page(data: JSONObject): BiliVideoPage {
        val list = data.optJSONArray("list") ?: JSONArray()
        val videos = (0 until list.length()).mapNotNull { index ->
            val item = list.getJSONObject(index)
            val aid = item.optLong("aid"); val cid = item.optLong("cid")
            if (aid <= 0 || cid <= 0 || item.optInt("season_type") > 0 || item.optBoolean("is_ogv")) null
            else BiliVideo(aid, cid, item.optString("title", "B 站视频"), item.optString("pic"))
        }.distinctBy { it.aid to it.cid }
        return BiliVideoPage(videos, !data.optBoolean("no_more") && list.length() > 0)
    }
}

/** Ordinary archives use avid/cid, independently of the PGC ep_id path. */
class BiliVideoPlaybackResolver(context: Context) : PlaybackResolver {
    private val context = context.applicationContext
    private val cancelled = AtomicBoolean()
    @Volatile private var client: BiliClient? = null
    override fun resolve(request: PlaybackRequest, transcoded: Boolean, quality: String, excluded: Set<String>): PlayableSource {
        if (cancelled.get()) throw InterruptedException()
        require(request.provider == "bilibili_video" && request.validOrigin())
        val account = BiliAccountStore(context).load()
        val api = BiliClient(BiliCookies(account?.cookies ?: JSONArray())); client = api
        try {
            if (cancelled.get()) throw InterruptedException()
            val qn = quality.toIntOrNull()?.takeIf { it in 1..127 } ?: 80
            val data = api.get("x/player/playurl", mapOf("avid" to request.collectionId, "cid" to request.fileId,
                "qn" to qn.toString(), "fnval" to "4048", "fnver" to "0", "fourk" to "1"))
            if (cancelled.get()) throw InterruptedException()
            return BiliStreams.parse(data, quality, excluded)
        } finally { api.cancel() }
    }
    override fun cancel() { cancelled.set(true); client?.cancel() }
}
