package com.laoda.launcher

import android.os.Parcelable
import android.view.View
import android.widget.HorizontalScrollView
import android.widget.ListView
import android.widget.ScrollView
import java.lang.ref.WeakReference

/** In-memory bookmark of the live desktop. No reload, disk access or animations on restoration. */
class DesktopFocus private constructor(focused: View) {
    private val target = WeakReference(focused)
    private val id = focused.id
    private val tag = focused.tag
    private class Scroll(view: View) {
        val target = WeakReference(view)
        val x = view.scrollX
        val y = view.scrollY
    }
    private class ListPosition(list: ListView) {
        val target = WeakReference(list)
        val selected = list.selectedItemPosition
        val first = list.firstVisiblePosition
        val top = list.getChildAt(0)?.top
        val state: Parcelable? = list.onSaveInstanceState()
        fun restore() {
            val list = target.get()?.takeIf { it.isAttachedToWindow } ?: return
            if (list.selectedItemPosition != selected || list.firstVisiblePosition != first || list.getChildAt(0)?.top != top)
                state?.let { list.onRestoreInstanceState(it) }
        }
    }
    private val scrolls = mutableListOf<Scroll>()
    private val lists = mutableListOf<ListPosition>()
    init {
        var view: View? = focused
        while (view != null) {
            if (view is ScrollView || view is HorizontalScrollView) scrolls += Scroll(view)
            if (view is ListView) lists += ListPosition(view)
            view = view.parent as? View
        }
    }
    fun restore(root: View): Boolean {
        fun usable(view: View?) = view?.takeIf { it.isAttachedToWindow && it.isShown && it.isEnabled && it.isFocusable }
        val view = usable(target.get()) ?: usable(if (id == View.NO_ID) null else root.findViewById<View>(id))
            ?: usable(tag?.let { root.findViewWithTag<View>(it) }) ?: return false
        if (!view.hasFocus() && !view.requestFocus()) return false
        lists.forEach { it.restore() }
        scrolls.forEach { scroll -> scroll.target.get()?.takeIf { it.isAttachedToWindow }?.scrollTo(scroll.x, scroll.y) }
        return true
    }
    companion object {
        fun capture(view: View?): DesktopFocus? = view?.takeIf { it.isAttachedToWindow }?.let { DesktopFocus(it) }
    }
}
