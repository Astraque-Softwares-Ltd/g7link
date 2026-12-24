// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.theme

import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color

/**
 * G7's "Quiet Tool" colors (docs/design-language.md in G7 Linux): charcoal grounds,
 * one lavender accent, and icons drawn in their own tints. Palettes map theirs onto
 * the same roles (see [toThemeColors]).
 */
object G7Colors {
    val darkPalette = Palette(
        primary = Color(0xFFB292D0),
        onPrimary = Color(0xFF18181B),
        primaryContainer = Color(0xFF2B2B30),
        onPrimaryContainer = Color(0xFFF2F2F3),
        secondaryContainer = Color(0xFF2B2B30),
        onSecondaryContainer = Color(0xFFF2F2F3),
        surface = Color(0xFF18181B),
        surfaceContainerLow = Color(0xFF18181B),
        surfaceContainer = Color(0xFF222226),
        surfaceContainerHigh = Color(0xFF2B2B30),
        surfaceContainerHighest = Color(0xFF303035),
        onSurface = Color(0xFFF2F2F3),
        onSurfaceVariant = Color(0xFFA1A1A8),
        outline = Color(0xFF6F6F78),
        outlineVariant = Color(0xFF303035),
    )

    val lightPalette = Palette(
        primary = Color(0xFF7D5CA9),
        onPrimary = Color(0xFFFAFAFB),
        primaryContainer = Color(0xFFE9E9ED),
        onPrimaryContainer = Color(0xFF1C1C1F),
        secondaryContainer = Color(0xFFE9E9ED),
        onSecondaryContainer = Color(0xFF1C1C1F),
        surface = Color(0xFFFAFAFB),
        surfaceContainerLow = Color(0xFFFAFAFB),
        surfaceContainer = Color(0xFFF1F1F3),
        surfaceContainerHigh = Color(0xFFE9E9ED),
        surfaceContainerHighest = Color(0xFFE4E4E9),
        onSurface = Color(0xFF1C1C1F),
        onSurfaceVariant = Color(0xFF5F5F67),
        outline = Color(0xFF7A7A83),
        outlineVariant = Color(0xFFDCDCE1),
    )

    val darkError = Color(0xFFE5736F)
    val lightError = Color(0xFFA4230F)

    /** The camera and desk screens sit on a deeper ground. */
    val deepGround = Color(0xFF0E0E10)
}

/** The icon tints. Each feature keeps its color wherever it appears. */
@Immutable
data class G7Tints(
    val blue: Color,
    val teal: Color,
    val coral: Color,
    val pink: Color,
    val amber: Color,
    val green: Color,
    val red: Color,
    val lavender: Color,
    val muted: Color,
) {
    companion object {
        // Read from the generated tokens (AgentPalette.kt), so these can't drift from
        // docs/design/tokens.json again. Getters, not fields: G7TintTokens builds G7Tints,
        // so a field here would make the two objects' initialisation depend on each other.
        val dark: G7Tints get() = G7TintTokens.dark
        val light: G7Tints get() = G7TintTokens.light
    }
}

/** The active theme's tints: G7's own, or a palette's. */
@Composable
fun g7Tints(): G7Tints = LocalG7Look.current.tints
