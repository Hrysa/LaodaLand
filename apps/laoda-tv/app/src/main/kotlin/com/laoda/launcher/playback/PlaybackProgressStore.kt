package com.laoda.launcher.playback

import android.content.Context
import android.util.AtomicFile
import org.json.JSONObject
import java.io.File

/** Local progress plus original-source history. No resolved media URLs or credentials. Worker only. */
class PlaybackProgressStore(context: Context, name: String = "playback-progress") {
    private val file = AtomicFile(File(context.noBackupFilesDir, "$name.json"))
    private fun data(): JSONObject = try { JSONObject(String(file.readFully(), Charsets.UTF_8)) }
        catch (_: java.io.FileNotFoundException) { JSONObject() }
    fun read(request: PlaybackRequest): Long = if (!request.storesProgress) 0 else synchronized(lock) { runCatching { PlaybackHistory.resume(data(), request) }.getOrDefault(0) }
    fun history(): List<PlaybackRecord> = synchronized(lock) { PlaybackHistory.records(data()) }
    fun clear() = synchronized(lock) { file.delete() }
    fun write(request: PlaybackRequest, position: Long, duration: Long, recordHistory: Boolean = false, preview: Boolean = false) = synchronized(lock) {
        if (position < 0 || !request.storesProgress) return@synchronized
        val data = PlaybackHistory.update(data(), request, position, duration, System.currentTimeMillis(), recordHistory, preview)
        val stream = file.startWrite()
        try { stream.write(data.toString().toByteArray(Charsets.UTF_8)); file.finishWrite(stream) }
        catch (error: Exception) { file.failWrite(stream); throw error }
    }
    companion object { private val lock = Any() }
}
