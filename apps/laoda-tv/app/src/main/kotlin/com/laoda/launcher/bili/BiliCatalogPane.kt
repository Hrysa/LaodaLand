package com.laoda.launcher.bili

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
import android.widget.HorizontalScrollView
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import com.laoda.launcher.playback.PlaybackRequest
import java.util.concurrent.Executors

/** Each category retains its own rank strip, filters, page and scroll position. */
class BiliCatalogPane(private val activity: Activity, private val category: BiliCategory,
    private val tabId: Int, private val focusTarget: (Int) -> Unit) {
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newFixedThreadPool(2) { task -> Thread({
        android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND); task.run()
    }, "Launcher-Bili-${category.name}") }
    private val images = BiliImages(activity)
    private val api = BiliClient() // Public catalog does not need account credentials.
    private var active = false
    private var closed = false
    private var hotGeneration = 0
    private var catalogGeneration = 0
    private var detailGeneration = 0
    private var filters = emptyList<BiliFilter>()
    private val selected = linkedMapOf("order" to "2")
    private var currentPage = 1
    private var hasNext = false
    private var total = 0
    private var pageSize = 24
    private var query = ""
    val isSearching: Boolean get() = query.isNotBlank()
    private var libraryOnly = false
    private var hot = emptyList<BiliMovie>()
    private var movies = emptyList<BiliMovie>()
    private var catalogReady = false
    private var hotReady = false
    private var loading = false
    private var modal: AlertDialog? = null
    private val content = column()
    val view = ScrollView(activity).apply {
        isFillViewport = true; isVerticalScrollBarEnabled = false
        addView(content, FrameLayout.LayoutParams(-1, -2))
    }
    private val hotStatus = label("正在读取热播榜…", 14f)
    private val hotTitle = label("热播榜", 20f).apply { typeface = android.graphics.Typeface.DEFAULT_BOLD }
    private val allTitle = label("全部内容", 20f).apply { typeface = android.graphics.Typeface.DEFAULT_BOLD }
    private val hotShelf = LinearLayout(activity).apply { orientation = LinearLayout.HORIZONTAL; setPadding(dp(3), dp(4), dp(3), dp(4)) }
    private val filterBar = LinearLayout(activity).apply { orientation = LinearLayout.HORIZONTAL }
    private val hotScroll = HorizontalScrollView(activity).apply {
        isHorizontalScrollBarEnabled = false; clipToPadding = false; addView(hotShelf)
    }
    private val filterScroll = HorizontalScrollView(activity).apply { isHorizontalScrollBarEnabled = false; addView(filterBar) }
    private val catalogStatus = label("正在读取${category.title}…", 13f)
    private val grid = GridLayout(activity).apply { columnCount = 6; clipChildren = false; clipToPadding = false }
    private val footer = LinearLayout(activity).apply { orientation = LinearLayout.HORIZONTAL; gravity = Gravity.CENTER_VERTICAL }
    private val previous = button("上一页") { if (!loading && currentPage > 1) loadCatalog(currentPage - 1, true) }
    private val pageLabel = label("", 14f)
    private val next = button("下一页") { if (!loading && hasNext) loadCatalog(currentPage + 1, true) }
    init {
        content.addView(hotTitle, LinearLayout.LayoutParams(-1, dp(30)))
        content.addView(hotStatus, LinearLayout.LayoutParams(-1, dp(28)))
        content.addView(hotScroll, LinearLayout.LayoutParams(-1, dp(150)))
        content.addView(allTitle,
            LinearLayout.LayoutParams(-1, dp(34)).apply { topMargin = dp(8) })
        content.addView(filterScroll, LinearLayout.LayoutParams(-1, dp(40)))
        content.addView(catalogStatus, LinearLayout.LayoutParams(-1, dp(27)))
        content.addView(grid, LinearLayout.LayoutParams(-1, -2))
        footer.addView(previous, LinearLayout.LayoutParams(dp(95), dp(38)))
        footer.addView(pageLabel, LinearLayout.LayoutParams(dp(160), dp(38)).apply { leftMargin = dp(18) })
        footer.addView(next, LinearLayout.LayoutParams(dp(95), dp(38)))
        content.addView(footer, LinearLayout.LayoutParams(-1, dp(56)))
    }
    fun show(requestFocus: Boolean, catalogOnly: Boolean = false, search: String = "") {
        active = true
        libraryOnly = catalogOnly
        if (query != search) { query = search; catalogReady = false; loading = false; catalogGeneration++; movies = emptyList(); renderGrid(); view.scrollTo(0, 0) }
        hotTitle.visibility = if (libraryOnly) View.GONE else View.VISIBLE
        hotScroll.visibility = if (libraryOnly) View.GONE else View.VISIBLE
        hotStatus.visibility = if (libraryOnly || hotReady) View.GONE else View.VISIBLE
        filterScroll.visibility = if (query.isBlank()) View.VISIBLE else View.GONE
        allTitle.text = if (query.isBlank()) "全部内容" else "${category.title}搜索 · $query"
        if (!hotReady) loadHot()
        if (!catalogReady && !loading) loadCatalog(1, false)
        renderFilters()
        if (requestFocus) firstFocus()?.requestFocus()
        updateFocus()
    }
    fun hide() { active = false; detailGeneration++; modal?.dismiss(); modal = null }
    fun pause() { detailGeneration++; modal?.dismiss(); modal = null }
    fun focusFirst() { view.smoothScrollTo(0, 0); firstFocus()?.requestFocus() }
    fun resetToStart() {
        hotScroll.scrollTo(0, 0)
        firstFocus()?.requestFocus()
        view.scrollTo(0, 0)
    }
    private fun firstFocus(): View? = (if (!libraryOnly) hotShelf.getChildAt(0) else null)
        ?: (if (query.isBlank()) filterBar.getChildAt(0) else grid.getChildAt(0)) ?: next
    private fun updateFocus() {
        val first = firstFocus() ?: return
        if (active) focusTarget(first.id)
        val tab = tabId
        for (i in 0 until hotShelf.childCount) hotShelf.getChildAt(i).nextFocusUpId = tab
        if (libraryOnly || hotShelf.childCount == 0) for (i in 0 until filterBar.childCount) filterBar.getChildAt(i).nextFocusUpId = tab
        if (query.isNotBlank()) for (i in 0 until minOf(6, grid.childCount)) grid.getChildAt(i).nextFocusUpId = tab
    }
    private fun loadHot() {
        val stamp = ++hotGeneration
        worker.execute {
            try { val result = api.hot(category); main.post {
                if (closed || stamp != hotGeneration) return@post
                hot = result.take(20); hotReady = true; renderHot()
            } } catch (error: Exception) { main.post {
                if (closed || stamp != hotGeneration) return@post
                hotStatus.text = text(error); hotStatus.visibility = if (libraryOnly) View.GONE else View.VISIBLE
                hotShelf.removeAllViews(); hotShelf.addView(button("重试热播榜") { loadHot() }, LinearLayout.LayoutParams(dp(160), dp(46)))
                updateFocus()
            } }
        }
    }
    private fun renderHot() {
        val focusWasHere = hotShelf.hasFocus()
        hotShelf.removeAllViews(); hotStatus.visibility = if (hot.isEmpty() && !libraryOnly) View.VISIBLE else View.GONE
        hotStatus.text = if (hot.isEmpty()) "热播榜暂无内容" else ""
        hot.forEach { movie -> hotShelf.addView(card(movie, true), LinearLayout.LayoutParams(dp(244), dp(142)).apply { rightMargin = dp(12) }) }
        updateFocus(); if (focusWasHere) hotShelf.getChildAt(0)?.requestFocus()
    }
    private fun loadCatalog(page: Int, restoreFocus: Boolean) {
        val stamp = ++catalogGeneration
        val chosen = selected.toMap()
        val search = query
        val existingFilters = filters
        loading = true; catalogStatus.text = "正在读取${category.title}…"; updateFooter()
        worker.execute {
            try {
                val condition = if (existingFilters.isEmpty()) runCatching { api.filters(category) }.getOrDefault(emptyList()) else existingFilters
                val result = if (search.isBlank()) api.catalog(page, chosen, category) else api.search(search, page, category)
                main.post {
                    if (closed || stamp != catalogGeneration) return@post
                    loading = false; catalogReady = true; filters = condition
                    currentPage = page; hasNext = result.hasNext; total = result.total; movies = result.movies; pageSize = result.pageSize
                    renderFilters(); renderGrid(); updateFooter()
                    catalogStatus.text = when {
                        query.isNotBlank() -> "本页 ${movies.size} 项 · 第 $currentPage 页 · 仅显示${category.title}"
                        movies.isEmpty() -> "没有符合筛选条件的${category.title}，试试其他条件"
                        else -> "共 $total 项 · 第 $currentPage 页"
                    }
                    if (active && restoreFocus) (grid.getChildAt(0) ?: filterBar.getChildAt(0))?.requestFocus()
                }
            } catch (error: Exception) { main.post {
                if (closed || stamp != catalogGeneration) return@post
                loading = false; catalogStatus.text = text(error); updateFooter()
                next.isEnabled = true; next.alpha = 1f; next.text = "重试"
                next.setOnClickListener { loadCatalog(page, true) }
            } }
        }
    }
    private fun renderFilters() {
        // Preserve the focused filter while rebuilding its selected label.
        val field = activity.currentFocus?.tag as? String
        val hadFocus = filterBar.hasFocus()
        filterBar.removeAllViews()
        filters.forEach { filter ->
            val chosen = filter.options.firstOrNull { it.value == selected[filter.field] }
                ?: filter.options.first()
            val name = if (filter.field == "order") chosen.name else "${filter.name} · ${chosen.name}"
            filterBar.addView(button(name) { chooseFilter(filter) }.apply { tag = filter.field },
                LinearLayout.LayoutParams(-2, dp(36)).apply { rightMargin = dp(9) })
        }
        if (filters.isEmpty()) filterBar.addView(button("筛选器 · 重试加载") { filters = emptyList(); loadCatalog(1, false) }, LinearLayout.LayoutParams(-2, dp(36)))
        if (field != null && active) filterBar.findViewWithTag<View>(field)?.requestFocus()
        else if (hadFocus && active) filterBar.getChildAt(0)?.requestFocus()
        updateFocus()
    }
    private fun chooseFilter(filter: BiliFilter) {
        val checked = filter.options.indexOfFirst { it.value == selected[filter.field] }.coerceAtLeast(0)
        modal = AlertDialog.Builder(activity).setTitle(filter.name)
            .setSingleChoiceItems(filter.options.map { it.name }.toTypedArray(), checked) { dialog, index ->
                selected[filter.field] = filter.options[index].value
                dialog.dismiss(); renderFilters(); filterBar.findViewWithTag<View>(filter.field)?.requestFocus(); loadCatalog(1, false)
            }.setNegativeButton("取消", null).show()
    }
    private fun renderGrid() {
        val selectedMovie = activity.currentFocus?.tag as? Long
        val hadFocus = grid.hasFocus()
        grid.removeAllViews()
        val available = activity.resources.displayMetrics.widthPixels / activity.resources.displayMetrics.density - 72f
        val width = ((available - 5 * 12) / 6).toInt().coerceAtLeast(90)
        movies.forEachIndexed { index, movie ->
            grid.addView(card(movie, false), GridLayout.LayoutParams().apply {
                this.width = dp(width); height = dp(210)
                columnSpec = GridLayout.spec(index % 6); rowSpec = GridLayout.spec(index / 6)
                setMargins(0, dp(3), if (index % 6 == 5) 0 else dp(12), dp(10))
            })
        }
        updateFocus()
        if (active && hadFocus) (selectedMovie?.let { grid.findViewWithTag<View>(it) } ?: grid.getChildAt(0) ?: filterBar.getChildAt(0))?.requestFocus()
    }
    private fun updateFooter() {
        previous.isEnabled = !loading && currentPage > 1; previous.alpha = if (previous.isEnabled) 1f else .35f
        next.isEnabled = !loading && hasNext; next.alpha = if (next.isEnabled) 1f else .35f
        next.text = "下一页"; next.setOnClickListener { if (!loading && hasNext) loadCatalog(currentPage + 1, true) }
        pageLabel.text = "第 $currentPage 页" + if (total > 0 && query.isBlank()) " / ${(total + pageSize - 1) / pageSize}" else ""
    }
    private fun card(movie: BiliMovie, horizontal: Boolean): View {
        val card = column().apply {
            id = View.generateViewId(); tag = movie.id; isFocusable = true; isFocusableInTouchMode = true; isClickable = true
            contentDescription = listOf(movie.title, movie.badge, movie.score).filter { it.isNotBlank() }.joinToString(" · ")
            setPadding(dp(3), dp(3), dp(3), dp(3)); background = shape(false)
            setOnFocusChangeListener { v, focused -> v.background = shape(focused) }
            setOnClickListener { showDetails(movie) }
        }
        val art = FrameLayout(activity).apply { setBackgroundColor(0xFF263440.toInt()); clipToOutline = true; background = shape(false) }
        val image = ImageView(activity).apply { scaleType = ImageView.ScaleType.CENTER_CROP; importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO }
        art.addView(image, FrameLayout.LayoutParams(-1, -1))
        images.load(image, if (horizontal) movie.horizontal.ifEmpty { movie.cover } else movie.cover)
        if (movie.badge.isNotEmpty()) art.addView(label(movie.badge, 10f).apply {
            setBackgroundColor(0xD9223546.toInt()); setPadding(dp(5), dp(2), dp(5), dp(2))
        }, FrameLayout.LayoutParams(-2, -2, Gravity.TOP or Gravity.RIGHT))
        if (movie.score.isNotEmpty()) art.addView(label(movie.score, 12f).apply {
            setTextColor(0xFFFFD382.toInt()); setBackgroundColor(0xBB14202B.toInt()); setPadding(dp(5), 0, dp(5), 0)
        }, FrameLayout.LayoutParams(-2, dp(23), Gravity.BOTTOM or Gravity.RIGHT))
        card.addView(art, LinearLayout.LayoutParams(-1, 0, 1f))
        card.addView(label((if (horizontal) "${movie.rank}. " else "") + movie.title, 14f).apply {
            maxLines = 1; ellipsize = TextUtils.TruncateAt.END
        }, LinearLayout.LayoutParams(-1, dp(27)))
        return card
    }
    private fun showDetails(movie: BiliMovie) {
        val stamp = ++detailGeneration
        val ui = AlertDialog.Builder(activity).setTitle(movie.title).setMessage("正在读取影片详情…").setNegativeButton("返回", null).create()
        modal = ui; ui.setOnDismissListener { if (modal === ui) { detailGeneration++; modal = null } }; ui.show()
        worker.execute {
            val signed = runCatching { BiliAccountStore(activity).load() }.getOrNull()
            val client = BiliClient(BiliCookies(signed?.cookies ?: org.json.JSONArray()))
            try {
                val detail = client.detail(movie.id)
                main.post {
                    if (closed || !active || stamp != detailGeneration || modal !== ui) return@post
                    ui.dismiss()
                    if (detail.episodes.isEmpty()) {
                        modal = AlertDialog.Builder(activity).setTitle(detail.title).setMessage("${detail.description}\n\n该内容暂时没有可播放的正片")
                            .setNegativeButton("返回", null).show(); return@post
                    }
                    modal = AlertDialog.Builder(activity).setTitle(detail.title)
                        .setItems(detail.episodes.map { e -> e.title + if (e.badge.isBlank()) "" else " · ${e.badge}" }.toTypedArray()) { _, index ->
                            val episode = detail.episodes[index]
                            activity.startActivity(PlaybackRequest("bilibili", "bili-${signed?.uid ?: 0}", episode.id.toString(),
                                "${detail.title} · ${episode.title}", collectionId = movie.id.toString()).intent(activity))
                        }.setNegativeButton("返回", null).setNeutralButton("简介") { _, _ ->
                            modal = AlertDialog.Builder(activity).setTitle(detail.title).setMessage(detail.description)
                                .setPositiveButton("选择剧集 / 版本") { _, _ -> showDetails(movie) }.setNegativeButton("返回", null).show()
                        }.show()
                }
            } catch (error: Exception) { main.post {
                if (!closed && active && stamp == detailGeneration && modal === ui) ui.setMessage(text(error))
            } } finally { client.cancel() }
        }
    }
    fun close() { closed = true; hide(); api.cancel(); images.close(); worker.shutdownNow(); main.removeCallbacksAndMessages(null) }
    private fun text(error: Exception) = (error as? BiliFailure)?.userMessage ?: "无法连接 B 站，请检查网络后重试"
    private fun label(value: String, size: Float) = TextView(activity).apply { text = value; textSize = size; setTextColor(Color.WHITE); gravity = Gravity.CENTER_VERTICAL }
    private fun column() = LinearLayout(activity).apply { orientation = LinearLayout.VERTICAL }
    private fun shape(focus: Boolean) = GradientDrawable().apply { setColor(if (focus) 0xFF334858.toInt() else 0x88202E3A.toInt()); cornerRadius = dp(7).toFloat(); if (focus) setStroke(dp(2), Color.WHITE) }
    private fun button(value: String, action: () -> Unit) = label(value, 14f).apply {
        id = View.generateViewId(); gravity = Gravity.CENTER; setPadding(dp(14), 0, dp(14), 0)
        isFocusable = true; isFocusableInTouchMode = true; isClickable = true; background = shape(false)
        setOnFocusChangeListener { v, focused -> v.background = shape(focused) }; setOnClickListener { action() }
    }
    private fun dp(value: Int) = (value * activity.resources.displayMetrics.density + .5f).toInt()
}
