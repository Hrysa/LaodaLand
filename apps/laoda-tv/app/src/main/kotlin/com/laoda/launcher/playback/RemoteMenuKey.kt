package com.laoda.launcher.playback

import android.util.Log
import android.os.Build
import android.os.SystemClock
import android.view.KeyEvent
import android.view.ViewConfiguration

object RemoteMenuMapping {
    // Captured from this TV's Xiaomi Bluetooth voice remote: EV_KEY KEY_COMPOSE / HID 0x00070065.
    fun matches(keyCode: Int, scanCode: Int, vendor: Int, product: Int): Boolean = keyCode == 82 ||
        (scanCode == 127 && vendor == 0x2717 && product == 0x32b8)
    // Actual MiTV forwarding: canceled DOWN+UP, MENU=82, scan=0, each event has zero elapsed time.
    // The working legacy MainActivity handles MENU on DOWN without rejecting this system marker.
    fun isMiTvProxy(model: String, keyCode: Int, scanCode: Int, canceled: Boolean, elapsed: Long): Boolean =
        model.startsWith("MiTV", true) && keyCode == 82 && scanCode == 0 && canceled && elapsed == 0L
}

/** Shared across screens so a duplicated firmware event cannot open then immediately close history. */
class MenuGestureGate {
    private var last = -1L
    fun accept(time: Long): Boolean {
        if (last >= 0 && time - last in 0L until 250L) return false
        last = time; return true
    }
}

/** Device-scoped physical binding alongside Android's ordinary MENU key. No system keymap changes. */
object RemoteMenuKey {
    private val gate = MenuGestureGate()
    fun matches(event: KeyEvent): Boolean {
        if (event.keyCode == KeyEvent.KEYCODE_MENU) return true
        if (event.scanCode != 127) return false
        val device = event.device ?: return false
        return RemoteMenuMapping.matches(event.keyCode, event.scanCode, device.vendorId, device.productId)
    }
    fun shortRelease(event: KeyEvent, press: MenuPress, screen: String): Boolean {
        var accepted = false
        val proxy = RemoteMenuMapping.isMiTvProxy(Build.MODEL, event.keyCode, event.scanCode, event.isCanceled, event.eventTime - event.downTime)
        if (proxy) {
            press.reset()
            accepted = event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0 && !event.isLongPress
        } else {
            if (event.action == KeyEvent.ACTION_DOWN) press.down(event.eventTime, event.repeatCount, event.isLongPress)
            else if (event.action == KeyEvent.ACTION_UP) accepted = press.release(event.eventTime, event.isCanceled, ViewConfiguration.getLongPressTimeout())
        }
        if (accepted) accepted = gate.accept(SystemClock.uptimeMillis())
        // Key metadata only: no characters, device addresses, titles or playback URLs.
        if (event.action == KeyEvent.ACTION_UP || event.repeatCount <= 1) Log.i("LaodaRemoteMenu",
            "screen=$screen action=${event.action} code=${event.keyCode} scan=${event.scanCode} repeat=${event.repeatCount} " +
                "elapsed=${event.eventTime - event.downTime} canceled=${event.isCanceled} flags=${event.flags} device=${event.deviceId} proxy=$proxy short=$accepted")
        return accepted
    }
}
