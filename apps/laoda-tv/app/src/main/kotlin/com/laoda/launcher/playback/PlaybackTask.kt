package com.laoda.launcher.playback

import android.app.Activity
import android.app.ActivityManager
import com.laoda.launcher.companion.CompanionFailure
import org.json.JSONObject
import java.lang.ref.WeakReference

/** Main thread only. Returning raises an existing, live task; it never launches another Activity. */
object PlaybackTask {
    private var retained = WeakReference<PlaybackActivity>(null)

    fun attach(activity: PlaybackActivity) { retained = WeakReference(activity) }
    fun detach(activity: PlaybackActivity) {
        if (retained.get() === activity) retained.clear()
    }
    fun isCurrent(request: PlaybackRequest): Boolean = retained.get()?.takeUnless { it.isFinishing || it.isDestroyed }
        ?.matchesSource(request) == true
    fun isInTask(taskId: Int): Boolean = retained.get()?.takeUnless { it.isFinishing || it.isDestroyed }?.taskId == taskId
    fun returnToShortVideos(home: Activity): Boolean = retained.get()?.isShortVideoMode == true && returnToPlayer(home)

    internal fun foregroundActivity(): PlaybackActivity? = retained.get()?.takeIf { it.acceptsCompanionControl }
    internal fun companionStatus(): JSONObject = JSONObject().put("playback", foregroundActivity()?.companionSnapshot() ?: JSONObject.NULL)
    internal fun companionControl(input: JSONObject): JSONObject {
        val activity = foregroundActivity() ?: throw CompanionFailure("电视当前没有在播放视频")
        activity.companionControl(input)
        return companionStatus()
    }

    @Suppress("DEPRECATION") // RecentTaskInfo.id is also available on Android 9; taskId requires API 29.
    fun returnToPlayer(home: Activity): Boolean {
        val activity = retained.get()?.takeUnless { it.isFinishing || it.isDestroyed } ?: return false
        if (activity.taskId == home.taskId) return false
        return try {
            val manager = home.getSystemService(ActivityManager::class.java)
            val task = manager.appTasks.firstOrNull { it.taskInfo?.id == activity.taskId } ?: return false
            task.moveToFront()
            true
        } catch (_: RuntimeException) { false }
    }
}
