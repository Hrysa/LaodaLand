package com.laoda.launcher.playback

import android.content.Context
import android.util.Log
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.ForwardingAudioSink
import java.nio.ByteBuffer

@androidx.annotation.OptIn(UnstableApi::class)
internal class OpeningAudioRenderers(context: Context) : DefaultRenderersFactory(context) {
    @Volatile private var openingOutputAllowed = false

    init { setEnableDecoderFallback(true) }

    fun allowOpeningOutput() { openingOutputAllowed = true }

    override fun buildAudioSink(context: Context, enableFloatOutput: Boolean, enableAudioOutputPlaybackParams: Boolean): AudioSink? {
        val sink = super.buildAudioSink(context, enableFloatOutput, enableAudioOutputPlaybackParams) ?: return null
        return object : ForwardingAudioSink(sink) {
            private var reportedOpening = false

            override fun handleBuffer(buffer: ByteBuffer, presentationTimeUs: Long, encodedAccessUnitCount: Int): Boolean {
                // Media3 retries the untouched buffer after the video renders its first frame.
                if (!openingOutputAllowed) return false
                if (!reportedOpening && buffer.hasRemaining()) {
                    reportedOpening = true
                    Log.i("LaodaPlayback", "First audio buffer submitted")
                }
                return super.handleBuffer(buffer, presentationTimeUs, encodedAccessUnitCount)
            }
        }
    }
}
