package com.laoda.launcher.sakura

import android.app.Activity
import android.app.AlertDialog
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.GridLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import com.laoda.launcher.R
import com.laoda.launcher.bili.BiliImages
import com.laoda.launcher.playback.PlaybackRequest
import java.util.concurrent.Executors

/** Native catalog; the site's JavaScript, advertisements and embedded players are never loaded. */
class SakuraPane(private val activity: Activity, private val focusTarget: (Int) -> Unit) {
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newFixedThreadPool(2) { task -> Thread({
        android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND); task.run()
    }, "Launcher-Sakura-Catalog") }
    private val api = SakuraClient()
    private val images = BiliImages(activity, BiliImages.Source.SAKURA)
    private var active = false
    private var closed = false
    private var generation = 0
    private var detailGeneration = 0
    private var loading = false
    private var ready = false
    private var dirty = false
    private var country = "latest"
    private var query = ""
    private var page = 1
    private var hasNext = false
    private var shows = emptyList<SakuraShow>()
    private var modal: AlertDialog? = null
    private val content = column()
    val view = ScrollView(activity).apply { isFillViewport = true; isVerticalScrollBarEnabled = false; addView(content) }
    private val filters = LinearLayout(activity).apply { orientation = LinearLayout.HORIZONTAL }
    private val title = label("最新更新", 21f)
    private val status = label("正在读取樱花动漫…", 14f)
    private val grid = GridLayout(activity).apply { columnCount = 6; clipChildren = false; clipToPadding = false }
    private val previous = button("上一页") { if (!loading && page > 1) load(page - 1, true) }
    private val next = button("下一页") { if (!loading && hasNext) load(page + 1, true) }
    private val pageLabel = label("", 14f)
    init {
        listOf("latest" to "最新更新", "all" to "全部", "jp" to "日本", "cn" to "国产", "us" to "欧美").forEach { (value, name) ->
            filters.addView(button(name) {
                country = value; query = ""; ready = false; load(1, false); updateFilters()
            }.apply { tag = value; nextFocusUpId = R.id.sakura_tab },
                LinearLayout.LayoutParams(dp(if (value == "latest") 106 else 82), dp(38)).apply { rightMargin = dp(10) })
        }
        content.addView(filters, LinearLayout.LayoutParams(-1, dp(44)))
        content.addView(title, LinearLayout.LayoutParams(-1, dp(38)))
        content.addView(status, LinearLayout.LayoutParams(-1, dp(32)))
        content.addView(grid, LinearLayout.LayoutParams(-1, -2))
        val footer = LinearLayout(activity).apply { gravity = Gravity.CENTER_VERTICAL }
        footer.addView(previous, LinearLayout.LayoutParams(dp(95), dp(38)))
        footer.addView(pageLabel, LinearLayout.LayoutParams(dp(140), dp(38)).apply { leftMargin = dp(18) })
        footer.addView(next, LinearLayout.LayoutParams(dp(95), dp(38)))
        content.addView(footer, LinearLayout.LayoutParams(-1, dp(56)))
    }
    fun show(requestFocus: Boolean, search: String = "") {
        active = true
        if (query != search) { query = search; ready = false; loading = false; generation++; shows = emptyList(); dirty = true; view.scrollTo(0, 0) }
        updateFilters()
        if (dirty) render()
        updateFooter()
        if (!ready && !loading) load(1, false)
        if (requestFocus) filters.getChildAt(0)?.requestFocus()
        focusTarget(filters.getChildAt(0).id)
    }
    private fun updateFilters() {
        title.text = if (query.isNotBlank()) "动漫搜索 · $query" else when (country) {
            "latest" -> "最新更新"; "jp" -> "日本动漫"; "cn" -> "国产动漫"; "us" -> "欧美动漫"; else -> "全部动漫"
        }
        for (i in 0 until filters.childCount) (filters.getChildAt(i) as TextView).apply {
            isSelected = tag == country && query.isBlank()
            setTextColor(if (isSelected) 0xFFFFD382.toInt() else Color.WHITE)
        }
    }
    private fun load(target: Int, focus: Boolean) {
        val stamp = ++generation; val selected = country; val search = query
        loading = true; status.text = "正在读取樱花动漫…"; updateFooter()
        worker.execute {
            try {
                val result = api.page(selected, target, search)
                main.post {
                    if (closed || stamp != generation) return@post
                    loading = false; ready = true; page = target; hasNext = result.hasNext; shows = result.shows; dirty = true
                    status.text = if (shows.isEmpty()) "没有找到动漫，试试其他分类或搜索词" else "本页 ${shows.size} 部 · 第 $page 页"
                    if (active) { render(); updateFooter(); if (focus) (grid.getChildAt(0) ?: filters.getChildAt(0)).requestFocus() }
                }
            } catch (error: Exception) { main.post {
                if (closed || stamp != generation) return@post
                loading = false; status.text = (error as? SakuraFailure)?.userMessage ?: "樱花动漫连接失败，请检查网络后重试"
                updateFooter(); next.isEnabled = true; next.alpha = 1f; next.text = "重试"
                next.setOnClickListener { load(target, true) }
            } }
        }
    }
    private fun render() {
        dirty = false
        val focused = activity.currentFocus?.tag as? String
        val hadFocus = grid.hasFocus()
        grid.removeAllViews()
        val available = activity.resources.displayMetrics.widthPixels / activity.resources.displayMetrics.density - 72f
        val width = ((available - 60) / 6).toInt().coerceAtLeast(90)
        shows.forEachIndexed { index, show ->
            val card = column().apply {
                id = View.generateViewId(); tag = show.id; isFocusable = true; isFocusableInTouchMode = true; isClickable = true
                background = shape(false); setPadding(dp(3), dp(3), dp(3), dp(3))
                contentDescription = "${show.title} ${show.update}"
                setOnFocusChangeListener { v, selected -> v.background = shape(selected) }
                setOnClickListener { details(show) }
                if (index < 6) nextFocusUpId = filters.getChildAt(0).id
            }
            card.addView(ImageView(activity).apply { scaleType = ImageView.ScaleType.CENTER_CROP; images.load(this, show.cover) }, LinearLayout.LayoutParams(-1, 0, 1f))
            card.addView(label(show.title, 14f).apply { maxLines = 1; ellipsize = TextUtils.TruncateAt.END }, LinearLayout.LayoutParams(-1, dp(26)))
            card.addView(label(show.update, 11f).apply { maxLines = 1; setTextColor(0xFFB5C3CD.toInt()); ellipsize = TextUtils.TruncateAt.END }, LinearLayout.LayoutParams(-1, dp(21)))
            grid.addView(card, GridLayout.LayoutParams().apply {
                this.width = dp(width); height = dp(220); columnSpec = GridLayout.spec(index % 6); rowSpec = GridLayout.spec(index / 6)
                setMargins(0, dp(3), if (index % 6 == 5) 0 else dp(12), dp(10))
            })
        }
        for (i in 0 until filters.childCount) filters.getChildAt(i).nextFocusDownId = grid.getChildAt(0)?.id ?: next.id
        if (active && hadFocus) (focused?.let { grid.findViewWithTag<View>(it) } ?: grid.getChildAt(0))?.requestFocus()
    }
    private fun updateFooter() {
        previous.isEnabled = !loading && page > 1; next.isEnabled = !loading && hasNext
        previous.alpha = if (previous.isEnabled) 1f else .35f; next.alpha = if (next.isEnabled) 1f else .35f
        next.text = "下一页"; next.setOnClickListener { if (!loading && hasNext) load(page + 1, true) }
        pageLabel.text = "第 $page 页"
    }
    private fun details(show: SakuraShow) {
        val stamp = ++detailGeneration
        val dialog = AlertDialog.Builder(activity).setTitle(show.title).setMessage("正在读取剧集…").setNegativeButton("返回", null).create()
        modal = dialog; dialog.setOnDismissListener { if (modal === dialog) { modal = null; detailGeneration++ } }; dialog.show()
        worker.execute {
            try {
                val detail = api.detail(show.id)
                main.post {
                    if (closed || !active || stamp != detailGeneration || modal !== dialog) return@post
                    dialog.dismiss()
                    val title = detail.title.ifBlank { show.title }
                    if (detail.episodes.isEmpty()) { modal = AlertDialog.Builder(activity).setTitle(title).setMessage("暂无可播放的剧集").setPositiveButton("返回", null).show(); return@post }
                    modal = AlertDialog.Builder(activity).setTitle(title).setItems(detail.episodes.map { it.title }.toTypedArray()) { _, index ->
                        val episode = detail.episodes[index]
                        activity.startActivity(PlaybackRequest("sakura", "sakura-public", episode.id, "$title · ${episode.title}", collectionId = show.id).intent(activity))
                    }.setNegativeButton("返回", null).show()
                }
            } catch (error: Exception) { main.post {
                if (!closed && active && stamp == detailGeneration && modal === dialog) dialog.setMessage("剧集读取失败，请稍后重试")
            } }
        }
    }
    fun pause() { detailGeneration++; modal?.dismiss(); modal = null }
    fun hide() { active = false; pause() }
    fun close() { closed = true; hide(); api.cancel(); images.close(); worker.shutdownNow(); main.removeCallbacksAndMessages(null) }
    private fun label(text: String, size: Float) = TextView(activity).apply { this.text = text; textSize = size; setTextColor(Color.WHITE); gravity = Gravity.CENTER_VERTICAL }
    private fun column() = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
    private fun shape(focused: Boolean) = GradientDrawable().apply { setColor(if (focused) 0xFF334858.toInt() else 0x88202E3A.toInt()); cornerRadius = dp(7).toFloat(); if (focused) setStroke(dp(2), Color.WHITE) }
    private fun button(title: String, action: () -> Unit) = label(title, 14f).apply {
        id = View.generateViewId(); gravity = Gravity.CENTER; isFocusable = true; isFocusableInTouchMode = true; isClickable = true
        background = shape(false); setOnFocusChangeListener { v, focused -> v.background = shape(focused) }; setOnClickListener { action() }
    }
    private fun dp(value: Int) = (value * activity.resources.displayMetrics.density + .5f).toInt()
}
