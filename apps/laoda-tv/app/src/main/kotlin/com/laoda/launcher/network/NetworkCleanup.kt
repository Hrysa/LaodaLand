package com.laoda.launcher.network

import java.util.concurrent.Executors

/** Android 9 can write TLS close_notify during disconnect; never close network sockets on main. */
object NetworkCleanup {
    private val workers = Executors.newFixedThreadPool(2) { task -> Thread({
        android.os.Process.setThreadPriority(android.os.Process.THREAD_PRIORITY_BACKGROUND); task.run()
    }, "Launcher-Network-Cleanup") }
    fun execute(action: () -> Unit) { workers.execute { try { action() } catch (_: Exception) { /* Best-effort cleanup only. */ } } }
}
