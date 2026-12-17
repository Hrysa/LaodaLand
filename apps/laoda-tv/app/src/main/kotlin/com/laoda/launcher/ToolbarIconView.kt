package com.laoda.launcher

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.view.View

/** Small static toolbar icons with no font-glyph or bitmap dependencies. */
class ToolbarIconView(context: Context, private val kind: Kind) : View(context) {
    enum class Kind { SEARCH, SETTINGS, ACCOUNT }
    private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val bounds = RectF()
    var focused = false
        set(value) { field = value; invalidate() }

    override fun onDraw(canvas: Canvas) {
        val scale = minOf(width, height) / 40f
        canvas.save()
        canvas.translate((width - 40 * scale) / 2, (height - 40 * scale) / 2)
        canvas.scale(scale, scale)
        paint.color = if (focused) Color.rgb(7, 12, 16) else Color.rgb(232, 237, 240)
        paint.strokeWidth = 1.8f
        paint.strokeCap = Paint.Cap.ROUND
        paint.style = Paint.Style.STROKE
        when (kind) {
            Kind.SEARCH -> {
                canvas.drawCircle(18f, 18f, 7f, paint)
                canvas.drawLine(23f, 23f, 29f, 29f, paint)
            }
            Kind.SETTINGS -> {
                canvas.drawCircle(20f, 20f, 7f, paint)
                canvas.drawCircle(20f, 20f, 2.5f, paint)
                repeat(8) {
                    canvas.save(); canvas.rotate(it * 45f, 20f, 20f)
                    canvas.drawLine(20f, 10f, 20f, 12.5f, paint); canvas.restore()
                }
            }
            Kind.ACCOUNT -> {
                paint.style = Paint.Style.FILL
                paint.color = if (focused) 0x33070C10 else 0x667C8992
                canvas.drawCircle(20f, 20f, 13f, paint)
                paint.color = if (focused) Color.rgb(7, 12, 16) else Color.rgb(232, 237, 240)
                canvas.drawCircle(20f, 16f, 4f, paint)
                bounds.set(12f, 22f, 28f, 33f)
                canvas.drawOval(bounds, paint)
            }
        }
        paint.alpha = 255
        paint.style = Paint.Style.FILL
        canvas.restore()
    }
}
