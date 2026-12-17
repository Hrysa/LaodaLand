package com.laoda.launcher.playback

import android.content.Context
import android.content.Intent
import com.laoda.launcher.cloud.CloudAccountStore
import com.laoda.launcher.cloud.CloudEntry
import com.laoda.launcher.cloud.CloudFailure
import com.laoda.launcher.cloud.QuarkClient
import com.laoda.launcher.cloud.QuarkCookies
import org.json.JSONArray
import java.util.concurrent.atomic.AtomicBoolean

/** IDs only in intents; expiring URLs and cookies stay in process memory. */
data class PlaybackRequest(val provider: String, val accountId: String, val fileId: String, val title: String,
    val originPath: String = "", val accountIdentity: String = "", val collectionId: String = "") {
    val storesProgress: Boolean get() = provider == "bilibili" || provider == "quark" || provider == "sakura"
    fun validOrigin(): Boolean = accountId.isNotBlank() && accountId.length <= 256 &&
        accountIdentity.length <= 256 && originPath.length <= 4096 &&
        !originPath.startsWith("https://", true) && !originPath.startsWith("http://", true) && when (provider) {
            "bilibili" -> (fileId.toLongOrNull() ?: 0) > 0 && (collectionId.isEmpty() || (collectionId.toLongOrNull() ?: 0) > 0)
            "bilibili_video" -> (fileId.toLongOrNull() ?: 0) > 0 && (collectionId.toLongOrNull() ?: 0) > 0
            "sakura" -> fileId.matches(Regex("[A-Za-z0-9_-]{1,48}")) && (collectionId.toLongOrNull() ?: 0) > 0
            "quark" -> fileId.matches(Regex("[A-Za-z0-9_-]{1,256}"))
            else -> false
        }
    fun intent(context: Context, startPosition: Long? = null) = Intent(context, PlaybackActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK)
        .putExtra("provider", provider).putExtra("account", accountId).putExtra("file", fileId).putExtra("title", title)
        .putExtra("origin_path", originPath).putExtra("account_identity", accountIdentity).putExtra("collection", collectionId)
        .apply { startPosition?.let { putExtra("start_position", it.coerceAtLeast(0)) } }
    companion object {
        fun quark(accountId: String, entry: CloudEntry, path: String = "", identity: String = "") =
            PlaybackRequest("quark", accountId, entry.id, entry.name, path, identity)
        fun from(intent: Intent): PlaybackRequest? {
            val provider = intent.getStringExtra("provider") ?: return null
            val account = intent.getStringExtra("account") ?: return null
            val file = intent.getStringExtra("file") ?: return null
            val title = intent.getStringExtra("title") ?: "网盘视频"
            return PlaybackRequest(provider, account, file, title, intent.getStringExtra("origin_path").orEmpty(),
                intent.getStringExtra("account_identity").orEmpty(), intent.getStringExtra("collection").orEmpty()).takeIf { it.validOrigin() }
        }
    }
}
// No generated toString: a signed playback URL is a credential too.
class PlayableSource(val url: String, val mime: String?, val label: String, val transcoded: Boolean, val cookies: JSONArray,
    val quality: PlaybackQuality? = null, val qualities: List<PlaybackQuality> = emptyList(),
    val requestedQuality: String = "auto", val provider: String = "quark",
    val dashManifest: String? = null, val drmCertificate: ByteArray? = null,
    val segments: List<Pair<String, Long>> = emptyList(), val preview: Boolean = false,
    val lineId: String = "", val lines: List<PlaybackLine> = emptyList()) {
    init {
        val uri = java.net.URI(url)
        require(uri.scheme == "https" && !uri.host.isNullOrBlank() && uri.rawUserInfo == null) { "Invalid playback address" }
    }
}
data class PlaybackLine(val id: String, val label: String, val available: Boolean, val restriction: String = "")
interface PlaybackResolver {
    fun resolve(request: PlaybackRequest, transcoded: Boolean, quality: String = "auto", excluded: Set<String> = emptySet()): PlayableSource
    fun cancel()
}
class QuarkPlaybackResolver(context: Context) : PlaybackResolver {
    private val context = context.applicationContext
    private val cancelled = AtomicBoolean()
    @Volatile private var api: QuarkClient? = null
    override fun resolve(request: PlaybackRequest, transcoded: Boolean, quality: String, excluded: Set<String>): PlayableSource {
        if (cancelled.get()) throw InterruptedException()
        val store = CloudAccountStore(context)
        val accounts = store.load()
        val account = accounts.firstOrNull { it.id == request.accountId &&
            (request.accountIdentity.isEmpty() || it.userId == request.accountIdentity) }
            ?: accounts.firstOrNull { request.accountIdentity.isNotEmpty() && it.userId == request.accountIdentity }
            ?: throw CloudFailure("这个网盘账号已移除，请返回网盘重新添加", true)
        val client = QuarkClient(QuarkCookies(account.cookies)); api = client
        if (cancelled.get()) { client.cancel(); throw InterruptedException() }
        val source = client.playback(request.fileId, request.title, transcoded, quality, excluded)
        if (cancelled.get()) throw InterruptedException()
        store.updateCookies(account.id, client.cookies.snapshot())
        return source
    }
    override fun cancel() { cancelled.set(true); api?.cancel() }
}
