package com.laoda.launcher.bili

import android.net.Uri
import androidx.media3.common.C
import androidx.media3.datasource.DataSpec
import androidx.media3.exoplayer.drm.DefaultDrmSessionManager
import androidx.media3.exoplayer.drm.ExoMediaDrm
import androidx.media3.exoplayer.drm.FrameworkMediaDrm
import androidx.media3.exoplayer.drm.MediaDrmCallback
import androidx.media3.exoplayer.drm.MediaDrmCallbackException
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.MediaType.Companion.toMediaType
import org.json.JSONObject
import java.net.URI
import java.util.UUID
import java.util.concurrent.TimeUnit

/** Same certificate, license endpoint and JSON provisioning as the working legacy PGC adapter. */
object BiliDrmHttp {
    private const val CERTIFICATE = "https://bvc-drm.bilivideo.com/cer/bilibili_certificate.bin"
    const val LICENSE = "https://bvc-drm.bilivideo.com/bili_widevine"
    private val http = OkHttpClient.Builder().connectTimeout(15, TimeUnit.SECONDS).readTimeout(15, TimeUnit.SECONDS)
        .callTimeout(30, TimeUnit.SECONDS).followRedirects(false).build()
    private var cachedCertificate: ByteArray? = null
    @Synchronized fun certificate(): ByteArray {
        cachedCertificate?.let { return it }
        return exchange(CERTIFICATE, null, "application/octet-stream").also { cachedCertificate = it }
    }
    fun exchange(url: String, data: ByteArray?, type: String): ByteArray {
        val uri = URI(url)
        require(uri.scheme == "https" && uri.host != null && uri.rawUserInfo == null)
        val request = Request.Builder().url(url).header("User-Agent", BiliClient.USER_AGENT)
            .header("Origin", "https://www.bilibili.com").header("Referer", BiliClient.REFERER)
        if (data != null) request.post(data.toRequestBody(type.toMediaType()))
        http.newCall(request.build()).execute().use { response ->
            if (!response.isSuccessful) throw java.io.IOException("DRM HTTP ${response.code}")
            return response.body?.byteStream()?.use { it.readBytesLimited(1024 * 1024) } ?: throw java.io.IOException("Empty DRM response")
        }
    }
}

@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
object BiliDrm {
    fun manager(certificate: ByteArray): DefaultDrmSessionManager = DefaultDrmSessionManager.Builder()
        .setUuidAndExoMediaDrmProvider(C.WIDEVINE_UUID) { uuid ->
            val drm = FrameworkMediaDrm.newInstance(uuid)
            try { drm.setPropertyByteArray("serviceCertificate", certificate); drm }
            catch (error: Exception) { drm.release(); throw error }
        }.setMultiSession(true).build(object : MediaDrmCallback {
            override fun executeProvisionRequest(uuid: UUID, request: ExoMediaDrm.ProvisionRequest): MediaDrmCallback.Response {
                val body = JSONObject().put("signedRequest", String(request.data, Charsets.UTF_8)).toString().toByteArray(Charsets.UTF_8)
                return post(request.defaultUrl, body, "application/json; charset=utf-8")
            }
            override fun executeKeyRequest(uuid: UUID, request: ExoMediaDrm.KeyRequest): MediaDrmCallback.Response =
                post(BiliDrmHttp.LICENSE, request.data, "application/octet-stream")
            private fun post(url: String, data: ByteArray, type: String): MediaDrmCallback.Response {
                try { return MediaDrmCallback.Response(BiliDrmHttp.exchange(url, data, type)) }
                catch (error: Exception) {
                    val uri = Uri.parse(url)
                    throw MediaDrmCallbackException(DataSpec(uri), uri, emptyMap(), 0L, error)
                }
            }
        })
}
