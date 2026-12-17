package com.laoda.launcher.bili

import android.app.Activity
import android.app.AlertDialog
import android.graphics.Bitmap
import android.graphics.Color
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.TextView
import android.widget.Toast
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import java.util.concurrent.Executors

class BiliAccountUi(private val activity: Activity, private val changed: () -> Unit) {
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor { task -> Thread({
        android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND); task.run()
    }, "Launcher-Bili-Account") }
    private val store = BiliAccountStore(activity.applicationContext)
    @Volatile private var generation = 0
    private var client: BiliClient? = null
    private var dialog: AlertDialog? = null
    @Volatile private var closed = false
    private fun <T> work(stamp: Int, action: () -> T, result: (T) -> Unit, error: (Exception) -> Unit) {
        worker.execute {
            if (closed || stamp != generation) return@execute
            try { val value = action(); main.post { if (!closed && stamp == generation && !activity.isDestroyed) result(value) } }
            catch (failure: Exception) { main.post { if (!closed && stamp == generation && !activity.isDestroyed) error(failure) } }
        }
    }
    fun show() {
        dismiss(); val stamp = generation
        work(stamp, { store.load() }, { account ->
            if (account == null) login() else showAccount(account)
        }, { toast("账号读取失败，请重新登录"); login() })
    }
    private fun showAccount(account: BiliAccount) {
        val ui = AlertDialog.Builder(activity).setTitle("B 站 · ${account.name}")
            .setMessage("UID ${account.uid}\n${if (account.vip) "大会员" else "普通会员"}\n影片是否可播以当前账号权限为准。")
            .setPositiveButton("重新扫码") { _, _ -> login() }
            .setNeutralButton("退出登录") { _, _ ->
                val stamp = ++generation
                work(stamp, { store.clear() }, { toast("已退出 B 站账号"); changed() }, { toast("退出失败，请重试") })
            }.setNegativeButton("返回", null).create()
        dialog = ui; ui.show()
        val api = BiliClient(BiliCookies(account.cookies)); client = api; val stamp = generation
        work(stamp, { api.account().also { store.save(it) } }, { fresh ->
            if (dialog === ui && ui.isShowing) ui.setMessage("UID ${fresh.uid}\n${if (fresh.vip) "大会员" else "普通会员"}\n账号状态已更新，影片是否可播以当前权限为准。")
        }, { failure -> if (dialog === ui && ui.isShowing) ui.setMessage((failure as? BiliFailure)?.userMessage ?: "暂时无法刷新账号状态，已保留登录信息") })
    }
    private fun login() {
        dismiss(); val stamp = generation
        val api = BiliClient(); client = api
        val content = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL; gravity = Gravity.CENTER; setPadding(dp(20), dp(10), dp(20), dp(10)) }
        val qr = ImageView(activity).apply { setBackgroundColor(Color.WHITE); contentDescription = "B 站登录二维码" }
        val status = TextView(activity).apply { text = "正在获取二维码…"; textSize = 16f; setTextColor(Color.WHITE); gravity = Gravity.CENTER }
        content.addView(qr, LinearLayout.LayoutParams(dp(218), dp(218)))
        content.addView(status, LinearLayout.LayoutParams(-1, dp(55)))
        val ui = AlertDialog.Builder(activity).setTitle("B 站扫码登录").setView(content)
            .setPositiveButton("刷新二维码", null).setNegativeButton("返回", null).create()
        dialog = ui
        ui.setOnDismissListener { if (dialog === ui) dismiss() }
        ui.show(); ui.window?.setLayout(dp(450), -2)
        ui.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener { login() }
        work(stamp, {
            val code = api.qr()
            val matrix = QRCodeWriter().encode(code.url, BarcodeFormat.QR_CODE, 480, 480, mapOf(EncodeHintType.MARGIN to 3))
            val pixels = IntArray(480 * 480) { i -> if (matrix[i % 480, i / 480]) Color.BLACK else Color.WHITE }
            code to Bitmap.createBitmap(pixels, 480, 480, Bitmap.Config.ARGB_8888)
        }, { (code, bitmap) -> qr.setImageBitmap(bitmap); status.text = "请用哔哩哔哩 App 扫码并在手机确认"; poll(stamp, api, code.key, status, 0) },
            { failure -> status.text = text(failure) })
    }
    private fun poll(stamp: Int, api: BiliClient, key: String, status: TextView, attempts: Int) {
        if (stamp != generation || closed) return
        if (attempts >= 90) { status.text = "二维码已过期，请刷新二维码"; return }
        main.postDelayed({
            if (stamp != generation || closed) return@postDelayed
            work(stamp, { api.poll(key) }, { result -> when (result.state) {
                0 -> {
                    status.text = "正在确认账号…"
                    work(stamp, { api.account().also {
                        if (stamp != generation || closed) throw InterruptedException()
                        store.save(it)
                    } }, { account ->
                        dismiss(); toast("已登录：${account.name}"); changed()
                    }, { failure -> status.text = text(failure) })
                }
                86038 -> status.text = "二维码已过期，请刷新二维码"
                86090, 86101 -> { status.text = if (result.state == 86090) "已扫码，请在手机上确认登录" else "请用哔哩哔哩 App 扫码"; poll(stamp, api, key, status, attempts + 1) }
                else -> status.text = "扫码未完成（${result.state}），请刷新二维码"
            } }, { failure -> status.text = text(failure); poll(stamp, api, key, status, attempts + 1) })
        }, 2_000)
    }
    fun dismiss() {
        generation++; main.removeCallbacksAndMessages(null)
        val old = dialog; dialog = null; old?.dismiss(); client?.cancel(); client = null
    }
    fun close() { closed = true; dismiss(); worker.shutdownNow() }
    private fun text(failure: Exception) = (failure as? BiliFailure)?.userMessage ?: "网络连接失败，请刷新二维码重试"
    private fun toast(value: String) = Toast.makeText(activity, value, Toast.LENGTH_SHORT).show()
    private fun dp(value: Int) = (value * activity.resources.displayMetrics.density + .5f).toInt()
}
