package com.laoda.launcher.bili

import org.json.JSONArray
import org.json.JSONObject

class BiliFailure(val userMessage: String, val code: Int = 0) : Exception(userMessage)
// Session credentials deliberately have no generated toString().
class BiliAccount(val uid: Long, val name: String, val vip: Boolean, val cookies: JSONArray)
data class BiliMovie(val id: Long, val title: String, val cover: String, val horizontal: String,
    val subtitle: String, val badge: String, val score: String, val rank: Int = 0)
data class BiliPage(val movies: List<BiliMovie>, val hasNext: Boolean, val total: Int, val pageSize: Int = 24)
data class BiliOption(val value: String, val name: String)
data class BiliFilter(val field: String, val name: String, val options: List<BiliOption>)
data class BiliEpisode(val id: Long, val title: String, val badge: String)
data class BiliDetail(val title: String, val description: String, val episodes: List<BiliEpisode>)
class BiliQr(val url: String, val key: String)
class BiliPoll(val state: Int, val refreshToken: String = "")

object BiliJson {
    fun data(root: JSONObject): JSONObject {
        val code = root.optInt("code", -1)
        if (code != 0) throw BiliFailure(when (code) {
            -101 -> "B 站登录已失效，请重新扫码登录"
            -10403, 10015002, 10015003 -> "当前账号没有这部影片的播放权限，请在 B 站确认大会员或购买状态"
            -352, -412 -> "B 站暂时限制了请求，请稍后重试"
            else -> "B 站请求未完成（$code）：" + root.optString("message", "请稍后重试").take(100)
        }, code)
        return root.optJSONObject("data") ?: root.optJSONObject("result") ?: JSONObject()
    }
    fun movies(array: JSONArray?): List<BiliMovie> = (0 until (array?.length() ?: 0)).mapNotNull { index ->
        val o = array!!.getJSONObject(index)
        val id = o.optLong("season_id")
        if (id <= 0) null else BiliMovie(id, o.optString("title").replace(Regex("<[^>]+>"), ""), o.optString("cover"),
            o.optString("ss_horizontal_cover").ifEmpty { o.optJSONObject("first_ep")?.optString("cover").orEmpty() }
                .ifEmpty { o.optJSONObject("new_ep")?.optString("cover").orEmpty() },
            o.optString("subTitle").ifEmpty { o.optString("index_show") }.ifEmpty { o.optString("desc") },
            o.optString("badge").ifEmpty { o.optJSONObject("badge_info")?.optString("text").orEmpty() }
                .ifEmpty { o.optJSONArray("badges")?.optJSONObject(0)?.optString("text").orEmpty() },
            o.optString("score").ifEmpty { o.optString("rating") }.ifEmpty { o.optJSONObject("media_score")?.optString("score").orEmpty() }, o.optInt("rank"))
    }
    fun filters(data: JSONObject): List<BiliFilter> {
        val filters = data.optJSONArray("filter") ?: JSONArray()
        val result = (0 until filters.length()).mapNotNull { i ->
            val f = filters.getJSONObject(i); val values = f.optJSONArray("values") ?: JSONArray()
            val options = (0 until values.length()).map { j -> values.getJSONObject(j).let { BiliOption(it.getString("keyword"), it.getString("name")) } }
            if (options.isEmpty()) null else BiliFilter(f.getString("field"), f.getString("name"), options)
        }.toMutableList()
        val order = data.optJSONArray("order") ?: JSONArray()
        val sorts = (0 until order.length()).map { i -> order.getJSONObject(i).let { BiliOption(it.getString("field"), it.getString("name")) } }
        if (sorts.isNotEmpty()) result.add(0, BiliFilter("order", "排序", sorts))
        return result
    }
}
