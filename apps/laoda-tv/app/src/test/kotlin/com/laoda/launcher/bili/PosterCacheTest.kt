package com.laoda.launcher.bili

import com.sun.net.httpserver.HttpServer
import okhttp3.OkHttpClient
import okhttp3.Request
import org.junit.Assert.*
import org.junit.Test
import java.net.InetSocketAddress
import java.nio.file.Files
import java.util.concurrent.atomic.AtomicInteger

class PosterCacheTest {
    @Test fun savedCoverSurvivesClientRecreationAndWorksWithoutNetwork() {
        val directory = Files.createTempDirectory("poster-persistence").toFile()
        val requests = AtomicInteger()
        val server = server(200, requests)
        val url = "http://127.0.0.1:${server.address.port}/cover"
        try {
            PosterCache(directory).use { posters ->
                val http = client(posters)
                try { http.newCall(Request.Builder().url(url).build()).execute().use {
                    assertEquals("cover-bytes", it.body!!.string()); assertNull(it.cacheResponse)
                } } finally { http.connectionPool.evictAll() }
            }
            server.stop(0)
            PosterCache(directory).use { posters ->
                val http = client(posters)
                try { http.newCall(Request.Builder().url(url).build()).execute().use {
                    assertEquals("cover-bytes", it.body!!.string()); assertNotNull(it.cacheResponse); assertNull(it.networkResponse)
                } } finally { http.connectionPool.evictAll() }
            }
            assertEquals(1, requests.get())
        } finally { server.stop(0); directory.deleteRecursively() }
    }
    @Test fun failedDownloadsAreNotSavedAsCovers() {
        val directory = Files.createTempDirectory("poster-errors").toFile()
        val requests = AtomicInteger()
        val server = server(503, requests)
        try {
            PosterCache(directory).use { posters ->
                val http = client(posters)
                try { repeat(2) { http.newCall(Request.Builder().url("http://127.0.0.1:${server.address.port}/cover").build()).execute().use {
                    assertEquals(503, it.code); it.body!!.string(); assertNull(it.cacheResponse)
                } } } finally { http.connectionPool.evictAll() }
            }
            assertEquals(2, requests.get())
        } finally { server.stop(0); directory.deleteRecursively() }
    }
    private fun client(posters: PosterCache) = OkHttpClient.Builder().cache(posters.disk).addNetworkInterceptor(posters.policy).build()
    private fun server(status: Int, requests: AtomicInteger) = HttpServer.create(InetSocketAddress("127.0.0.1", 0), 0).apply {
        createContext("/cover") { exchange ->
            requests.incrementAndGet()
            val bytes = "cover-bytes".toByteArray()
            exchange.responseHeaders.add("Cache-Control", "no-store")
            exchange.sendResponseHeaders(status, bytes.size.toLong())
            exchange.responseBody.use { it.write(bytes) }; exchange.close()
        }
        start()
    }
}
