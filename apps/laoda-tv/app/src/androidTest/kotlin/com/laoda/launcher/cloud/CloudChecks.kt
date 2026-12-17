package com.laoda.launcher.cloud

import com.laoda.launcher.playback.PlaybackQuality
import com.laoda.launcher.playback.QualitySelection
import com.laoda.launcher.playback.PlaybackQualityStore
import com.laoda.launcher.playback.PlaybackCookies
import com.laoda.launcher.playback.PlaybackProgressStore
import com.laoda.launcher.playback.PlaybackRequest
import okhttp3.HttpUrl.Companion.toHttpUrl
import android.app.Instrumentation
import android.app.Activity
import android.os.Bundle
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.MultiFormatReader
import com.google.zxing.RGBLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeWriter
import org.json.JSONObject
import org.json.JSONArray
import java.io.File
import java.net.URI
import java.security.KeyStore

/** Small native test runner: exercises the device's actual AndroidKeyStore and cookie implementation. */
class CloudChecks : Instrumentation() {
    override fun onCreate(arguments: Bundle?) { super.onCreate(arguments); start() }
    override fun onStart() {
        val result = Bundle()
        var checks = 0
        val name = "cloud-check-${System.nanoTime()}"
        try {
            val uri = URI("https://pan.quark.cn/account/info")
            val jar = QuarkCookies()
            jar.receive(uri, mapOf("Set-Cookie" to listOf(
                "session=secret-sentinel; Domain=.quark.cn; Path=/; Secure; HttpOnly",
                "host=host-only; Path=/account; Secure",
                "bad=bad; Domain=example.com; Path=/")))
            check(jar.header(uri).contains("host=host-only")); checks++
            check(jar.header(URI("https://drive-pc.quark.cn/1/clouddrive/file/sort")) == "session=secret-sentinel"); checks++
            check(jar.header(URI("https://quark.cn.evil.example/account/info")).isEmpty()); checks++
            check(jar.header(URI("http://pan.quark.cn/account/info")).isEmpty()); checks++
            check(!jar.header(URI("https://pan.quark.cn/accounting")).contains("host=")); checks++
            val restored = QuarkCookies(jar.snapshot())
            check(restored.header(uri) == jar.header(uri)); checks++
            restored.receive(uri, mapOf("Set-Cookie" to listOf("session=; Domain=.quark.cn; Path=/; Max-Age=0")))
            check(!restored.header(uri).contains("session=")); checks++
            val identityJar = QuarkCookies().apply {
                receive(uri, mapOf("Set-Cookie" to listOf("__uid=synthetic-user-id; Domain=.quark.cn; Path=/; Secure")))
            }
            val identity = QuarkClient.accountIdentity(JSONObject("{\"nickname\":\"测试\"}"), identityJar)
            check(identity.length == 64 && !identity.contains("synthetic-user-id")); checks++
            check(QuarkClient.accountIdentity(JSONObject("{\"uid\":\"synthetic-user-id\"}"), QuarkCookies()) == identity); checks++
            check(runCatching { QuarkClient.accountIdentity(JSONObject("{\"uid\":null}"), QuarkCookies()) }.isFailure); checks++
            check(QuarkClient.accountIdentity(JSONObject("{\"nickname\":\"另一个昵称\"}"), identityJar) == identity); checks++
            val storage = CloudAccountStore(targetContext, name)
            check(storage.load().isEmpty()); checks++
            storage.upsert(CloudAccount("a", "uid-test", "测试账号", jar.snapshot()))
            check(CloudAccountStore(targetContext, name).load().single().cookies.length() == 2); checks++
            val bytes = File(targetContext.noBackupFilesDir, "$name.enc").readBytes()
            check(!String(bytes, Charsets.ISO_8859_1).contains("secret-sentinel")); checks++
            storage.rename("a", "别名")
            storage.upsert(CloudAccount("b", "uid-test", "新昵称", restored.snapshot()))
            check(storage.load().single().let { it.id == "a" && it.name == "别名" }); checks++
            storage.upsert(CloudAccount("c", "uid-test-2", "第二账号", JSONArray()))
            check(storage.load().size == 2); checks++
            storage.remove("a"); check(storage.load().single().id == "c"); checks++
            storage.remove("c"); check(storage.load().isEmpty()); checks++
            // Corrupt ciphertext must fail closed rather than quietly resetting credentials.
            File(targetContext.noBackupFilesDir, "$name.enc").writeBytes(bytes.copyOf().apply { this[lastIndex] = (this[lastIndex].toInt() xor 1).toByte() })
            check(runCatching { storage.load() }.isFailure); checks++
            val text = QuarkClient.qrUrl("synthetic-test-token")
            val matrix = QRCodeWriter().encode(text, BarcodeFormat.QR_CODE, 512, 512)
            val pixels = IntArray(512*512) { if (matrix[it%512,it/512]) 0xFF000000.toInt() else 0xFFFFFFFF.toInt() }
            val decoded = MultiFormatReader().decode(BinaryBitmap(HybridBinarizer(RGBLuminanceSource(512,512,pixels))))
            check(decoded.text == text); checks++
            check(isVideoName("movie.MKV") && !isVideoName("movie.mp4.txt")); checks++
            check(QuarkClient.originalMime("movie.MKV") == "video/x-matroska"); checks++
            check(QuarkClient.httpsPlaybackUrl("http://cdn.quark.cn/a?token=fake").startsWith("https://")); checks++
            check(runCatching { QuarkClient.httpsPlaybackUrl("file:///a") }.isFailure); checks++
            val mediaCookies = PlaybackCookies(jar)
            check(mediaCookies.loadForRequest("https://drive-pc.quark.cn/video".toHttpUrl()).size == 1); checks++
            check(mediaCookies.loadForRequest("https://cdn.example.com/video".toHttpUrl()).isEmpty()); checks++
            check(mediaCookies.loadForRequest("http://pan.quark.cn/video".toHttpUrl()).isEmpty()); checks++
            val progress = PlaybackProgressStore(targetContext, name + "-progress")
            val request = PlaybackRequest("quark", "account", "file", "private-file-name")
            check(progress.read(request) == 0L); checks++
            progress.write(request, 45_000, 180_000)
            check(progress.read(request) == 45_000L); checks++
            check(progress.read(PlaybackRequest("quark", "other-account", "file", "private-file-name")) == 0L); checks++
            check(!File(targetContext.noBackupFilesDir, name + "-progress.json").readText().contains("private-file-name")); checks++
            progress.write(request, 175_000, 180_000)
            check(progress.read(request) == 0L); checks++
            File(targetContext.noBackupFilesDir, name + "-progress.json").delete()
            val streamResponse = JSONObject("""{"code":0,"data":{"video_list":[
                {"resolution":"4k","video_info":{"url":"https://cdn.quark.cn/4k","height":2160,"format":"mp4"}},
                {"resolution":"super","video_info":{"url":"https://cdn.quark.cn/play?token=fake","height":1080,"format":"m3u8","bitrate":1230}},
                {"resolution":"high","video_info":{"url":"https://cdn.quark.cn/720","height":720,"format":"mp4"}}]}}""")
            val stream = QuarkClient.streamFromResponse(streamResponse, JSONArray())
            check(stream.quality?.nominalHeight == 1080 && stream.transcoded); checks++
            check(stream.quality?.bitrate == 1_230_000L); checks++
            check(stream.mime == "application/x-mpegURL"); checks++
            check(runCatching { QuarkClient.streamFromResponse(JSONObject("{\"code\":0,\"data\":{\"video_list\":[]}}"), JSONArray()) }.isFailure); checks++
            val denied = JSONObject("""{"code":0,"data":{"video_list":[{"accessable":false,"resolution":"super","video_info":{"url":"https://cdn.quark.cn/no","height":1080}}]}}""")
            check(runCatching { QuarkClient.streamFromResponse(denied, JSONArray()) }.isFailure); checks++
            check((runCatching { QuarkClient.streamFromResponse(JSONObject("{\"status\":401,\"code\":31001}"), JSONArray()) }.exceptionOrNull() as CloudFailure).needsLogin); checks++
            val low = PlaybackQuality("high",720,1280,720,1_500_000,true)
            val full = PlaybackQuality("super",1080,1920,1080,3_000_000,true)
            val vip = PlaybackQuality("4k",2160,3840,2160,12_000_000,false,"会员专享")
            check(QualitySelection.choose(listOf(low,full,vip), "4k") == full); checks++
            check(QualitySelection.choose(listOf(low,full,vip), "auto") == full); checks++
            check(QualitySelection.choose(listOf(low,full,vip), "super", setOf("super")) == low); checks++
            check(QualitySelection.lower(listOf(low,full,vip), full, setOf("super")) == low); checks++
            check(QualitySelection.lower(listOf(low,full,vip), low, setOf("high")) == null); checks++
            check(full.matches(1920,1080) && !full.matches(1280,720)); checks++
            val preferences = PlaybackQualityStore(targetContext, name + "-quality")
            preferences.write("account", "high")
            check(preferences.read("account") == "high" && preferences.read("other-account") == "auto"); checks++
            check(runCatching { preferences.write("account", "https://not-a-quality") }.isFailure); checks++
            File(targetContext.noBackupFilesDir, name + "-quality.json").delete()
            check(full.matchesRate(2_750_000,128_000)); checks++
            check(!full.matchesRate(900_000,128_000)); checks++
            check(full.matchesRate(-1)); checks++
            check(QualitySelection.choose(listOf(PlaybackQuality("low",360,480,200,253000,true),full), "high")?.id == "low"); checks++
            result.putString("result", "PASS"); result.putInt("checks", checks)
            finish(Activity.RESULT_OK, result)
        } catch (failure: Throwable) {
            result.putString("result", "FAIL"); result.putInt("checks", checks)
            result.putString("failure_type", failure.javaClass.simpleName)
            result.putString("failure_message", failure.message)
            finish(Activity.RESULT_CANCELED, result)
        } finally {
            File(targetContext.noBackupFilesDir, "$name.enc").delete()
            KeyStore.getInstance("AndroidKeyStore").apply { load(null); deleteEntry("laoda.$name.v1") }
        }
    }
}
