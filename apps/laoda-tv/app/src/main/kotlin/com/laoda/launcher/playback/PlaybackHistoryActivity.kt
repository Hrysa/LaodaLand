package com.laoda.launcher.playback

import android.app.Activity
import android.app.AlertDialog
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.widget.BaseAdapter
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.TextView
import android.widget.Toast
import com.laoda.launcher.bili.BiliAccountStore
import com.laoda.launcher.cloud.CloudAccountStore
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** History holds original references only; selecting one asks its normal resolver for a fresh stream. */
class PlaybackHistoryActivity : Activity() {
    private class Row(val record: PlaybackRecord, val source: String, val target: PlaybackRequest?, val restriction: String = "")
    private val main = Handler(Looper.getMainLooper())
    private val menuPress = MenuPress()
    private var rows = emptyList<Row>()
    private var generation = 0
    private var opening = false
    private lateinit var list: ListView
    private lateinit var status: TextView
    private lateinit var clear: TextView
    private lateinit var heading: TextView
    private val adapter = Rows()

    override fun onCreate(state: Bundle?) {
        super.onCreate(state); fullscreen(); layout(); load()
        if (Build.VERSION.SDK_INT >= 33) onBackInvokedDispatcher.registerOnBackInvokedCallback(0) { finish() }
    }
    override fun onPause() { menuPress.reset(); super.onPause() }
    override fun onDestroy() { generation++; main.removeCallbacksAndMessages(null); super.onDestroy() }
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (RemoteMenuKey.matches(event)) {
            if (RemoteMenuKey.shortRelease(event, menuPress, "history")) finish()
            return true
        }
        return super.dispatchKeyEvent(event)
    }
    private fun layout() {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL; setBackgroundColor(0xFF070C10.toInt())
            setPadding(dp(38), dp(20), dp(38), dp(20))
        }
        val bar = LinearLayout(this).apply { gravity = Gravity.CENTER_VERTICAL }
        heading = label("播放记录", 24f)
        bar.addView(heading, LinearLayout.LayoutParams(0, dp(44), 1f))
        clear = label("清空记录", 15f).apply {
            id = View.generateViewId(); gravity = Gravity.CENTER; setPadding(dp(16), 0, dp(16), 0)
            isFocusable = true; isFocusableInTouchMode = true; isClickable = true; background = shape(false)
            setOnFocusChangeListener { v, focused -> v.background = shape(focused) }
            setOnClickListener { confirmClear() }
        }
        bar.addView(clear, LinearLayout.LayoutParams(-2, dp(38)))
        root.addView(bar, LinearLayout.LayoutParams(-1, dp(48)))
        status = label("正在读取播放记录…", 15f).apply { setTextColor(0xFFB5C3CD.toInt()) }
        root.addView(status, LinearLayout.LayoutParams(-1, dp(35)))
        list = ListView(this).apply {
            id = View.generateViewId(); adapter = this@PlaybackHistoryActivity.adapter
            divider = null; dividerHeight = dp(5); itemsCanFocus = false; isVerticalScrollBarEnabled = false
            nextFocusUpId = clear.id
            selector = StateListDrawable().apply {
                addState(intArrayOf(android.R.attr.state_focused), shape(true))
                addState(intArrayOf(android.R.attr.state_pressed), shape(true))
                addState(intArrayOf(android.R.attr.state_selected), shape(true))
                addState(intArrayOf(), shape(false))
            }
            setOnItemClickListener { _, _, position, _ -> open(rows[position]) }
        }
        clear.nextFocusDownId = list.id
        root.addView(list, LinearLayout.LayoutParams(-1, 0, 1f))
        setContentView(root)
    }
    private fun load() {
        val stamp = ++generation; val context = applicationContext
        status.text = "正在读取播放记录…"; clear.isEnabled = false
        PlaybackIO.execute {
            try {
                val records = PlaybackProgressStore(context).history()
                val bili = runCatching { BiliAccountStore(context).load() }.getOrNull()
                val accounts = runCatching { CloudAccountStore(context).load() }.getOrDefault(emptyList())
                val result = records.map { record ->
                    val origin = record.request
                    if (origin.provider == "bilibili") {
                        // Bilibili films are resolved using the currently signed-in account's own rights.
                        val accountId = "bili-${bili?.uid ?: 0}"
                        val name = if (bili == null) "未登录" else bili.name
                        Row(record, "B 站 · $name" + if (origin.accountId != accountId) " · 使用当前账号" else "", origin.copy(accountId = accountId))
                    } else if (origin.provider == "sakura") {
                        Row(record, "樱花动漫", origin)
                    } else {
                        val account = accounts.firstOrNull { it.id == origin.accountId &&
                            (origin.accountIdentity.isEmpty() || origin.accountIdentity == it.userId) }
                            ?: accounts.firstOrNull { origin.accountIdentity.isNotEmpty() && it.userId == origin.accountIdentity }
                        Row(record, "夸克网盘 · ${account?.name ?: "原账号不可用"}", account?.let {
                            origin.copy(accountId = it.id, accountIdentity = it.userId)
                        }, "该网盘账号已移除或无法读取，请重新添加原账号后再播放。")
                    }
                }
                main.post {
                    if (isDestroyed || isFinishing || stamp != generation) return@post
                    rows = result; adapter.notifyDataSetChanged()
                    heading.text = "播放记录 · ${rows.size}"
                    status.text = if (rows.isEmpty()) "还没有播放记录，开始播放后会自动保存。" else "按确认键续播 · 返回或短按菜单关闭"
                    status.isFocusable = false; status.isClickable = false
                    clear.isEnabled = rows.isNotEmpty(); clear.alpha = if (clear.isEnabled) 1f else .4f
                    if (rows.isNotEmpty()) { list.requestFocus(); list.setSelection(0) }
                }
            } catch (_: Exception) { main.post {
                if (isDestroyed || isFinishing || stamp != generation) return@post
                status.text = "播放记录读取失败，按确认重试。"
                status.isFocusable = true; status.isFocusableInTouchMode = true; status.isClickable = true
                status.setOnClickListener { load() }; status.requestFocus()
                clear.isEnabled = true; clear.alpha = 1f
            } }
        }
    }
    private fun open(row: Row) {
        if (opening) return
        val target = row.target
        if (target == null) { AlertDialog.Builder(this).setTitle("无法播放").setMessage(row.restriction).setPositiveButton("知道了", null).show(); return }
        opening = true
        if (!row.record.completed && PlaybackTask.isCurrent(target) && (PlaybackTask.isInTask(taskId) || PlaybackTask.returnToPlayer(this))) {
            finish(); return
        }
        try { startActivity(target.intent(this, row.record.resumePosition)); finish() }
        catch (_: RuntimeException) { opening = false; Toast.makeText(this, "暂时无法打开该视频，请重试", Toast.LENGTH_SHORT).show() }
    }
    private fun confirmClear() {
        AlertDialog.Builder(this).setTitle("清空播放记录？").setMessage("将清空本机播放记录和续播进度。")
            .setPositiveButton("清空") { _, _ ->
                val context = applicationContext
                PlaybackIO.execute {
                    try { PlaybackProgressStore(context).clear(); main.post { if (!isDestroyed && !isFinishing) load() } }
                    catch (_: Exception) { main.post { if (!isDestroyed && !isFinishing) Toast.makeText(this, "清空失败，请重试", Toast.LENGTH_SHORT).show() } }
                }
            }.setNegativeButton("取消", null).show()
    }
    private inner class Rows : BaseAdapter() {
        override fun getCount() = rows.size
        override fun getItem(position: Int) = rows[position]
        override fun getItemId(position: Int) = position.toLong()
        override fun getView(position: Int, recycled: View?, parent: ViewGroup): View {
            val view = recycled as? LinearLayout ?: LinearLayout(this@PlaybackHistoryActivity).apply {
                orientation = LinearLayout.VERTICAL; setPadding(dp(14), dp(7), dp(14), dp(7))
                addView(label("", 17f).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END }, LinearLayout.LayoutParams(-1, dp(27)))
                addView(label("", 13f).apply { setTextColor(0xFFB8C8D4.toInt()); maxLines = 1; ellipsize = TextUtils.TruncateAt.END }, LinearLayout.LayoutParams(-1, dp(23)))
                addView(label("", 12f).apply { setTextColor(0xFF8FA6B8.toInt()); maxLines = 1; ellipsize = TextUtils.TruncateAt.MIDDLE }, LinearLayout.LayoutParams(-1, dp(22)))
            }
            val row = rows[position]; val record = row.record
            (view.getChildAt(0) as TextView).text = record.request.title
            val progress = (if (record.preview) "试看 · " else "") + if (record.completed) "已看完" else
                time(record.position) + if (record.duration > 0) " / ${time(record.duration)}" else ""
            (view.getChildAt(1) as TextView).text = "${row.source} · $progress"
            val date = SimpleDateFormat("MM-dd HH:mm", Locale.CHINA).format(Date(record.updated))
            (view.getChildAt(2) as TextView).text = date + if (record.request.originPath.isEmpty()) "" else " · ${record.request.originPath}"
            view.alpha = if (row.target == null) .5f else 1f
            return view
        }
    }
    private fun fullscreen() {
        if (Build.VERSION.SDK_INT >= 30) window.insetsController?.apply {
            hide(WindowInsets.Type.statusBars() or WindowInsets.Type.navigationBars())
            systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_LAYOUT_STABLE
        }
    }
    private fun label(value: String, size: Float) = TextView(this).apply { text = value; textSize = size; setTextColor(Color.WHITE); gravity = Gravity.CENTER_VERTICAL }
    private fun shape(focused: Boolean) = GradientDrawable().apply { setColor(if (focused) 0xFF344F66.toInt() else 0xFF172330.toInt()); cornerRadius = dp(7).toFloat() }
    private fun dp(value: Int) = (value * resources.displayMetrics.density + .5f).toInt()
    private fun time(position: Long): String {
        val seconds = position.coerceAtLeast(0) / 1000
        return if (seconds >= 3600) String.format(Locale.ROOT, "%d:%02d:%02d", seconds / 3600, seconds / 60 % 60, seconds % 60)
            else String.format(Locale.ROOT, "%d:%02d", seconds / 60, seconds % 60)
    }
    companion object { fun intent(context: Context) = Intent(context, PlaybackHistoryActivity::class.java) }
}
