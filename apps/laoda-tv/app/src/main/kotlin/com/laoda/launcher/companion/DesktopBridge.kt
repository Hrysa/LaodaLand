package com.laoda.launcher.companion

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Color
import android.os.Handler
import android.os.Looper
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import android.widget.ImageView
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import com.laoda.launcher.playback.PlaybackTask
import org.json.JSONObject
import java.io.BufferedInputStream
import java.lang.ref.WeakReference
import java.net.InetSocketAddress
import java.net.Socket
import java.security.KeyPairGenerator
import java.security.KeyStore
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Calendar
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.FutureTask
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import javax.net.ssl.KeyManagerFactory
import javax.net.ssl.SSLContext
import javax.net.ssl.SSLServerSocket
import javax.security.auth.x500.X500Principal

/** TV-owned LAN service. Account data is available only after pairing and over pinned TLS. */
internal object DesktopBridge {
    const val PORT = 8766
    private const val KEY_ALIAS = "laoda-desktop-companion"
    private val main = Handler(Looper.getMainLooper())
    private lateinit var catalog: DesktopCatalog
    private lateinit var context: Context
    private var home = WeakReference<Activity>(null)
    @Volatile private var pairing: Pairing? = null
    @Volatile private var starting = false

    fun attach(activity: Activity) {
        home = WeakReference(activity)
        if (pairing != null || starting) return
        context = activity.applicationContext
        catalog = DesktopCatalog(context, ::launch)
        starting = true
        Thread(::serve, "Desktop-HTTPS").apply { isDaemon = true }.start()
    }

    private fun serve() {
        val workers = ThreadPoolExecutor(4, 4, 0, TimeUnit.MILLISECONDS, ArrayBlockingQueue(8))
        try {
            val keys = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            if (!keys.containsAlias(KEY_ALIAS)) {
                KeyPairGenerator.getInstance(KeyProperties.KEY_ALGORITHM_RSA, "AndroidKeyStore").apply {
                    initialize(KeyGenParameterSpec.Builder(KEY_ALIAS, KeyProperties.PURPOSE_SIGN or KeyProperties.PURPOSE_DECRYPT)
                        .setKeySize(2048)
                        .setDigests(KeyProperties.DIGEST_NONE, KeyProperties.DIGEST_SHA256, KeyProperties.DIGEST_SHA384, KeyProperties.DIGEST_SHA512)
                        .setSignaturePaddings(KeyProperties.SIGNATURE_PADDING_RSA_PKCS1, KeyProperties.SIGNATURE_PADDING_RSA_PSS)
                        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_RSA_PKCS1)
                        .setCertificateSubject(X500Principal("CN=Laoda Desktop"))
                        .setCertificateNotAfter(Calendar.getInstance().apply { add(Calendar.YEAR, 20) }.time)
                        .build())
                    generateKeyPair()
                }
            }
            val fingerprint = Base64.encodeToString(MessageDigest.getInstance("SHA-256")
                .digest(keys.getCertificate(KEY_ALIAS).encoded), Base64.NO_WRAP)
            val manager = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm()).apply { init(keys, null) }
            val tls = SSLContext.getInstance("TLS").apply { init(manager.keyManagers, null, null) }
            val preferences = context.getSharedPreferences("desktop_companion", Context.MODE_PRIVATE)
            val token = preferences.getString("token", null) ?: newToken().also {
                check(preferences.edit().putString("token", it).commit())
            }
            (tls.serverSocketFactory.createServerSocket() as SSLServerSocket).use { server ->
                server.enabledProtocols = server.supportedProtocols.filter { it == "TLSv1.2" || it == "TLSv1.3" }.toTypedArray()
                server.enabledCipherSuites = server.supportedCipherSuites.filter {
                    it.startsWith("TLS_AES_") || it.startsWith("TLS_CHACHA20_") ||
                        (it.startsWith("TLS_ECDHE_RSA_") && ("_GCM_" in it || "CHACHA20" in it))
                }.toTypedArray()
                server.reuseAddress = true
                server.bind(InetSocketAddress(PORT), 16)
                pairing = Pairing(fingerprint, token)
                Log.i("DesktopBridge", "Companion HTTPS ready on $PORT")
                while (true) {
                    val socket = server.accept()
                    try { workers.execute { handle(socket) } } catch (_: java.util.concurrent.RejectedExecutionException) {
                        socket.close()
                    }
                }
            }
        } catch (error: Exception) {
            Log.w("DesktopBridge", "Companion HTTPS stopped: ${error.javaClass.simpleName}")
        } finally {
            pairing = null
            starting = false
            workers.shutdownNow()
        }
    }

    private fun handle(socket: Socket) = socket.use { connection ->
        try {
            connection.soTimeout = 3_000
            val request = DesktopHttp.read(BufferedInputStream(connection.getInputStream()))
            val token = pairing?.token ?: return@use
            if (!MessageDigest.isEqual(request.authorization.toByteArray(), "Bearer $token".toByteArray())) {
                DesktopHttp.write(connection.getOutputStream(), 401, JSONObject().put("error", "请在电视上重新扫码配对"))
                return@use
            }
            val response = try {
                val input = JSONObject(request.body)
                when (input.optString("op")) {
                    "status" -> onMain { PlaybackTask.companionStatus() }
                    "control" -> onMain { PlaybackTask.companionControl(input) }
                    else -> catalog.request(input)
                }
            } catch (failure: Exception) {
                JSONObject().put("error", when (failure) {
                    is CompanionFailure -> failure.message
                    is com.laoda.launcher.bili.BiliFailure -> failure.userMessage
                    is com.laoda.launcher.cloud.CloudFailure -> failure.userMessage
                    is com.laoda.launcher.sakura.SakuraFailure -> failure.userMessage
                    else -> "电视暂时无法处理此操作，请重试"
                })
            }
            DesktopHttp.write(connection.getOutputStream(), if (response.has("error")) 400 else 200, response)
        } catch (_: java.io.IOException) {
            // Connections can close while the iPhone cancels a search or leaves the screen.
        }
    }

    private fun launch(intent: android.content.Intent) = onMain {
        val owner = home.get()?.takeIf { !it.isFinishing && !it.isDestroyed && it.hasWindowFocus() }
            ?: PlaybackTask.foregroundActivity()
            ?: throw CompanionFailure("请先在电视上打开牢大桌面")
        owner.startActivity(intent)
    }

    private fun <T> onMain(block: () -> T): T {
        val action = FutureTask(block)
        main.post(action)
        return try { action.get(2, TimeUnit.SECONDS) }
        catch (error: java.util.concurrent.ExecutionException) { throw (error.cause as? Exception ?: error) }
        finally { action.cancel(false) }
    }

    fun showPairing(activity: Activity) {
        val current = pairing
        if (current == null) {
            attach(activity)
            AlertDialog.Builder(activity).setTitle("手机遥控与点播").setMessage("桌面接口正在启动，请稍后重试。")
                .setPositiveButton("返回", null).show()
            return
        }
        val payload = JSONObject().put("v", 1).put("fingerprint", current.fingerprint).put("token", current.token).toString()
        val size = 440
        val matrix = QRCodeWriter().encode(payload, BarcodeFormat.QR_CODE, size, size)
        val pixels = IntArray(size * size) { if (matrix[it % size, it / size]) Color.BLACK else Color.WHITE }
        val image = ImageView(activity).apply {
            setImageBitmap(Bitmap.createBitmap(pixels, size, size, Bitmap.Config.ARGB_8888))
            adjustViewBounds = true
            maxHeight = (230 * resources.displayMetrics.density).toInt()
        }
        AlertDialog.Builder(activity).setTitle("手机遥控与点播")
            .setMessage("在牢大快跑的「电视」页点「扫码配对」，扫描此二维码。")
            .setView(image).setPositiveButton("完成", null)
            .setNeutralButton("解除手机配对") { _, _ ->
                val replacement = newToken()
                context.getSharedPreferences("desktop_companion", Context.MODE_PRIVATE).edit().putString("token", replacement).apply()
                pairing = Pairing(current.fingerprint, replacement)
            }.show()
    }

    private fun newToken(): String = Base64.encodeToString(ByteArray(32).also(SecureRandom()::nextBytes), Base64.NO_WRAP)
    private class Pairing(val fingerprint: String, val token: String)
}

internal class CompanionFailure(message: String) : Exception(message)
