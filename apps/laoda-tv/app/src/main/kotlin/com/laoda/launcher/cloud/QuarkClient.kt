package com.laoda.launcher.cloud

import android.net.Uri
import org.json.JSONObject
import org.json.JSONArray
import com.laoda.launcher.playback.PlayableSource
import com.laoda.launcher.playback.PlaybackQuality
import com.laoda.launcher.playback.QualitySelection
import java.net.URI
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.HttpsURLConnection

class QuarkClient(val cookies: QuarkCookies = QuarkCookies()) {
    private val cancelled = AtomicBoolean(false)
    @Volatile private var connection: HttpsURLConnection? = null
    fun cancel() { cancelled.set(true); val pending = connection; if (pending != null) com.laoda.launcher.network.NetworkCleanup.execute { pending.disconnect() } }
    private fun checkCancelled() { if (cancelled.get() || Thread.currentThread().isInterrupted) throw InterruptedException() }

    private fun get(host: String, path: String, params: Map<String, String>, body: JSONObject? = null, userAgent: String = USER_AGENT): JSONObject {
        checkCancelled()
        require(host in setOf("uop.quark.cn", "pan.quark.cn", "drive-pc.quark.cn", "drive.quark.cn"))
        val builder = Uri.Builder().scheme("https").authority(host).path(path)
        params.forEach { (key, value) -> builder.appendQueryParameter(key, value) }
        val uri = URI(builder.build().toString())
        val conn = uri.toURL().openConnection() as HttpsURLConnection
        connection = conn
        try {
            conn.instanceFollowRedirects = false
            conn.useCaches = false
            conn.setRequestProperty("Cache-Control", "no-cache")
            conn.connectTimeout = 8_000; conn.readTimeout = 12_000
            conn.setRequestProperty("User-Agent", userAgent)
            conn.setRequestProperty("Referer", "https://pan.quark.cn/")
            conn.setRequestProperty("Origin", "https://pan.quark.cn")
            conn.setRequestProperty("Accept", "application/json, text/plain, */*")
            conn.setRequestProperty("Accept-Language", "zh-CN,zh;q=0.9")
            cookies.header(uri).takeIf { it.isNotEmpty() }?.let { conn.setRequestProperty("Cookie", it) }
            if (body != null) {
                conn.requestMethod = "POST"; conn.doOutput = true
                conn.setRequestProperty("Content-Type", "application/json;charset=UTF-8")
                val payload = body.toString().toByteArray(Charsets.UTF_8)
                conn.setFixedLengthStreamingMode(payload.size)
                checkCancelled()
                conn.outputStream.use { it.write(payload) }
            }
            checkCancelled()
            val status = conn.responseCode
            cookies.receive(uri, conn.headerFields)
            if (status == 401) throw CloudFailure("夸克登录已失效，请重新扫码登录", true)
            if (status == 403) throw CloudFailure("夸克拒绝访问，请检查账号或文件权限（HTTP 403）")
            if (status !in 200..299 && !(body != null && status == 400)) throw CloudFailure("夸克服务暂时无法访问（HTTP $status），请稍后重试")
            val bytes = (if (status == 400) conn.errorStream else conn.inputStream).use { stream ->
                val output = java.io.ByteArrayOutputStream()
                val buffer = ByteArray(8192)
                while (true) {
                    checkCancelled()
                    val count = stream.read(buffer); if (count < 0) break
                    if (output.size() + count > 2 * 1024 * 1024) throw CloudFailure("目录响应过大，请重试")
                    output.write(buffer, 0, count)
                }
                output.toByteArray()
            }
            val json = JSONObject(String(bytes, Charsets.UTF_8))
            if (body != null) android.util.Log.i("LaodaPlayback", "Quark API operation=${path.substringAfterLast('/')} http=$status code=${json.optInt("code", -1)}")
            return json
        } finally { conn.disconnect(); connection = null }
    }
    private fun qrParams() = linkedMapOf("client_id" to "532", "v" to "1.2", "request_id" to UUID.randomUUID().toString())
    fun createToken(): String {
        val result = get("uop.quark.cn", "/cas/ajax/getTokenForQrcodeLogin", qrParams())
        val token = result.optJSONObject("data")?.optJSONObject("members")?.optString("token").orEmpty()
        if (result.optInt("status") != 2000000 || token.isEmpty()) throw CloudFailure("无法生成夸克登录二维码，请刷新重试")
        return token
    }
    fun pollTicket(token: String): String? {
        val params = qrParams().apply { put("token", token) }
        val result = get("uop.quark.cn", "/cas/ajax/getServiceTicketByQrcodeToken", params)
        return when (result.optInt("status")) {
            2000000 -> result.optJSONObject("data")?.optJSONObject("members")?.optString("service_ticket")
                ?.takeIf { it.isNotEmpty() } ?: throw CloudFailure("登录确认异常，请刷新二维码")
            50004001 -> null
            50004002, 50004003, 50004004 -> throw CloudFailure("二维码已失效或登录已取消，请刷新二维码")
            else -> throw CloudFailure("夸克登录暂时不可用，请刷新重试")
        }
    }
    fun exchange(ticket: String): CloudAccount {
        val result = get("pan.quark.cn", "/account/info", mapOf("st" to ticket, "lw" to "scan"))
        val data = result.optJSONObject("data") ?: throw CloudFailure("未能获取夸克账号，请重新扫码")
        // account/info often returns a nickname without uid. The authenticated __uid cookie
        // is the account identifier; verify drive access before accepting or storing it.
        list("0", 1)
        val uid = accountIdentity(data, cookies)
        val nickname = data.optString("nickname").ifEmpty { data.optString("nick_name") }.ifEmpty { "夸克网盘" }
        return CloudAccount(UUID.randomUUID().toString(), uid, nickname, cookies.snapshot())
    }
    fun list(folderId: String, page: Int): CloudPage {
        val result = get("drive-pc.quark.cn", "/1/clouddrive/file/sort", mapOf(
            "pr" to "ucpro", "fr" to "pc", "uc_param_str" to "", "pdir_fid" to folderId,
            "_page" to page.toString(), "_size" to "100", "_sort" to "file_type:asc,file_name:asc", "_fetch_total" to "1"))
        val status = result.optInt("status")
        val code = result.optInt("code", -1)
        if (status == 401 || code in setOf(401, 41001, 31001)) throw CloudFailure("夸克登录已失效，请重新扫码登录", true)
        if (code != 0) throw CloudFailure("夸克目录暂时无法读取，请重试（$code）")
        val data = result.optJSONObject("data") ?: throw CloudFailure("夸克返回了无效目录，请重试")
        val list = data.optJSONArray("list") ?: throw CloudFailure("夸克返回了无效目录，请重试")
        val entries = (0 until list.length()).mapNotNull { i ->
            val item = list.getJSONObject(i)
            val id = item.optString("fid"); if (id.isEmpty()) null else
                CloudEntry(id, item.optString("file_name", "未命名"), item.optBoolean("dir", item.optInt("file_type", 1) == 0), item.optLong("size"), item.optInt("category") == 1 || isVideoName(item.optString("file_name")))
        }
        val total = result.optJSONObject("metadata")?.optInt("_total", -1) ?: -1
        return CloudPage(entries, if (total >= 0) page * 100 < total else list.length() == 100)
    }
    fun playback(fileId: String, title: String, transcoded: Boolean, quality: String = "auto", excluded: Set<String> = emptySet()): PlayableSource {
        try { return if (transcoded) streamingSource(fileId, quality, excluded) else originalSource(fileId, title) }
        catch (error: CloudFailure) {
            if (error.needsLogin) throw error
            // Provider permissions/transcoding availability vary by file. Try the other allowed source once.
            if (transcoded && excluded.isNotEmpty()) throw error
            return if (transcoded) originalSource(fileId, title) else streamingSource(fileId, quality, excluded)
        }
    }
    private fun originalSource(fileId: String, title: String): PlayableSource {
        val result = get("drive.quark.cn", "/1/clouddrive/file/download", driveParams(),
            JSONObject().put("fids", JSONArray().put(fileId)), PLAYBACK_USER_AGENT)
        if (result.optInt("status") == 401) throw CloudFailure("夸克登录已失效，请到网盘账号管理重新扫码", true)
        val url = result.optJSONArray("data")?.optJSONObject(0)?.optString("download_url").orEmpty()
        if (result.optInt("code", -1) != 0 || url.isEmpty())
            throw CloudFailure("夸克未提供原画地址，请检查文件和账号权限（${result.optInt("code", -1)}）")
        return PlayableSource(httpsPlaybackUrl(url), originalMime(title), "原画", false, cookies.snapshot())
    }
    private fun driveParams() = mapOf("pr" to "ucpro", "fr" to "pc", "uc_param_str" to "")
    private fun streamingSource(fileId: String, quality: String, excluded: Set<String>): PlayableSource {
        val legacy = get("drive.quark.cn", "/1/clouddrive/file/v2/play", driveParams(),
            JSONObject().put("fid", fileId).put("resolutions", "low,normal,high,super,2k,4k").put("supports", "fmp4"), PLAYBACK_USER_AGENT)
        try { return streamFromResponse(legacy, cookies.snapshot(), quality, excluded) }
        catch (error: CloudFailure) { if (error.needsLogin) throw error }
        val project = get("drive.quark.cn", "/1/clouddrive/file/v2/play/project", driveParams(),
            JSONObject().put("fid", fileId).put("resolutions", "low,normal,high,super,2k,4k")
                .put("supports", "fmp4_av,m3u8"), PLAYBACK_USER_AGENT)
        return streamFromResponse(project, cookies.snapshot(), quality, excluded)
    }
    companion object {
        fun streamFromResponse(result: JSONObject, cookies: JSONArray, requested: String = "auto", excluded: Set<String> = emptySet()): PlayableSource {
            if (result.optInt("status") == 401) throw CloudFailure("夸克登录已失效，请到网盘账号管理重新扫码", true)
            if (result.optInt("code", -1) != 0) throw CloudFailure("夸克暂未提供在线播放地址（${result.optInt("code", -1)}）")
            val videos = result.optJSONObject("data")?.optJSONArray("video_list")
            class Variant(val url: String, val mime: String, val quality: PlaybackQuality)
            val variants = (0 until (videos?.length() ?: 0)).mapNotNull { i ->
                val item = videos!!.getJSONObject(i)
                val info = item.optJSONObject("video_info")
                val id = item.optString("resolution").ifEmpty { info?.optString("resolution").orEmpty() }
                if (id.isBlank()) return@mapNotNull null
                val url = info?.optString("url").orEmpty().takeUnless { it == "null" }.orEmpty()
                val permission = item.optBoolean("accessable", true) && item.optBoolean("accessible", true)
                val available = permission && url.isNotBlank()
                val right = item.optString("member_right") + " " + item.optString("right")
                val restriction = if (available) "" else if (right.contains("vip", true)) "会员专享" else "当前账号不可用或尚未转码"
                val format = info?.optString("format").orEmpty().lowercase(java.util.Locale.ROOT)
                val mime = if (format.contains("m3u8") || format.contains("hls") || Uri.parse(url).path.orEmpty().endsWith(".m3u8", true))
                    "application/x-mpegURL" else "video/mp4"
                val height = info?.optInt("height") ?: 0
                Variant(url, mime, PlaybackQuality(id, QualitySelection.nominalHeight(id, height), info?.optInt("width") ?: 0,
                    height, ((info?.optDouble("bitrate", 0.0) ?: 0.0) * 1000).toLong().coerceAtLeast(0), available, restriction))
            }
            variants.forEach { variant -> android.util.Log.i("LaodaPlayback", "Quark quality id=${variant.quality.id} width=${variant.quality.width} height=${variant.quality.height} bitrate=${variant.quality.bitrate} available=${variant.quality.available}") }
            val all = variants.map { it.quality }.distinctBy { it.id }.sortedByDescending { it.nominalHeight }
            val quality = QualitySelection.choose(all, requested, excluded)
                ?: throw CloudFailure("当前账号没有可用的在线播放档位，请检查会员权限或稍后重试")
            val chosen = variants.first { it.quality.id == quality.id && it.quality.available }
            return PlayableSource(httpsPlaybackUrl(chosen.url), chosen.mime, "在线播放 · ${quality.label}", true, cookies, quality, all, requested)
        }
        fun httpsPlaybackUrl(url: String): String {
            val uri = Uri.parse(url)
            if (uri.scheme !in setOf("http", "https") || uri.host.isNullOrBlank() || uri.userInfo != null)
                throw CloudFailure("夸克返回了无效播放地址，请重试")
            return uri.buildUpon().scheme("https").build().toString()
        }
        fun originalMime(title: String): String? = when (title.substringAfterLast('.', "").lowercase(java.util.Locale.ROOT)) {
            "mp4", "m4v", "mov" -> "video/mp4"
            "mkv" -> "video/x-matroska"
            "webm" -> "video/webm"
            "m3u8" -> "application/x-mpegURL"
            "ts", "mts", "m2ts" -> "video/mp2t"
            "flv" -> "video/x-flv"
            else -> null
        }

        fun accountIdentity(data: JSONObject, jar: QuarkCookies): String {
            val raw = jar.value(URI("https://pan.quark.cn/account/info"), "__uid")
                ?: sequenceOf("uid", "id", "user_id").map { data.optString(it) }
                    .firstOrNull { it.isNotBlank() && it != "null" }
                ?: throw CloudFailure("登录会话未提供账号标识，请重新扫码")
            return java.security.MessageDigest.getInstance("SHA-256")
                .digest(("quark:" + raw).toByteArray(Charsets.UTF_8))
                .joinToString("") { "%02x".format(it.toInt() and 255) }
        }
        const val PLAYBACK_USER_AGENT = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) quark-cloud-drive/2.5.20 Chrome/100.0.4896.160 Electron/18.3.5.4-b478491100 Safari/537.36 Channel/pckk_other_ch"
        const val USER_AGENT = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        fun qrUrl(token: String): String = Uri.parse("https://su.quark.cn/4_eMHBJ").buildUpon()
            .appendQueryParameter("token", token).appendQueryParameter("client_id", "532")
            .appendQueryParameter("ssb", "weblogin").appendQueryParameter("uc_param_str", "")
            .appendQueryParameter("uc_biz_str", "S:custom|OPT:SAREA@0|OPT:IMMERSIVE@1|OPT:BACK_BTN_STYLE@0").build().toString()
    }
}
