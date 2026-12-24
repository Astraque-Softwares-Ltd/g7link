// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.remote

import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.width

/**
 * Fitted video rectangle inside a container of `(containerWidth, containerHeight)`,
 * accounting for letterbox (top/bottom bars) or pillarbox (left/right bars) offsets.
 */
data class VideoViewportRect(
    val left: Float,
    val top: Float,
    val width: Float,
    val height: Float,
) {
    val right: Float get() = left + width
    val bottom: Float get() = top + height

    fun contains(x: Float, y: Float): Boolean =
        x >= left && x <= right && y >= top && y <= bottom
}

/**
 * Pure coordinate and orientation math for the PC screen viewer (`PcMirrorView`),
 * shared between the live composable and unit tests in `RemoteMathTest`.
 */
object PcMirrorMath {
    private const val DEFAULT_ASPECT = 16f / 9f

    /**
     * Computes the exact fitted video rectangle inside a container of `(containerWidth, containerHeight)`
     * while preserving `videoAspect` (`width / height`), letterboxing or pillarboxing as needed.
     */
    fun computeVideoViewport(
        containerWidth: Float,
        containerHeight: Float,
        videoAspect: Float,
    ): VideoViewportRect {
        val cw = containerWidth.coerceAtLeast(1f)
        val ch = containerHeight.coerceAtLeast(1f)
        val aspect = if (videoAspect.isFinite() && videoAspect > 0f) videoAspect else DEFAULT_ASPECT
        val containerAspect = cw / ch

        return if (containerAspect >= aspect) {
            // Container is wider than the video: pillarbox (bars on left and right).
            val fittedHeight = ch
            val fittedWidth = (ch * aspect).coerceAtMost(cw)
            val left = (cw - fittedWidth) * 0.5f
            VideoViewportRect(
                left = left,
                top = 0f,
                width = fittedWidth,
                height = fittedHeight,
            )
        } else {
            // Container is taller than the video: letterbox (bars on top and bottom).
            val fittedWidth = cw
            val fittedHeight = (cw / aspect).coerceAtMost(ch)
            val top = (ch - fittedHeight) * 0.5f
            VideoViewportRect(
                left = 0f,
                top = top,
                width = fittedWidth,
                height = fittedHeight,
            )
        }
    }

    /**
     * Maps a touch point `(touchX, touchY)` in container pixel coordinates into normalized
     * PC desktop coordinates in `[0f, 1f]`, accounting for letterbox or pillarbox bars.
     *
     * When `clampOutside` is `false` and the point falls in the black letterbox/pillarbox bars,
     * returns `null` so an initial tap on a black bar does not click the edge of the PC screen.
     */
    fun mapTouchToNormalized(
        touchX: Float,
        touchY: Float,
        viewport: VideoViewportRect,
        clampOutside: Boolean = true,
    ): Pair<Float, Float>? {
        if (!clampOutside && !viewport.contains(touchX, touchY)) {
            return null
        }
        val vw = viewport.width.coerceAtLeast(1f)
        val vh = viewport.height.coerceAtLeast(1f)
        val nx = ((touchX - viewport.left) / vw).coerceIn(0f, 1f)
        val ny = ((touchY - viewport.top) / vh).coerceIn(0f, 1f)
        return Pair(nx, ny)
    }

    /**
     * Convenience overload that computes the fitted viewport for `(containerWidth, containerHeight)`
     * and maps `(touchX, touchY)` to normalized PC coordinates in `[0f, 1f]`.
     */
    fun mapTouchToNormalized(
        touchX: Float,
        touchY: Float,
        containerWidth: Float,
        containerHeight: Float,
        videoAspect: Float,
        clampOutside: Boolean = true,
    ): Pair<Float, Float>? {
        val viewport = computeVideoViewport(containerWidth, containerHeight, videoAspect)
        return mapTouchToNormalized(touchX, touchY, viewport, clampOutside)
    }

    fun isPhysicalLandscape(degrees: Int): Boolean =
        degrees in 60..120 || degrees in 240..300

    fun isPhysicalPortrait(degrees: Int): Boolean =
        (degrees in 0..30) || (degrees in 330..359) || (degrees in 150..210)

    fun shouldAutoEnterFullScreen(
        sensorDegrees: Int,
        autoRotateEnabled: Boolean,
        isFullScreen: Boolean,
        suppressWhileInLandscape: Boolean,
    ): Boolean =
        autoRotateEnabled &&
            !isFullScreen &&
            !suppressWhileInLandscape &&
            isPhysicalLandscape(sensorDegrees)

    fun shouldAutoExitFullScreen(
        sensorDegrees: Int,
        autoRotateEnabled: Boolean,
        isFullScreen: Boolean,
        enteredViaButton: Boolean,
        sawPhysicalLandscapeSinceEnter: Boolean,
    ): Boolean =
        autoRotateEnabled &&
            isFullScreen &&
            (!enteredViaButton || sawPhysicalLandscapeSinceEnter) &&
            isPhysicalPortrait(sensorDegrees)
}
