package com.laoda.launcher.playback

import org.json.JSONArray
import org.json.JSONObject

internal data class PlaybackChoice(val id: String, val label: String, val available: Boolean = true, val selected: Boolean = false)

internal fun List<PlaybackChoice>.asCompanionChoices() = JSONArray(map { choice ->
    JSONObject().put("id", choice.id).put("label", choice.label)
        .put("available", choice.available).put("selected", choice.selected)
})

internal object PlaybackSpeeds {
    val values = listOf(0.5f, 0.75f, 1f, 1.25f, 1.5f, 1.75f, 2f)
    fun label(speed: Float) = "${speed.toString().removeSuffix(".0")}×"
}
