package com.laoda.launcher

import com.laoda.launcher.cloud.CloudPane
import com.laoda.launcher.sakura.SakuraPane
import com.laoda.launcher.bili.BiliAccountUi
import com.laoda.launcher.bili.BiliCatalogPane
import com.laoda.launcher.bili.BiliCategory
import com.laoda.launcher.companion.DesktopBridge
import com.laoda.launcher.playback.PlaybackActivity
import com.laoda.launcher.playback.PlaybackTask
import com.laoda.launcher.playback.PlaybackHistoryActivity
import com.laoda.launcher.playback.MenuPress
import com.laoda.launcher.playback.RemoteMenuKey
import android.app.Activity
import android.app.AlertDialog
import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import android.provider.Settings
import android.text.TextUtils
import android.util.Log
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.GridLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.Executors

class HomeActivity : Activity() {
    private enum class Page(val category: BiliCategory? = null, val tabId: Int = R.id.home_tab) {
        MOVIES(BiliCategory.MOVIES), SERIES(BiliCategory.SERIES, R.id.series_tab),
        DOCUMENTARIES(BiliCategory.DOCUMENTARIES, R.id.documentaries_tab), VARIETY(BiliCategory.VARIETY, R.id.variety_tab),
        SAKURA(tabId = R.id.sakura_tab), CLOUD(tabId = R.id.cloud_tab), APPS
    }
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor { task ->
        Thread({ Process.setThreadPriority(Process.THREAD_PRIORITY_BACKGROUND); task.run() }, "Launcher-Assets")
    }
    private val cloud by lazy { CloudPane(this) { target -> if (page == Page.CLOUD) updateContentFocus(target) } }
    private var sakura: SakuraPane? = null
    private val catalogPanes = mutableMapOf<Page, BiliCatalogPane>()
    private fun catalogPane(targetPage: Page) = catalogPanes.getOrPut(targetPage) {
        BiliCatalogPane(this, requireNotNull(targetPage.category), targetPage.tabId) { target ->
            if (page == targetPage) updateContentFocus(target)
        }
    }
    private val moviePane get() = catalogPane(Page.MOVIES)
    private val biliAccount by lazy { BiliAccountUi(this) { message("B 站账号已更新") } }
    private lateinit var body: FrameLayout
    private lateinit var clock: TextView
    private val tabs = mutableListOf<TextView>()
    private var page = Page.MOVIES
    private val homeNavigation = HomeNavigation()
    private var desktopFocus: DesktopFocus? = null
    private var restoreDesktopFocus = false
    private val menuPress = MenuPress()
    private var apps = emptyList<LauncherApp>()
    private var loadingApps = false
    private var lastAppRefresh = -60_000L
    private val clockTick = object : Runnable {
        override fun run() {
            clock.text = SimpleDateFormat("HH:mm", Locale.CHINA).format(Date())
            main.postDelayed(this, 60_000 - System.currentTimeMillis() % 60_000)
        }
    }

    override fun onCreate(state: Bundle?) {
        val started = SystemClock.elapsedRealtime()
        super.onCreate(state)
        fullscreen()
        createLayout()
        showMovies()
        DesktopBridge.attach(this)
        if (Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(0) { returnToMovies() }
        }
        Log.i(TAG, "Cinema home created in ${SystemClock.elapsedRealtime() - started}ms")
    }

    override fun onResume() {
        super.onResume()
        val returning = homeNavigation.resumed()
        fullscreen()
        main.removeCallbacks(clockTick)
        clockTick.run()
        if (page == Page.APPS) refreshApps()
        if (page == Page.CLOUD) cloud.resume(restoreFocus = !returning || desktopFocus == null)
        if (returning && desktopFocus != null) restoreDesktopFocus = true
        restoreFocusIfNeeded()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (intent.hasCategory(Intent.CATEGORY_HOME) && homeNavigation.resetOnHome()) {
            desktopFocus = null; restoreDesktopFocus = false
            if (page != Page.MOVIES || moviePane.isSearching) showMovies()
            moviePane.resetToStart()
        }
    }

    override fun onPause() {
        rememberDesktopFocus()
        menuPress.reset(); if (page == Page.CLOUD) cloud.pause(); catalogPanes.values.forEach { it.pause() }; sakura?.pause(); biliAccount.dismiss()
        main.removeCallbacks(clockTick); super.onPause()
    }
    override fun onStop() { homeNavigation.leftDesktop(); super.onStop() }
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) restoreFocusIfNeeded()
    }
    override fun startActivity(intent: Intent, options: Bundle?) {
        val wasForeground = homeNavigation.isDesktopForeground
        rememberDesktopFocus(); homeNavigation.leftDesktop()
        try { super.startActivity(intent, options) }
        catch (error: RuntimeException) { if (wasForeground) homeNavigation.resumed(); throw error }
    }
    private fun rememberDesktopFocus() {
        DesktopFocus.capture(currentFocus)?.let { desktopFocus = it }
    }
    private fun restoreFocusIfNeeded() {
        if (!restoreDesktopFocus) return
        val restored = desktopFocus?.restore(window.decorView) == true
        if (restored || hasWindowFocus()) restoreDesktopFocus = false
    }
    override fun onDestroy() { cloud.close(); catalogPanes.values.forEach { it.close() }; sakura?.close(); biliAccount.close(); main.removeCallbacksAndMessages(null); worker.shutdownNow(); super.onDestroy() }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (RemoteMenuKey.matches(event)) {
            if (RemoteMenuKey.shortRelease(event, menuPress, "home")) {
                rememberDesktopFocus()
                if (PlaybackTask.returnToPlayer(this)) homeNavigation.leftDesktop()
                else startActivity(PlaybackHistoryActivity.intent(this))
            }
            return true
        }
        if (Build.VERSION.SDK_INT < 33 && event.keyCode == KeyEvent.KEYCODE_BACK) {
            if (event.action == KeyEvent.ACTION_UP && !event.isCanceled) returnToMovies()
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    private fun returnToMovies() {
        if (page == Page.CLOUD && cloud.back()) return
        if (page != Page.MOVIES || moviePane.isSearching) showMovies() else moviePane.focusFirst()
    }

    @Suppress("DEPRECATION")
    private fun fullscreen() {
        if (Build.VERSION.SDK_INT >= 30) {
            window.insetsController?.apply {
                hide(WindowInsets.Type.statusBars() or WindowInsets.Type.navigationBars())
                systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        } else {
            window.decorView.systemUiVisibility = View.SYSTEM_UI_FLAG_FULLSCREEN or
                View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or
                View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION or
                View.SYSTEM_UI_FLAG_LAYOUT_STABLE
        }
    }

    private fun createLayout() {
        val root = FrameLayout(this).apply { setBackgroundColor(BACKGROUND) }
        val chrome = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(36), dp(12), dp(36), dp(16))
        }
        val header = row().apply { gravity = Gravity.CENTER_VERTICAL }
        header.addView(ImageView(this).apply {
            setImageResource(R.mipmap.ic_launcher)
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }, LinearLayout.LayoutParams(dp(25), dp(25)))
        header.addView(label(getString(R.string.app_name), 18f, WHITE, true), LinearLayout.LayoutParams(dp(110), -1).apply { leftMargin = dp(9) })
        addTab(header, "电影", R.id.home_tab, 62) { showMovies(false) }
        addTab(header, "电视剧", R.id.series_tab, 82) { showCatalog(Page.SERIES, false) }
        addTab(header, "纪录片", R.id.documentaries_tab, 82) { showCatalog(Page.DOCUMENTARIES, false) }
        addTab(header, "综艺", R.id.variety_tab, 62) { showCatalog(Page.VARIETY, false) }
        addTab(header, "樱花动漫", R.id.sakura_tab, 98) { showSakura(false) }
        addTab(header, "视频", R.id.videos_tab, 62) { showVideos() }
        addTab(header, "网盘", R.id.cloud_tab, 62) { showCloud() }
        tabs.forEachIndexed { index, tab ->
            tab.nextFocusLeftId = tabs[(index - 1).coerceAtLeast(0)].id
            tab.nextFocusRightId = if (index < tabs.lastIndex) tabs[index + 1].id else R.id.search_shortcut
            tab.nextFocusUpId = tab.id
        }
        tabs.first().setOnKeyListener { _, keyCode, _ -> keyCode == KeyEvent.KEYCODE_DPAD_LEFT }
        header.addView(View(this), LinearLayout.LayoutParams(0, 1, 1f))
        addToolbarIcon(header, ToolbarIconView.Kind.SEARCH, "搜索", R.id.search_shortcut) { showSearch() }
        addToolbarIcon(header, ToolbarIconView.Kind.SETTINGS, "设置", R.id.settings_shortcut) { showLauncherSettings() }
        addToolbarIcon(header, ToolbarIconView.Kind.ACCOUNT, "账号信息", R.id.account_shortcut) { showAccountInfo() }
        header.findViewById<View>(R.id.account_shortcut).apply {
            nextFocusRightId = id
            setOnKeyListener { _, keyCode, _ -> keyCode == KeyEvent.KEYCODE_DPAD_RIGHT }
        }
        clock = label("", 17f, WHITE).apply { gravity = Gravity.RIGHT or Gravity.CENTER_VERTICAL }
        header.addView(clock, LinearLayout.LayoutParams(dp(59), -1).apply { leftMargin = dp(8) })
        chrome.addView(header, LinearLayout.LayoutParams(-1, dp(44)))
        body = FrameLayout(this)
        chrome.addView(body, LinearLayout.LayoutParams(-1, 0, 1f).apply { topMargin = dp(14) })
        root.addView(chrome, FrameLayout.LayoutParams(-1, -1))
        setContentView(root)
    }

    private fun addTab(parent: LinearLayout, title: String, resourceId: Int, width: Int, action: () -> Unit) {
        val tab = label(title, 18f, WHITE, true).apply {
            id = resourceId
            gravity = Gravity.CENTER
            isFocusable = true; isFocusableInTouchMode = true; isClickable = true
            setOnClickListener { view -> action(); view.requestFocus() }
            setOnFocusChangeListener { view, focused ->
                view.background = rounded(if (focused) 0x442F3B45 else Color.TRANSPARENT, 7)
            }
        }
        tabs += tab
        parent.addView(tab, LinearLayout.LayoutParams(dp(width), -1))
    }

    private fun addToolbarIcon(parent: LinearLayout, kind: ToolbarIconView.Kind, title: String, resourceId: Int, action: () -> Unit) {
        val icon = ToolbarIconView(this, kind).apply { importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO }
        val button = FrameLayout(this).apply {
            id = resourceId; contentDescription = title
            addView(icon, FrameLayout.LayoutParams(-1, -1))
            isFocusable = true; isFocusableInTouchMode = true; isClickable = true
            background = rounded(Color.TRANSPARENT, 8)
            setOnClickListener { action() }
            setOnFocusChangeListener { view, focused ->
                view.background = rounded(if (focused) WHITE else Color.TRANSPARENT, 8)
                icon.focused = focused
            }
        }
        parent.addView(button, LinearLayout.LayoutParams(dp(36), dp(36)).apply { leftMargin = dp(5) })
    }

    private fun selectPage(next: Page, firstControl: Int) {
        if (page == Page.CLOUD) cloud.hide()
        catalogPanes[page]?.hide()
        if (page == Page.SAKURA) sakura?.hide()
        page = next
        body.removeAllViews()
        val selected = tabs.indexOfFirst { it.id == next.tabId }
        tabs.forEachIndexed { index, tab ->
            tab.setTextColor(if (index == selected) WHITE else if (tab.id == R.id.videos_tab) DIM else MUTED)
            tab.isSelected = index == selected
            val underline = if (index == selected) rounded(WHITE, 1).apply { setBounds(0, 0, dp(22), dp(2)) } else null
            tab.setCompoundDrawables(null, null, null, underline)
            tab.compoundDrawablePadding = dp(5)
        }
        updateContentFocus(firstControl)
    }

    private fun updateContentFocus(firstControl: Int) {
        tabs.forEach { it.nextFocusDownId = firstControl }
        for (resourceId in listOf(R.id.search_shortcut, R.id.settings_shortcut, R.id.account_shortcut)) {
            findViewById<View>(resourceId).nextFocusDownId = firstControl
        }
    }

    private fun selectedTabId(): Int = page.tabId

    private fun showCloud() {
        selectPage(Page.CLOUD, R.id.cloud_primary)
        body.addView(cloud.view, FrameLayout.LayoutParams(-1, -1))
        cloud.show()
    }

    private fun showMovies(requestFocus: Boolean = true) = showCatalog(Page.MOVIES, requestFocus)

    private fun showCatalog(targetPage: Page, requestFocus: Boolean = true, query: String = "") {
        selectPage(targetPage, targetPage.tabId)
        val pane = catalogPane(targetPage)
        body.addView(pane.view, FrameLayout.LayoutParams(-1, -1))
        pane.show(requestFocus, catalogOnly = query.isNotBlank(), search = query)
    }

    private fun searchCatalog(query: String) {
        if (page == Page.SAKURA) { showSakura(true, query); return }
        showCatalog(if (page.category != null) page else Page.MOVIES, query = query)
    }

    private fun showSakura(requestFocus: Boolean = true, query: String = "") {
        selectPage(Page.SAKURA, R.id.sakura_tab)
        val pane = sakura ?: SakuraPane(this) { target -> if (page == Page.SAKURA) updateContentFocus(target) }.also { sakura = it }
        body.addView(pane.view, FrameLayout.LayoutParams(-1, -1))
        pane.show(requestFocus, query)
    }

    private fun showVideos() {
        rememberDesktopFocus()
        if (PlaybackTask.returnToShortVideos(this)) homeNavigation.leftDesktop()
        else startActivity(PlaybackActivity.shortVideoIntent(this))
    }

    private fun showSearch() {
        val input = EditText(this).apply {
            hint = "搜索片名"
            setTextColor(WHITE); setHintTextColor(MUTED)
            isSingleLine = true
            imeOptions = EditorInfo.IME_ACTION_SEARCH
            setPadding(dp(24), dp(12), dp(24), dp(12))
        }
        val dialog = AlertDialog.Builder(this).setTitle("搜索${if (page == Page.SAKURA) "樱花动漫" else page.category?.title ?: "电影"}").setView(input)
            .setPositiveButton("搜索") { _, _ -> searchCatalog(input.text.toString().trim()) }
            .setNegativeButton("返回", null).create()
        input.setOnEditorActionListener { _, action, _ ->
            if (action == EditorInfo.IME_ACTION_SEARCH) {
                dialog.dismiss(); searchCatalog(input.text.toString().trim()); true
            } else false
        }
        dialog.show()
        input.requestFocus()
    }

    private fun showAccountInfo() {
        biliAccount.show()
    }

    private fun showLauncherSettings() {
        val entries = mutableListOf("手机遥控与点播", "设为默认桌面", "电视系统设置", "全部应用", "小米桌面")
        val guardAvailable = resources.getBoolean(R.bool.home_guard_available)
        val guardActive = HomeGuardService.connected && HomeGuardService.enabled(this)
        if (guardAvailable) entries += "Home 键兼容：${if (guardActive) "已开启" else "未开启"}"
        AlertDialog.Builder(this).setTitle("桌面设置").setItems(entries.toTypedArray()) { _, which ->
            when (which) {
                0 -> DesktopBridge.showPairing(this)
                1 -> DefaultHomeSetup.request(this)
                2 -> open(Intent(Settings.ACTION_SETTINGS))
                3 -> showApps()
                4 -> openSystemHome()
                else -> {
                    HomeGuardService.setEnabled(this, !guardActive)
                    if (!guardActive && !HomeGuardService.connected) {
                        AlertDialog.Builder(this).setTitle("开启 Home 键兼容")
                            .setMessage(R.string.home_guard_description)
                            .setPositiveButton("前往开启") { _, _ -> open(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)) }
                            .setNegativeButton("取消", null).show()
                    } else message(if (guardActive) "Home 键兼容已关闭" else "Home 键兼容已开启")
                }
            }
        }.setNegativeButton("返回", null).show()
    }

    private fun showApps(requestFocus: Boolean = true) {
        selectPage(Page.APPS, R.id.app_grid)
        val content = column()
        content.addView(label("已安装应用", 26f, WHITE, true), LinearLayout.LayoutParams(-1, dp(48)))
        val grid = GridLayout(this).apply { id = R.id.app_grid; columnCount = 5; setPadding(dp(3), dp(5), dp(3), dp(5)) }
        val scroll = ScrollView(this).apply { isVerticalScrollBarEnabled = false; addView(grid) }
        content.addView(scroll, LinearLayout.LayoutParams(-1, 0, 1f))
        val cardWidth = (resources.displayMetrics.widthPixels / resources.displayMetrics.density - 92f) / 5f - 10f
        apps.forEach { app ->
            val card = column().apply {
                contentDescription = app.label; tag = app.component.flattenToString(); gravity = Gravity.CENTER
                setPadding(dp(10), dp(8), dp(10), dp(8))
                addView(ImageView(this@HomeActivity).apply { setImageDrawable(app.icon); scaleType = ImageView.ScaleType.FIT_CENTER },
                    LinearLayout.LayoutParams(dp(38), dp(38)))
                val title = label(app.label, 13f, WHITE).apply { gravity = Gravity.CENTER; maxLines = 1; ellipsize = TextUtils.TruncateAt.END }
                addView(title, LinearLayout.LayoutParams(-1, dp(28)))
                focusStyle(this, listOf(title))
                nextFocusUpId = R.id.home_tab
                setOnClickListener { open(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setComponent(app.component)) }
            }
            grid.addView(card, GridLayout.LayoutParams().apply {
                width = dp(cardWidth.toInt().coerceAtLeast(100)); height = dp(108); setMargins(dp(3), dp(3), dp(7), dp(7))
            })
        }
        if (apps.isEmpty()) content.addView(label(if (loadingApps) "正在读取应用…" else "暂无可打开的应用", 16f, MUTED))
        body.addView(content)
        if (requestFocus && grid.childCount > 0) grid.getChildAt(0).requestFocus()
        refreshApps()
    }

    private fun refreshApps() {
        if (loadingApps || SystemClock.elapsedRealtime() - lastAppRefresh < 30_000) return
        loadingApps = true
        worker.execute {
            val loaded = try { AppCatalog(packageManager, packageName).load() } catch (failure: RuntimeException) {
                Log.e(TAG, "Application catalog failed", failure); emptyList()
            }
            main.post {
                if (isDestroyed) return@post
                loadingApps = false; lastAppRefresh = SystemClock.elapsedRealtime()
                val changed = apps.map { it.component } != loaded.map { it.component }
                apps = loaded
                if (page == Page.APPS && changed) {
                    val tag = currentFocus?.tag
                    showApps(false)
                    if (tag != null) body.findViewWithTag<View>(tag)?.requestFocus()
                    else body.findViewById<GridLayout>(R.id.app_grid)?.getChildAt(0)?.requestFocus()
                }
                Log.i(TAG, "Catalog ready count=${loaded.size}")
            }
        }
    }

    private fun openSystemHome() {
        if (HomeGuardService.connected && HomeGuardService.enabled(this)) {
            AlertDialog.Builder(this).setTitle("打开小米桌面")
                .setMessage("将暂停 Home 键兼容，可在${getString(R.string.app_name)}的设置中重新开启。")
                .setPositiveButton("暂停并打开") { _, _ -> HomeGuardService.setEnabled(this, false); launchSystemHome() }
                .setNegativeButton("取消", null).show()
        } else launchSystemHome()
    }

    private fun launchSystemHome() {
        val simple = Intent(Intent.ACTION_MAIN).setComponent(ComponentName("com.xiaomi.eetv.litehome", "com.xiaomi.eetv.litehome.Launcher"))
        val info = packageManager.resolveActivity(simple, 0)?.activityInfo
        if (info != null && info.exported && info.permission == null) { open(simple); return }
        val home = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME)
        val resolved = packageManager.resolveActivity(home, 0)?.activityInfo
        if (resolved != null && resolved.packageName != packageName && resolved.packageName != "android") {
            open(Intent(home).setComponent(ComponentName(resolved.packageName, resolved.name)))
        } else {
            val xiaomi = packageManager.getLeanbackLaunchIntentForPackage("com.mitv.tvhome") ?: packageManager.getLaunchIntentForPackage("com.mitv.tvhome")
            if (xiaomi != null) open(xiaomi) else message("未找到系统桌面")
        }
    }

    private fun open(intent: Intent) {
        try { startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)); Log.i(TAG, "Application opened") }
        catch (_: ActivityNotFoundException) { message("这个应用暂时无法打开") }
        catch (_: SecurityException) { message("系统限制了这个入口") }
    }

    private fun focusStyle(view: View, labels: List<TextView>) {
        val normal = rounded(SURFACE, 8)
        val focused = rounded(WHITE, 8)
        view.background = normal
        view.isFocusable = true; view.isFocusableInTouchMode = true; view.isClickable = true
        view.setOnFocusChangeListener { _, active ->
            view.background = if (active) focused else normal
            labels.forEach { it.setTextColor(if (active) BACKGROUND else WHITE) }
        }
    }

    private fun label(value: String, size: Float, color: Int, bold: Boolean = false) = TextView(this).apply {
        text = value; textSize = size; setTextColor(color); gravity = Gravity.CENTER_VERTICAL
        if (bold) typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
    }
    private fun row() = LinearLayout(this).apply { orientation = LinearLayout.HORIZONTAL }
    private fun column() = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
    private fun rounded(color: Int, radius: Int, stroke: Int = Color.TRANSPARENT, strokeWidth: Int = 0) = GradientDrawable().apply {
        setColor(color); cornerRadius = dp(radius).toFloat(); if (strokeWidth > 0) setStroke(dp(strokeWidth), stroke)
    }
    private fun dp(value: Int) = (value * resources.displayMetrics.density + .5f).toInt()
    private fun message(text: String) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()

    companion object {
        private const val TAG = "LaodaLauncher"
        private const val BACKGROUND = 0xFF070C10.toInt()
        private val SURFACE = 0xE62A343D.toInt()
        private val WHITE = Color.rgb(244, 246, 248)
        private val MUTED = Color.rgb(183, 193, 201)
        private val DIM = Color.rgb(128, 143, 153)
    }
}
