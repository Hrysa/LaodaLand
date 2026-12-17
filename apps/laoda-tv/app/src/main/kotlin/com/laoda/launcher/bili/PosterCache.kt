package com.laoda.launcher.bili

import okhttp3.Cache
import okhttp3.Interceptor
import java.io.File

/** Public artwork is fresh for at least a week; OkHttp bounds and atomically journals disk entries. */
class PosterCache(directory: File) : java.io.Closeable {
    val disk = Cache(directory, 64L * 1024 * 1024)
    val policy = Interceptor { chain ->
        val response = chain.proceed(chain.request())
        if (response.isSuccessful) response.newBuilder().removeHeader("Pragma")
            .header("Cache-Control", "public, max-age=${maxOf(604800, response.cacheControl.maxAgeSeconds)}").build() else response
    }
    override fun close() { disk.close() }
}
