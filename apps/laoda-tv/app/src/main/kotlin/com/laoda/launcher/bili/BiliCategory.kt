package com.laoda.launcher.bili

import org.json.JSONArray
import org.json.JSONObject

/** PGC season types used by the provider for ranks, conditions, catalogs and search. */
enum class BiliCategory(val title: String, val seasonType: String) {
    MOVIES("电影", "2"), SERIES("电视剧", "5"), DOCUMENTARIES("纪录片", "3"), VARIETY("综艺", "7");

    fun catalogParams(page: Int, filters: Map<String, String>): Map<String, String> =
        filters + mapOf("season_type" to seasonType, "st" to seasonType, "type" to "1",
            "page" to page.toString(), "pagesize" to "24", "sort" to "0",
            "order" to (filters["order"] ?: "2"))

    fun searchPage(data: JSONObject, page: Int): BiliPage {
        val result = data.optJSONArray("result") ?: JSONArray()
        val matching = JSONArray()
        for (i in 0 until result.length()) result.getJSONObject(i).let {
            if (it.optInt("season_type", it.optInt("media_type")) == seasonType.toInt()) matching.put(it)
        }
        // The search endpoint paginates all film/TV categories together; totals are not category totals.
        return BiliPage(BiliJson.movies(matching), page < data.optInt("numPages"),
            data.optInt("numResults"), data.optInt("pagesize", 20).coerceAtLeast(1))
    }
}
