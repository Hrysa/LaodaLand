package com.laoda.launcher.cloud

import android.app.Activity
import android.app.AlertDialog
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Handler
import android.os.Looper
import android.text.InputType
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.BaseAdapter
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.TextView
import android.widget.Toast
import com.google.zxing.BarcodeFormat
import com.google.zxing.EncodeHintType
import com.google.zxing.qrcode.QRCodeWriter
import com.laoda.launcher.R
import com.laoda.launcher.playback.PlaybackRequest
import java.util.Locale
import java.util.concurrent.Executors

/** A native, read-only cloud browser. All disk, crypto, QR and network work stays off the UI thread. */
class CloudPane(private val activity: Activity, private val onFocusTargetChanged: (Int) -> Unit = {}) {
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor { task -> Thread({
        android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND); task.run()
    }, "Launcher-Cloud") }
    private val store by lazy { CloudAccountStore(activity.applicationContext) }
    val view = LinearLayout(activity).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(dp(20), dp(14), dp(20), dp(12))
        background = rounded(0xEE14202B.toInt())
    }
    @Volatile private var generation = 0
    private var active = false
    private var client: QuarkClient? = null
    private var loginDialog: AlertDialog? = null
    private var auxiliaryDialog: AlertDialog? = null
    private var accounts = emptyList<CloudAccount>()
    private var account: CloudAccount? = null
    private data class Folder(val id: String, val name: String, var selection: Int = 0)
    private val folders = mutableListOf<Folder>()
    private val entries = mutableListOf<CloudEntry>()
    private var currentPage = 0
    private var hasMore = false
    private var loading = false
    private var returningFromPlayback = false
    private lateinit var status: TextView
    private lateinit var list: ListView
    private lateinit var rows: Rows

    fun show() { returningFromPlayback = false; active = true; account = null; folders.clear(); showAccounts(false) }
    fun hide() {
        active = false; cancelRequest()
        loginDialog?.dismiss(); auxiliaryDialog?.dismiss()
    }
    fun pause() { loginDialog?.dismiss() }
    fun resume(restoreFocus: Boolean = true) {
        if (active && returningFromPlayback && account != null && ::list.isInitialized && !loading) {
            returningFromPlayback = false
            if (!restoreFocus) return
            list.requestFocus(); list.setSelection(folders.last().selection.coerceIn(0, (rows.count - 1).coerceAtLeast(0)))
        }
    }
    fun close() { hide(); worker.shutdownNow(); main.removeCallbacksAndMessages(null) }
    fun back(): Boolean {
        if (account == null) return false
        if (folders.size > 1) { folders.removeAt(folders.lastIndex); loadFolder(true) }
        else { account = null; folders.clear(); showAccounts(true) }
        return true
    }
    private fun cancelRequest(): Int {
        generation++; client?.cancel(); client = null; loading = false
        return generation
    }
    private fun <T> work(stamp: Int, operation: () -> T, success: (T) -> Unit, failure: (Exception) -> Unit) {
        worker.execute {
            if (stamp != generation) return@execute
            try {
                val result = operation()
                main.post { if (active && stamp == generation) success(result) }
            } catch (error: Exception) {
                main.post { if (active && stamp == generation) failure(error) }
            }
        }
    }
    private fun errorText(error: Exception) = (error as? CloudFailure)?.userMessage
        ?: if (error is java.io.IOException) "网络连接失败，请检查网络后重试" else "操作未完成，请重试；若持续失败，请重新登录"

    private fun layout(title: String, subtitle: String, actions: List<Pair<String, () -> Unit>>, directory: Boolean = false) {
        view.removeAllViews()
        view.isFocusableInTouchMode = directory; view.isFocusable = directory
        view.nextFocusUpId = R.id.cloud_tab
        if (!directory) view.addView(label(title, 24f).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END }, LinearLayout.LayoutParams(-1, dp(34)))
        view.addView(label(subtitle, 13f).apply {
            if (directory) id = R.id.cloud_path
            setTextColor(0xFFB9C7D1.toInt()); maxLines = 1; ellipsize = TextUtils.TruncateAt.MIDDLE
        }, LinearLayout.LayoutParams(-1, dp(25)))
        if (!directory) {
            val bar = LinearLayout(activity).apply { orientation = LinearLayout.HORIZONTAL }
            actions.forEachIndexed { index, (name, action) ->
                bar.addView(button(name, if (index == 0) R.id.cloud_primary else View.generateViewId(), action),
                    LinearLayout.LayoutParams(-2, dp(38)).apply { rightMargin = dp(10) })
            }
            view.addView(bar, LinearLayout.LayoutParams(-1, dp(42)).apply { topMargin = dp(5) })
        }
        status = label("", 13f).apply { setTextColor(0xFFADBFCF.toInt()) }
        view.addView(status, LinearLayout.LayoutParams(-1, dp(28)))
        rows = Rows()
        list = ListView(activity).apply {
            id = R.id.cloud_list
            adapter = rows
            divider = null; dividerHeight = dp(3)
            isFocusable = true
            itemsCanFocus = false
            nextFocusUpId = if (directory) R.id.cloud_tab else R.id.cloud_primary
            selector = StateListDrawable().apply {
                addState(intArrayOf(android.R.attr.state_focused), rounded(0xFF38526B.toInt()))
                addState(intArrayOf(android.R.attr.state_pressed), rounded(0xFF38526B.toInt()))
                addState(intArrayOf(android.R.attr.state_selected), rounded(0xFF38526B.toInt()))
                addState(intArrayOf(), rounded(Color.TRANSPARENT))
            }
            setOnItemClickListener { _, _, position, _ -> rows.items.getOrNull(position)?.action?.invoke() }
        }
        view.addView(list, LinearLayout.LayoutParams(-1, 0, 1f))
        onFocusTargetChanged(if (directory) R.id.cloud_list else R.id.cloud_primary)
    }
    private fun showAccounts(focus: Boolean) {
        val stamp = cancelRequest()
        layout("网盘", "添加账号后，选择网盘即可浏览目录。目前支持夸克网盘。", listOf(
            "＋ 添加网盘账号" to { chooseProvider() }, "管理账号" to { chooseAccountManagement() }))
        status.text = "正在读取账号…"
        if (focus) view.findViewById<View>(R.id.cloud_primary).requestFocus()
        work(stamp, { store.load() }, { loaded ->
            accounts = loaded
            rows.set(loaded.map { item -> Row("夸克网盘  ·  ${item.name}", "进入文件目录") { openAccount(item) } })
            status.text = if (loaded.isEmpty()) "还没有网盘账号，选择“添加网盘账号”开始扫码登录" else "${loaded.size} 个账号 · 账号凭据加密保存在本机"
            if (focus && view.hasFocus()) view.findViewById<View>(R.id.cloud_primary).requestFocus()
        }, { error -> status.text = "本机账号读取失败，未覆盖原有数据"; toast(errorText(error)) })
    }
    private fun chooseProvider() {
        auxiliaryDialog = AlertDialog.Builder(activity).setTitle("添加网盘账号")
            .setItems(arrayOf("夸克网盘 · 扫码登录")) { _, _ -> login() }
            .setNegativeButton("取消", null).show()
    }
    private fun chooseAccountManagement() {
        if (accounts.isEmpty()) { toast("请先添加网盘账号"); return }
        auxiliaryDialog = AlertDialog.Builder(activity).setTitle("选择要管理的账号")
            .setItems(accounts.map { "夸克网盘 · ${it.name}" }.toTypedArray()) { _, index -> manage(accounts[index]) }
            .setNegativeButton("取消", null).show()
    }
    private fun manage(item: CloudAccount) {
        auxiliaryDialog = AlertDialog.Builder(activity).setTitle(item.name)
            .setItems(arrayOf("重命名", "重新扫码登录", "移除此账号")) { _, index -> when (index) {
                0 -> rename(item)
                1 -> login(item)
                2 -> auxiliaryDialog = AlertDialog.Builder(activity).setTitle("移除此账号？")
                    .setMessage("仅移除这台电视上保存的账号，网盘文件不会被删除。")
                    .setNegativeButton("取消", null).setPositiveButton("移除") { _, _ ->
                        val stamp = cancelRequest()
                        work(stamp, { store.remove(item.id) }, { account = null; folders.clear(); showAccounts(true) }, { toast(errorText(it)) })
                    }.show()
            } }.setNegativeButton("取消", null).show()
    }
    private fun rename(item: CloudAccount) {
        val input = EditText(activity).apply {
            setText(item.name); setSingleLine(); inputType = InputType.TYPE_CLASS_TEXT
            filters = arrayOf(android.text.InputFilter.LengthFilter(40))
        }
        auxiliaryDialog = AlertDialog.Builder(activity).setTitle("重命名账号").setView(input)
            .setNegativeButton("取消", null).setPositiveButton("保存") { _, _ ->
                val name = input.text.toString().trim(); if (name.isEmpty()) return@setPositiveButton
                val stamp = cancelRequest()
                work(stamp, { store.rename(item.id, name) }, { account = null; folders.clear(); showAccounts(true) }, { toast(errorText(it)) })
            }.show()
    }
    private fun openAccount(item: CloudAccount) {
        account = item; folders.clear(); folders += Folder("0", "根目录"); loadFolder(true)
    }
    private fun loadFolder(focus: Boolean, more: Boolean = false) {
        if (loading && more) return
        val selectedAccount = account ?: return
        val folder = folders.lastOrNull() ?: return
        val stamp = cancelRequest()
        val api = QuarkClient(QuarkCookies(selectedAccount.cookies)); client = api; loading = true
        val page = if (more) currentPage + 1 else 1
        if (!more) {
            entries.clear(); currentPage = 0; hasMore = false
            val path = (listOf("夸克网盘  ·  ${selectedAccount.name}") + folders.drop(1).map { it.name }).joinToString(" / ")
            layout("", path, emptyList(), directory = true)
        }
        status.text = if (more) "正在加载更多…" else "正在加载目录…"
        if (focus && !more) view.requestFocus()
        work(stamp, {
            val result = api.list(folder.id, page)
            val cookies = api.cookies.snapshot()
            store.updateCookies(selectedAccount.id, cookies)
            Pair(result, cookies)
        }, { (result, cookies) ->
            loading = false
            account = CloudAccount(selectedAccount.id, selectedAccount.userId, selectedAccount.name, cookies)
            val ids = entries.mapTo(hashSetOf()) { it.id }
            entries += result.entries.filter { ids.add(it.id) }
            currentPage = page; hasMore = result.hasMore
            showEntries()
            status.text = if (entries.isEmpty()) "这个文件夹是空的" else "已加载 ${entries.size} 项" + if (hasMore) " · 向下选择“加载更多”" else ""
            val focusContent = focus && view.hasFocus()
            view.isFocusableInTouchMode = false; view.isFocusable = false
            if (focusContent && entries.isNotEmpty()) { list.requestFocus(); list.setSelection(folder.selection.coerceAtMost(rows.count - 1)) }
            else if (focusContent) activity.findViewById<View>(R.id.cloud_tab).requestFocus()
        }, { error ->
            loading = false; status.text = errorText(error)
            showEntries()
            rows.items += Row("重试", "重新加载当前目录") { loadFolder(true, more) }
            if (error is CloudFailure && error.needsLogin) rows.items += Row("重新扫码登录", "恢复当前账号的登录状态") { login(selectedAccount) }
            rows.notifyDataSetChanged()
            val focusContent = focus && view.hasFocus()
            view.isFocusableInTouchMode = false; view.isFocusable = false
            if (focusContent) { list.requestFocus(); list.setSelection(rows.count - 1) }
        })
    }
    private fun showEntries() {
        rows.set(entries.mapIndexed { index, entry ->
            Row((if (entry.directory) "▸  " else "    ") + entry.name, if (entry.directory) "文件夹" else (if (entry.video) "▶ 视频 · " else "") + formatSize(entry.size)) {
                if (entry.directory) {
                    folders.last().selection = index; folders += Folder(entry.id, entry.name); loadFolder(true)
                } else if (entry.video) {
                    account?.let { selected ->
                        folders.last().selection = index
                        returningFromPlayback = true
                        val path = "/" + (folders.drop(1).map { it.name } + entry.name).joinToString("/")
                        activity.startActivity(PlaybackRequest.quark(selected.id, entry, path, selected.userId).intent(activity))
                    }
                } else auxiliaryDialog = AlertDialog.Builder(activity).setTitle(entry.name)
                    .setMessage("大小：${formatSize(entry.size)}\n该文件未识别为视频，暂不支持打开。")
                    .setPositiveButton("知道了", null).show()
            }
        } + if (hasMore) listOf(Row("加载更多", "继续读取下一页") { folders.last().selection = entries.size; loadFolder(true, true) }) else emptyList())
    }

    private fun login(replace: CloudAccount? = null) {
        loginDialog?.dismiss()
        val panel = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL; gravity = Gravity.CENTER
            setPadding(dp(20), dp(8), dp(20), dp(8))
        }
        val qr = ImageView(activity).apply { contentDescription = "夸克登录二维码"; setBackgroundColor(Color.WHITE) }
        panel.addView(qr, LinearLayout.LayoutParams(dp(230), dp(230)))
        val hint = label("正在生成二维码…", 14f).apply { gravity = Gravity.CENTER; maxLines = 2 }
        panel.addView(hint, LinearLayout.LayoutParams(dp(370), dp(45)))
        val dialog = AlertDialog.Builder(activity).setTitle(if (replace == null) "扫码登录夸克网盘" else "重新登录 · ${replace.name}")
            .setView(panel).setNegativeButton("取消", null).setPositiveButton("刷新二维码", null).create()
        loginDialog = dialog
        var expiry = 0L
        var poll: Runnable? = null
        fun refresh() {
            val stamp = cancelRequest()
            poll?.let { main.removeCallbacks(it) }
            val api = QuarkClient(); client = api
            qr.setImageDrawable(null); hint.text = "正在生成二维码…"
            work(stamp, {
                val token = api.createToken()
                val matrix = QRCodeWriter().encode(QuarkClient.qrUrl(token), BarcodeFormat.QR_CODE, 512, 512,
                    mapOf(EncodeHintType.MARGIN to 4))
                val pixels = IntArray(512 * 512) { i -> if (matrix[i % 512, i / 512]) Color.BLACK else Color.WHITE }
                token to Bitmap.createBitmap(pixels, 512, 512, Bitmap.Config.RGB_565)
            }, { (token, bitmap) ->
                if (!dialog.isShowing) return@work
                qr.setImageBitmap(bitmap); hint.text = "使用夸克 App 扫码，并在手机上确认登录"
                expiry = android.os.SystemClock.elapsedRealtime() + 240_000L
                poll = object : Runnable {
                    override fun run() {
                        if (!dialog.isShowing || stamp != generation) return
                        if (android.os.SystemClock.elapsedRealtime() > expiry) {
                            hint.text = "二维码已过期，请选择“刷新二维码”"; qr.setImageDrawable(null); api.cancel(); return
                        }
                        work(stamp, { api.pollTicket(token) }, { ticket ->
                            if (ticket == null) main.postDelayed(this, 2_000L)
                            else {
                                hint.text = "正在验证账号并加密保存…"; qr.setImageDrawable(null)
                                work(stamp, {
                                    val result = api.exchange(ticket)
                                    if (replace != null && result.userId != replace.userId) throw CloudFailure("扫码账号与当前账号不同，请使用原账号或新增账号")
                                    store.upsert(result)
                                }, {
                                    dialog.dismiss(); account = null; folders.clear(); showAccounts(true); toast("夸克账号已添加")
                                }, { error -> hint.text = errorText(error) })
                            }
                        }, { error -> hint.text = errorText(error); qr.setImageDrawable(null) })
                    }
                }
                main.postDelayed(poll, 2_000L)
            }, { error -> hint.text = errorText(error) })
        }
        dialog.setOnDismissListener {
            poll?.let { main.removeCallbacks(it) }
            cancelRequest(); if (loginDialog === dialog) loginDialog = null
            if (active) { if (account == null) showAccounts(false) else loadFolder(false) }
        }
        dialog.setOnShowListener {
            dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener { refresh() }
            dialog.getButton(AlertDialog.BUTTON_NEGATIVE).requestFocus()
            refresh()
        }
        dialog.show()
    }
    private data class Row(val title: String, val detail: String, val action: () -> Unit)
    private inner class Rows : BaseAdapter() {
        val items = mutableListOf<Row>()
        fun set(new: List<Row>) { items.clear(); items += new; notifyDataSetChanged() }
        override fun getCount() = items.size
        override fun getItem(position: Int): Any = items[position]
        override fun getItemId(position: Int) = position.toLong()
        override fun getView(position: Int, recycled: View?, parent: ViewGroup?): View {
            val line = recycled as? LinearLayout ?: LinearLayout(activity).apply {
                orientation = LinearLayout.VERTICAL; gravity = Gravity.CENTER_VERTICAL
                setPadding(dp(14), dp(4), dp(14), dp(4))
                addView(label("", 17f).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END }, LinearLayout.LayoutParams(-1, dp(26)))
                addView(label("", 12f).apply { setTextColor(0xFFB5C5D1.toInt()) }, LinearLayout.LayoutParams(-1, dp(18)))
                layoutParams = android.widget.AbsListView.LayoutParams(-1, dp(56))
            }
            (line.getChildAt(0) as TextView).text = items[position].title
            (line.getChildAt(1) as TextView).text = items[position].detail
            return line
        }
    }
    private fun label(value: String, size: Float) = TextView(activity).apply { text = value; textSize = size; setTextColor(Color.WHITE); gravity = Gravity.CENTER_VERTICAL }
    private fun button(title: String, resourceId: Int, action: () -> Unit) = label(title, 15f).apply {
        id = resourceId; gravity = Gravity.CENTER; setPadding(dp(16), 0, dp(16), 0)
        isFocusable = true; isFocusableInTouchMode = true; isClickable = true
        nextFocusUpId = R.id.cloud_tab; nextFocusDownId = R.id.cloud_list
        background = rounded(0xFF2B3D4C.toInt())
        setOnFocusChangeListener { v, focused -> v.background = rounded(if (focused) Color.WHITE else 0xFF2B3D4C.toInt()); setTextColor(if (focused) 0xFF14202B.toInt() else Color.WHITE) }
        setOnClickListener { action() }
    }
    private fun rounded(color: Int) = GradientDrawable().apply { setColor(color); cornerRadius = dp(8).toFloat() }
    private fun dp(value: Int) = (value * activity.resources.displayMetrics.density + .5f).toInt()
    private fun toast(text: String) = Toast.makeText(activity, text, Toast.LENGTH_SHORT).show()
    private fun formatSize(size: Long): String = when {
        size >= 1073741824 -> String.format(Locale.CHINA, "%.2f GB", size / 1073741824.0)
        size >= 1048576 -> String.format(Locale.CHINA, "%.1f MB", size / 1048576.0)
        size >= 1024 -> String.format(Locale.CHINA, "%.1f KB", size / 1024.0)
        else -> "$size B"
    }
}
