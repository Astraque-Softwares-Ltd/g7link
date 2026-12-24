// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.mirror

import app.g7link.core.SoundCaptureFigures
import app.g7link.core.SoundVia
import org.junit.Assert.assertEquals
import org.junit.Test

class CaptureFiguresTest {
    private var nowMs = 1_000L
    private val figures = CaptureFigures { nowMs }

    /** Reads a packet, which takes [tookMs]. */
    private fun read(tookMs: Long, vararg samples: Int) {
        val startedMs = nowMs
        nowMs += tookMs
        val pcm = ByteArray(samples.size * 2)
        samples.forEachIndexed { i, sample ->
            pcm[i * 2] = sample.toByte()
            pcm[i * 2 + 1] = (sample shr 8).toByte()
        }
        figures.packet(startedMs, pcm)
    }

    @Test
    fun readsThatTookTooLongAreCounted() {
        for (tookMs in longArrayOf(10, 10, 45, 10)) read(tookMs, 0, 0)
        assertEquals(
            SoundCaptureFigures(SoundVia.HELPER_APPS, packets = 4u, readGaps = 1u, readGapMaxMs = 45u, peak = 0u, fullScale = 0u),
            figures.snapshot(SoundVia.HELPER_APPS),
        )
    }

    @Test
    fun waitingForTheCaptureToBeginIsNoGap() {
        read(400, 0)
        read(30, 0)
        assertEquals(0u, figures.snapshot(SoundVia.PLAYBACK).readGaps)
        assertEquals(0u, figures.snapshot(SoundVia.PLAYBACK).readGapMaxMs)
    }

    @Test
    fun loudnessIsTheHighestSampleEitherWay() {
        read(10, 5, -300, 299)
        assertEquals(300, figures.snapshot(SoundVia.PLAYBACK).peak.toInt())
        assertEquals(0u, figures.snapshot(SoundVia.PLAYBACK).fullScale)
        read(10, 32_767, 32_699, 0)
        assertEquals(32_767, figures.snapshot(SoundVia.PLAYBACK).peak.toInt())
        assertEquals(1u, figures.snapshot(SoundVia.PLAYBACK).fullScale)
        read(10, -32_768, -32_700)
        assertEquals(32_768, figures.snapshot(SoundVia.PLAYBACK).peak.toInt())
        assertEquals(3u, figures.snapshot(SoundVia.PLAYBACK).fullScale)
    }
}
