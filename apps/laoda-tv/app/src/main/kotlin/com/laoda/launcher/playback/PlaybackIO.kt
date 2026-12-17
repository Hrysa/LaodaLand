package com.laoda.launcher.playback

import java.util.concurrent.Executors

/** Serialized progress/history IO, independent from slow source-resolution requests. */
object PlaybackIO {
    private val worker = Executors.newSingleThreadExecutor { task -> Thread({
        android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND); task.run()
    }, "Launcher-Playback-Storage") }
    fun execute(action: () -> Unit) { worker.execute(action) }
    fun <T> read(action: () -> T): T = worker.submit<T> { action() }.get()
}
