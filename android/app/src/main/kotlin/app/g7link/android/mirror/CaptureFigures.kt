// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.mirror

import android.os.SystemClock
import app.g7link.core.SoundCaptureFigures
import app.g7link.core.SoundVia

/**
 * How capturing the phone's sound goes, in numbers: whether it came in time and
 * how loud it was, never the sound itself. For one thread.
 */
internal class CaptureFigures(private val clock: () -> Long = SystemClock::elapsedRealtime) {
    /** Packets read so far. */
    var packets = 0
        private set
    private var readGaps = 0
    private var readGapMaxMs = 0L
    private var peak = 0
    private var fullScale = 0L

    /** A packet of 16-bit samples was read; [startedMs] is when its read began. */
    fun packet(startedMs: Long, pcm: ByteArray) {
        val tookMs = clock() - startedMs
        packets++
        // The first one waits for the capture to begin.
        if (tookMs > GAP_MS && packets > 1) {
            readGaps++
            readGapMaxMs = maxOf(readGapMaxMs, tookMs)
        }
        var at = 0
        while (at + 1 < pcm.size) {
            val sample = (pcm[at + 1].toInt() shl 8) or (pcm[at].toInt() and 0xff)
            val height = if (sample < 0) -sample else sample
            if (height > peak) peak = height
            if (height >= FULL_SCALE) fullScale++
            at += 2
        }
    }

    fun snapshot(via: SoundVia) = SoundCaptureFigures(
        via = via,
        packets = packets.toUInt(),
        readGaps = readGaps.toUInt(),
        readGapMaxMs = readGapMaxMs.coerceAtMost(Int.MAX_VALUE.toLong()).toUInt(),
        peak = peak.toUShort(),
        fullScale = fullScale.coerceAtMost(UInt.MAX_VALUE.toLong()).toUInt(),
    )

    private companion object {
        /** A packet holds 10 ms, so reading one should take about that long. */
        const val GAP_MS = 30L
        /** The top of the range, or next to it: louder sound would be cut off here. */
        const val FULL_SCALE = 32_700
    }
}
