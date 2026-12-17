package com.laoda.launcher.playback

import androidx.media3.datasource.TransferListener
import androidx.media3.datasource.DataSpec
import androidx.media3.datasource.DataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import com.laoda.launcher.cloud.QuarkClient
import com.laoda.launcher.cloud.QuarkCookies
import okhttp3.Cookie
import okhttp3.CookieJar
import okhttp3.HttpUrl
import okhttp3.OkHttpClient
import java.util.concurrent.TimeUnit

/** CookieJar is consulted again for every redirect/segment: credentials never follow unrelated hosts. */
class PlaybackCookies(private val jar: QuarkCookies) : CookieJar {
    override fun loadForRequest(url: HttpUrl): List<Cookie> {
        if (!url.isHttps) return emptyList()
        return jar.header(url.toUri()).split("; ").mapNotNull { pair ->
            val index = pair.indexOf('='); if (index < 1) return@mapNotNull null
            runCatching { Cookie.Builder().name(pair.substring(0, index)).value(pair.substring(index + 1))
                .hostOnlyDomain(url.host).path("/").secure().build() }.getOrNull()
        }
    }
    override fun saveFromResponse(url: HttpUrl, cookies: List<Cookie>) {
        jar.receive(url.toUri(), mapOf("Set-Cookie" to cookies.map { it.toString() }))
    }
}
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
class PlaybackNetwork(source: PlayableSource) {
    private val bili = source.provider == "bilibili"
    private val sakura = source.provider == "sakura"
    private val client = OkHttpClient.Builder()
        .cookieJar(if (bili || sakura) CookieJar.NO_COOKIES else PlaybackCookies(QuarkCookies(source.cookies)))
        .connectTimeout(8, TimeUnit.SECONDS).readTimeout(15, TimeUnit.SECONDS)
        .followRedirects(true).followSslRedirects(false)
        .addNetworkInterceptor { chain ->
            if (!chain.request().url.isHttps) throw java.io.IOException("HTTPS required")
            chain.proceed(chain.request())
        }.build()
    private val throughput = object : TransferListener {
        private var startedAt = 0L
        private var bytes = 0L
        private var samples = 0
        override fun onTransferInitializing(source: DataSource, dataSpec: DataSpec, isNetwork: Boolean) {}
        override fun onTransferStart(source: DataSource, dataSpec: DataSpec, isNetwork: Boolean) {
            if (startedAt == 0L) startedAt = android.os.SystemClock.elapsedRealtime()
        }
        override fun onBytesTransferred(source: DataSource, dataSpec: DataSpec, isNetwork: Boolean, bytesTransferred: Int) {
            bytes += bytesTransferred
            val elapsed = android.os.SystemClock.elapsedRealtime() - startedAt
            if (elapsed >= 5_000 && samples < 3) {
                android.util.Log.i("LaodaPlayback", "Media throughput_kbps=${bytes * 8 / elapsed} bytes=$bytes")
                startedAt = android.os.SystemClock.elapsedRealtime(); bytes = 0; samples++
            }
        }
        override fun onTransferEnd(source: DataSource, dataSpec: DataSpec, isNetwork: Boolean) {}
    }
    val factory: DataSource.Factory = OkHttpDataSource.Factory(client)
        .setUserAgent(if (bili) com.laoda.launcher.bili.BiliClient.USER_AGENT else if (sakura) "Mozilla/5.0" else QuarkClient.PLAYBACK_USER_AGENT).setTransferListener(throughput)
        .setDefaultRequestProperties(if (bili) mapOf("Referer" to "https://www.bilibili.com/", "Origin" to "https://www.bilibili.com")
            else if (sakura) mapOf("Referer" to "https://yhdm.one/")
            else mapOf("Referer" to "https://pan.quark.cn/", "Origin" to "https://pan.quark.cn"))
    fun close() { com.laoda.launcher.network.NetworkCleanup.execute { client.dispatcher.cancelAll(); client.connectionPool.evictAll(); client.dispatcher.executorService.shutdown() } }
}
