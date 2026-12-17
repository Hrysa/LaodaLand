package com.laoda.launcher.bili

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class BiliCategoryTest {
    @Test fun pagingAndFiltersCannotChangeTheSelectedCategory() {
        for (category in BiliCategory.entries) {
            val params = category.catalogParams(3, mapOf("area" to "6,7", "producer_id" to "3",
                "order" to "4", "season_type" to "99", "st" to "99", "page" to "99"))
            assertEquals(category.seasonType, params["season_type"])
            assertEquals(category.seasonType, params["st"])
            assertEquals("3", params["page"])
            assertEquals("24", params["pagesize"])
            assertEquals("6,7", params["area"])
            assertEquals("3", params["producer_id"])
            assertEquals("4", params["order"])
        }
    }

    @Test fun mixedSearchPagesOnlyExposeTheSelectedCategory() {
        val items = JSONArray()
        BiliCategory.entries.forEach { category -> items.put(JSONObject().put("season_id", category.seasonType.toLong())
            .put("season_type", category.seasonType.toInt()).put("title", category.title)) }
        items.put(JSONObject().put("season_id", 99).put("title", "缺失分类"))
        val data = JSONObject().put("result", items).put("numPages", 3).put("numResults", 55).put("pagesize", 20)
        for (category in BiliCategory.entries) {
            val page = category.searchPage(data, 2)
            assertEquals(category.seasonType.toLong(), page.movies.single().id)
            assertEquals(category.title, page.movies.single().title)
            assertTrue(page.hasNext)
            assertFalse(category.searchPage(data, 3).hasNext)
        }
    }

    @Test fun categoryFilteringPreservesNextPageEvenWhenThisPageHasNoMatches() {
        val data = JSONObject().put("result", JSONArray().put(JSONObject().put("season_id", 20).put("media_type", 5)))
            .put("numPages", 2).put("numResults", 21)
        val moviePage = BiliCategory.MOVIES.searchPage(data, 1)
        assertTrue(moviePage.movies.isEmpty())
        assertTrue(moviePage.hasNext)
        assertEquals(20L, BiliCategory.SERIES.searchPage(data, 1).movies.single().id)
    }
}
