// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.marks

import androidx.annotation.DrawableRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.g7link.android.core.Device
import app.g7link.android.ui.theme.G7Mark

/** What stands for a PC: its distro's mark, Tux for another Linux, or nothing of its own. */
internal sealed interface PcMarkKind {
    data class Distro(val mark: DistroMark) : PcMarkKind

    data object Tux : PcMarkKind

    data object None : PcMarkKind
}

private const val LINUX = "linux"

/**
 * A Linux PC's distribution mark; Tux for a Linux PC whose `distro` is unlisted or not sent (a
 * record from before marks); nothing for any other PC, or none.
 */
internal fun pcMarkKind(os: String?, distro: String?): PcMarkKind = when {
    os != LINUX -> PcMarkKind.None
    else -> DistroMark.of(distro)?.let { PcMarkKind.Distro(it) } ?: PcMarkKind.Tux
}

/**
 * A Linux PC's system as its status line shows it, "Ubuntu 26.04.1 LTS": its `os_ver` up to the
 * kernel's " (", which the PC appends and the core may have cut short. Null for another PC, or
 * when nothing comes before the kernel.
 */
internal fun pcOsLabel(os: String, osVersion: String): String? {
    if (os != LINUX) return null
    val text = osVersion.trim()
    val label = if (text.startsWith('(')) "" else text.substringBefore(" (")
    return label.trim().takeIf { it.isNotEmpty() }
}

/** The neutral behind a mark whose theme has no file of its own (plans/device-marks.md, section 4). */
internal enum class MarkPlate(val color: Color) {
    /** Under a light-theme file shown on a dark theme. */
    LIGHT(Color(0xFFFFFFFF)),

    /** Under a dark-theme file shown on a light theme. */
    DARK(Color(0xFF1D1D1F)),
}

/** The file to draw, and the plate it needs, if any. */
internal data class MarkPick(@DrawableRes val drawable: Int, val plate: MarkPlate?)

/**
 * [slot]'s file for the theme on screen as it is; when that theme has none, the other theme's file
 * on the plate it was made for. Null only for a slot with no file at all.
 */
internal fun pickMark(slot: MarkSlot, dark: Boolean): MarkPick? {
    slot.drawable(dark)?.let { return MarkPick(it, plate = null) }
    val other = slot.drawable(!dark) ?: return null
    return MarkPick(other, plate = if (dark) MarkPlate.LIGHT else MarkPlate.DARK)
}

/** A plate's padding on each side, as a fraction of the mark's height. */
private const val PLATE_PADDING = 1f / 8

/** A plate's corner radius, as a fraction of the plate's height. */
private const val PLATE_RADIUS = 1f / 4

/** Offline: the mark and its plate, never tinted. */
private const val DIMMED_ALPHA = 0.4f

/** A mark's drawn width and height and its plate's padding, in dp. */
internal data class MarkFit(val width: Float, val height: Float, val padding: Float) {
    val plateHeight: Float get() = height + 2 * padding
}

/**
 * A mark [aspect] wide for each unit high, and its plate when it has one, fitted in [height] ×
 * [maxWidth] keeping its aspect: the plate stays inside the box, so a mark takes the same room on
 * either theme.
 */
internal fun fitMark(aspect: Float, height: Float, maxWidth: Float, plate: Boolean): MarkFit {
    val pad = if (plate) PLATE_PADDING else 0f
    val markHeight = minOf(height / (1 + 2 * pad), maxWidth / (aspect + 2 * pad))
    return MarkFit(width = markHeight * aspect, height = markHeight, padding = markHeight * pad)
}

/**
 * [pc]'s distribution mark, Tux for another Linux PC, or the G7 mark for no PC or one that isn't
 * Linux: untinted, its symbol when it has one and its wordmark otherwise, fitted in [height] ×
 * [maxWidth]. [dimmed] (offline) draws it, plate and all, at 40% opacity.
 */
@Composable
internal fun PcMark(
    pc: Device?,
    modifier: Modifier = Modifier,
    height: Dp = 24.dp,
    maxWidth: Dp = height * 3,
    dimmed: Boolean = false,
    contentDescription: String? = null,
) {
    val mark = when (val kind = pcMarkKind(pc?.os, pc?.distro)) {
        is PcMarkKind.Distro -> kind.mark
        PcMarkKind.Tux -> DistroMark.TUX
        PcMarkKind.None -> null
    }
    val slot = mark?.let { it.symbol ?: it.wordmark }
    val pick = slot?.let { pickMark(it, dark = MaterialTheme.colorScheme.surface.luminance() < 0.5f) }
    if (slot == null || pick == null) {
        G7Mark(modifier.size(height))
        return
    }
    val plate = pick.plate
    val fit = fitMark(slot.aspect, height.value, maxWidth.value, plate = plate != null)
    Box(
        modifier
            .then(if (dimmed) Modifier.alpha(DIMMED_ALPHA) else Modifier)
            .then(
                if (plate != null) {
                    Modifier.background(plate.color, RoundedCornerShape((fit.plateHeight * PLATE_RADIUS).dp))
                } else {
                    Modifier
                },
            )
            .padding(fit.padding.dp),
        contentAlignment = Alignment.Center,
    ) {
        Image(
            painterResource(pick.drawable),
            contentDescription = contentDescription,
            modifier = Modifier.size(fit.width.dp, fit.height.dp),
        )
    }
}
