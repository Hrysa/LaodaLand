package com.laoda.launcher.bili

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.os.Handler
import android.os.Looper
import android.util.LruCache
import android.widget.ImageView
import com.laoda.launcher.network.NetworkCleanup
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Call
import okhttp3.CacheControl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import java.lang.ref.WeakReference
import java.io.File
import java.util.Collections
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

class BiliImages(context: Context, private val source: Source = Source.BILIBILI) {
    enum class Source(val directory: String, val referer: String) {
        BILIBILI("movie-covers", BiliClient.REFERER), SAKURA("sakura-covers", "https://yhdm.one/");
        fun accepts(host: String) = if (this == SAKURA) host == "yhdm.one" else host == "hdslb.com" || host.endsWith(".hdslb.com")
    }
    private val cacheDirectory = File(context.applicationContext.cacheDir, source.directory)
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newFixedThreadPool(2) { task -> Thread({
        android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND); task.run()
    }, "Launcher-Bili-Images") }
    // Client, TLS and disk journal initialization happen on an image worker, never on UI creation.
    private val http by lazy { sharedClient(cacheDirectory, source) }
    private val calls = Collections.synchronizedSet(mutableSetOf<Call>())
    private val cache = object : LruCache<String, Bitmap>(8 * 1024 * 1024) { override fun sizeOf(key: String, value: Bitmap) = value.allocationByteCount }
    @Volatile private var closed = false
    fun load(target: ImageView, address: String) {
        val safe = if (address.startsWith("//")) "https:$address" else address.replaceFirst("http://", "https://")
        val url = safe.toHttpUrlOrNull() ?: return
        if (!url.isHttps || !source.accepts(url.host)) return
        target.tag = safe
        cache.get(safe)?.let { target.setImageBitmap(it); return }
        val ref = WeakReference(target)
        worker.execute {
            if (closed || ref.get()?.tag != safe) return@execute
            try {
                val bitmap = cache.get(safe) ?: run {
                    val request = Request.Builder().url(url).header("Referer", source.referer).build()
                    val bytes = try { download(request) } catch (_: java.io.IOException) { null }
                        ?: download(request.newBuilder().cacheControl(CacheControl.FORCE_CACHE).build()) ?: return@run null
                    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
                    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return@run null
                    val options = BitmapFactory.Options().apply {
                        inPreferredConfig = Bitmap.Config.RGB_565
                        inSampleSize = 1
                        while (bounds.outWidth / inSampleSize > 640 || bounds.outHeight / inSampleSize > 640) inSampleSize *= 2
                    }
                    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options)
                }
                if (bitmap != null && !closed) { cache.put(safe, bitmap); main.post { if (!closed) ref.get()?.takeIf { it.tag == safe }?.setImageBitmap(bitmap) } }
            } catch (_: Exception) { /* The card title remains visible if artwork fails. */ }
        }
    }
    private fun download(request: Request): ByteArray? {
        if (closed) return null
        val call = http.newCall(request); calls.add(call)
        try {
            if (closed) { call.cancel(); return null }
            return call.execute().use { response ->
                if (!response.isSuccessful) null else response.body?.byteStream()?.use { it.readBytesLimited(4 * 1024 * 1024) }
            }
        } finally { calls.remove(call) }
    }
    fun close() {
        closed = true; worker.shutdownNow(); main.removeCallbacksAndMessages(null); cache.evictAll()
        val pending = synchronized(calls) { calls.toList() }
        NetworkCleanup.execute { pending.forEach { it.cancel() } }
    }
    companion object {
        private val shared = mutableMapOf<Source, OkHttpClient>()
        // A single owner per cache directory avoids competing DiskLruCache journals on Activity recreation.
        @Synchronized private fun sharedClient(directory: File, source: Source): OkHttpClient {
            shared[source]?.let { return it }
            val posters = PosterCache(directory)
            return OkHttpClient.Builder().cache(posters.disk).connectTimeout(6, TimeUnit.SECONDS)
                .readTimeout(10, TimeUnit.SECONDS).callTimeout(15, TimeUnit.SECONDS)
                .followSslRedirects(false).addNetworkInterceptor { chain ->
                    val url = chain.request().url
                    if (!url.isHttps || !source.accepts(url.host)) throw java.io.IOException("Image host refused")
                    chain.proceed(chain.request())
                }.addNetworkInterceptor(posters.policy).build().also { shared[source] = it }
        }
    }
}
