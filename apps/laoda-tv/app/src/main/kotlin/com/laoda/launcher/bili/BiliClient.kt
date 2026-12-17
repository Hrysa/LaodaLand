package com.laoda.launcher.bili

import com.laoda.launcher.network.NetworkCleanup
import okhttp3.Cookie
import okhttp3.CookieJar
import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.TimeUnit

/** Credentials are sent only to matching bilibili.com cookie domains, never to image/media CDNs. */
class BiliCookies(saved: JSONArray = JSONArray()) : CookieJar {
    private val cookies = mutableListOf<Cookie>()
    init { for (i in 0 until saved.length()) {
        val o = saved.getJSONObject(i)
        val domain = o.optString("domain")
        if (!allowed(domain)) continue
        runCatching {
            Cookie.Builder().name(o.getString("name")).value(o.getString("value")).path(o.getString("path"))
                .expiresAt(o.getLong("expires")).apply {
                    if (o.optBoolean("hostOnly")) hostOnlyDomain(domain) else domain(domain)
                    if (o.optBoolean("secure")) secure()
                }.build()
        }.getOrNull()?.let { cookies += it }
    } }
    @Synchronized override fun loadForRequest(url: HttpUrl): List<Cookie> {
        cookies.removeAll { it.expiresAt <= System.currentTimeMillis() }
        return if (url.isHttps && allowed(url.host)) cookies.filter { it.matches(url) } else emptyList()
    }
    @Synchronized override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) {
        if (!url.isHttps || !allowed(url.host)) return
        for (cookie in cookies) {
            if (!allowed(cookie.domain) || (url.host != cookie.domain && !url.host.endsWith(".${cookie.domain}"))) continue
            this.cookies.removeAll { it.name == cookie.name && it.domain == cookie.domain && it.path == cookie.path }
            if (cookie.expiresAt > System.currentTimeMillis()) this.cookies += cookie
        }
    }
    @Synchronized fun snapshot() = JSONArray().also { a -> cookies.forEach { c -> a.put(JSONObject()
        .put("name", c.name).put("value", c.value).put("domain", c.domain).put("path", c.path)
        .put("expires", c.expiresAt).put("secure", c.secure).put("hostOnly", c.hostOnly)) } }
    companion object { fun allowed(host: String) = host == "bilibili.com" || host.endsWith(".bilibili.com") }
}

class BiliClient(val cookies: BiliCookies = BiliCookies()) {
    private val http = OkHttpClient.Builder().cookieJar(cookies).connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(20, TimeUnit.SECONDS).callTimeout(30, TimeUnit.SECONDS)
        .followSslRedirects(false).addNetworkInterceptor { chain ->
            if (!chain.request().url.isHttps) throw java.io.IOException("HTTPS required")
            chain.proceed(chain.request())
        }.build()
    fun get(path: String, params: Map<String, String> = emptyMap(), passport: Boolean = false): JSONObject {
        val url = (if (passport) PASSPORT else API).toHttpUrl().newBuilder().addPathSegments(path)
        params.forEach { (key, value) -> url.addQueryParameter(key, value) }
        val request = Request.Builder().url(url.build()).header("User-Agent", USER_AGENT)
            .header("Referer", REFERER).header("Origin", "https://www.bilibili.com").build()
        http.newCall(request).execute().use { response ->
            if (!response.isSuccessful) throw BiliFailure("B 站连接失败（HTTP ${response.code}），请稍后重试")
            val body = response.body ?: throw java.io.IOException("Empty response")
            val bytes = body.byteStream().use { it.readBytesLimited(4 * 1024 * 1024) }
            return BiliJson.data(JSONObject(String(bytes, Charsets.UTF_8)))
        }
    }
    @Synchronized private fun ensureVisitor() {
        val url = API.toHttpUrl()
        if (cookies.loadForRequest(url).any { it.name == "buvid3" }) return
        val visitor = get("x/frontend/finger/spi")
        val expires = System.currentTimeMillis() + TimeUnit.DAYS.toMillis(365)
        val values = listOf("buvid3" to visitor.optString("b_3"), "buvid4" to visitor.optString("b_4"))
            .filter { it.second.isNotBlank() }.map { (name, value) ->
                Cookie.Builder().name(name).value(value).domain("bilibili.com").path("/").secure().expiresAt(expires).build()
            }
        cookies.saveFromResponse(url, values)
    }
    fun qr(): BiliQr {
        ensureVisitor()
        return get("x/passport-login/web/qrcode/generate", passport = true).let {
        val url = it.getString("url")
        require(url.toHttpUrl().let { u -> u.isHttps && BiliCookies.allowed(u.host) })
        BiliQr(url, it.getString("qrcode_key"))
        }
    }
    fun poll(key: String) = get("x/passport-login/web/qrcode/poll", mapOf("qrcode_key" to key), true).let {
        BiliPoll(it.optInt("code", -1))
    }
    fun account(): BiliAccount {
        val o = get("x/web-interface/nav")
        if (!o.optBoolean("isLogin") || o.optLong("mid") <= 0) throw BiliFailure("未能确认 B 站账号，请重新扫码", -101)
        return BiliAccount(o.getLong("mid"), o.optString("uname", "B 站用户"),
            o.optInt("vipStatus") == 1 || o.optJSONObject("vip")?.optInt("status") == 1, cookies.snapshot())
    }
    fun hot(category: BiliCategory = BiliCategory.MOVIES): List<BiliMovie> = BiliJson.movies(get("pgc/season/rank/web/list", mapOf("season_type" to category.seasonType, "day" to "3")).optJSONArray("list"))
    fun popularVideos(page: Int): BiliVideoPage = BiliVideos.page(get("x/web-interface/popular",
        mapOf("pn" to page.toString(), "ps" to "20")))
    fun filters(category: BiliCategory = BiliCategory.MOVIES) = BiliJson.filters(get("pgc/season/index/condition", mapOf("season_type" to category.seasonType, "type" to "1")))
    fun search(keyword: String, page: Int, category: BiliCategory = BiliCategory.MOVIES): BiliPage {
        ensureVisitor()
        val o = get("x/web-interface/search/type", mapOf("search_type" to "media_ft", "keyword" to keyword, "page" to page.toString()))
        return category.searchPage(o, page)
    }
    fun catalog(page: Int, filters: Map<String, String>, category: BiliCategory = BiliCategory.MOVIES): BiliPage {
        val o = get("pgc/season/index/result", category.catalogParams(page, filters))
        return BiliPage(BiliJson.movies(o.optJSONArray("list")), o.optInt("has_next") != 0, o.optInt("total"))
    }
    fun detail(id: Long): BiliDetail {
        val o = get("pgc/view/web/season", mapOf("season_id" to id.toString()))
        val episodes = o.optJSONArray("episodes") ?: JSONArray()
        return BiliDetail(o.optString("title"), o.optString("evaluate"), (0 until episodes.length()).mapNotNull { i ->
            val e = episodes.getJSONObject(i); if (e.optLong("id") <= 0) null else
                BiliEpisode(e.getLong("id"), e.optString("show_title").ifEmpty { e.optString("long_title").ifEmpty { "正片 ${e.optString("title")}" } }, e.optString("badge"))
        })
    }
    fun cancel() { NetworkCleanup.execute { http.dispatcher.cancelAll(); http.connectionPool.evictAll(); http.dispatcher.executorService.shutdown() } }
    companion object {
        const val API = "https://api.bilibili.com/"
        const val PASSPORT = "https://passport.bilibili.com/"
        const val REFERER = "https://www.bilibili.com/"
        const val USER_AGENT = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    }
}

internal fun java.io.InputStream.readBytesLimited(limit: Int): ByteArray {
    val out = java.io.ByteArrayOutputStream(); val buffer = ByteArray(8192)
    while (true) { val n = read(buffer); if (n < 0) break
        if (out.size() + n > limit) throw java.io.IOException("Response too large")
        out.write(buffer, 0, n)
    }
    return out.toByteArray()
}
