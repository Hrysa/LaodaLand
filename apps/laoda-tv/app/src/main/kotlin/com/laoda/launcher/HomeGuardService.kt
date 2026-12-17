package com.laoda.launcher

import android.accessibilityservice.AccessibilityService
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.accessibility.AccessibilityEvent

/** OEM Home fallback. No window contents, key filtering, polling, or network access. */
class HomeGuardService : AccessibilityService() {
    private val handler = Handler(Looper.getMainLooper())
    private val returnHome = Runnable {
        if (!enabled(this)) return@Runnable
        try {
            startActivity(Intent(this, HomeActivity::class.java)
                .setAction(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP))
            Log.i(TAG, "Returned from stock Home")
        } catch (failure: RuntimeException) {
            Log.w(TAG, "Home return failed", failure)
        }
    }

    override fun onServiceConnected() {
        connected = true
        Log.i(TAG, "Home compatibility connected")
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (event == null || event.eventType != AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED || !enabled(this)) return
        val component = "${event.packageName}/${event.className}"
        if (component !in STOCK_HOMES) return
        handler.removeCallbacks(returnHome)
        handler.postDelayed(returnHome, 80)
    }

    override fun onInterrupt() { handler.removeCallbacks(returnHome) }
    override fun onDestroy() {
        connected = false
        handler.removeCallbacksAndMessages(null)
        super.onDestroy()
    }

    companion object {
        private const val TAG = "LaodaHomeGuard"
        @Volatile var connected = false
            private set
        private val STOCK_HOMES = setOf(
            "com.mitv.tvhome/com.mitv.tvhome.MainActivityUserMode",
            "com.mitv.tvhome/com.mitv.tvhome.MainActivity",
            "com.mitv.tvhome/com.mitv.tvhome.SimplyMainActivity",
            "com.xiaomi.eetv.litehome/com.xiaomi.eetv.litehome.Launcher"
        )
        fun enabled(context: Context) = context.getSharedPreferences("home_compat", Context.MODE_PRIVATE).getBoolean("enabled", true)
        fun setEnabled(context: Context, value: Boolean) {
            context.getSharedPreferences("home_compat", Context.MODE_PRIVATE).edit().putBoolean("enabled", value).apply()
        }
    }
}
