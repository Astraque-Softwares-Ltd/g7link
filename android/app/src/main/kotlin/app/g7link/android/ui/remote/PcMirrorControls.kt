// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.remote

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.ui.theme.G7Keycap
import app.g7link.android.ui.theme.LocalG7Look
import kotlin.math.roundToInt

/** How wide the space beside the picture has to be to hold the controls. */
internal val MIN_RAIL_WIDTH = 72.dp

/** A column of full-screen controls in the space beside the picture. */
@Composable
internal fun FullScreenRail(width: Dp, modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = modifier
            .fillMaxHeight()
            .width(width)
            // Taps between the buttons stay here instead of reaching the picture.
            .pointerInput(Unit) { detectTapGestures { } }
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 6.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
        content = content,
    )
}

/** A key on a full-screen rail: the remote's keycap, dark over the black beside the picture. */
@Composable
internal fun RailButton(
    label: String,
    haptics: (TrackpadHaptic) -> Unit,
    selected: Boolean = false,
    enabled: Boolean = true,
    description: String = label,
    onClick: () -> Unit,
) {
    G7Keycap(
        onClick = {
            haptics(TrackpadHaptic.Key)
            onClick()
        },
        selected = selected,
        enabled = enabled,
        corner = 11.dp,
        edge = 4.dp,
        contentDescription = description,
        contentPadding = PaddingValues(horizontal = 4.dp),
        modifier = Modifier.fillMaxWidth().heightIn(min = RAIL_KEY_HEIGHT),
    ) {
        Text(
            label,
            style = MaterialTheme.typography.labelMedium,
            textAlign = TextAlign.Center,
            maxLines = 2,
        )
    }
}

/**
 * The theme's dark variant, for what sits over the black of full screen (its
 * rails, its bar, its typing input): dark keys and fields however the phone is set.
 */
@Composable
internal fun MirrorDarkTheme(content: @Composable () -> Unit) {
    val look = LocalG7Look.current
    val base = MaterialTheme.colorScheme
    val p = look.deep.palette
    val scheme = remember(look, base) {
        base.copy(
            primary = p.primary,
            onPrimary = p.onPrimary,
            primaryContainer = p.primaryContainer,
            onPrimaryContainer = p.onPrimaryContainer,
            secondary = p.primary,
            onSecondary = p.onPrimary,
            secondaryContainer = p.secondaryContainer,
            onSecondaryContainer = p.onSecondaryContainer,
            background = look.deepGround,
            onBackground = p.onSurface,
            surface = p.surface,
            onSurface = p.onSurface,
            surfaceVariant = p.surfaceContainerHigh,
            onSurfaceVariant = p.onSurfaceVariant,
            surfaceContainerLowest = p.surface,
            surfaceContainerLow = p.surfaceContainerLow,
            surfaceContainer = p.surfaceContainer,
            surfaceContainerHigh = p.surfaceContainerHigh,
            surfaceContainerHighest = p.surfaceContainerHighest,
            outline = p.outline,
            outlineVariant = p.outlineVariant,
            error = look.deep.error,
        )
    }
    CompositionLocalProvider(LocalG7Look provides look.copy(tints = look.deep.tints)) {
        MaterialTheme(colorScheme = scheme, shapes = MaterialTheme.shapes, typography = MaterialTheme.typography) {
            CompositionLocalProvider(LocalContentColor provides p.onSurface, content = content)
        }
    }
}

/** A round button in a corner of the portrait picture: the zoom chip, full screen. */
@Composable
internal fun PictureButton(
    description: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    round: Boolean = false,
    content: @Composable () -> Unit,
) {
    Box(
        modifier = modifier
            .padding(6.dp)
            .heightIn(min = 44.dp)
            .widthIn(min = 44.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = description }
            .padding(4.dp),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                .height(36.dp)
                .widthIn(min = 36.dp)
                .background(Color.Black.copy(alpha = 0.66f), RoundedCornerShape(18.dp))
                .padding(horizontal = if (round) 0.dp else 13.dp),
            contentAlignment = Alignment.Center,
        ) {
            content()
        }
    }
}

/** A button in the slim full-screen bar. */
@Composable
internal fun BarButton(label: String, selected: Boolean = false, description: String = label, onClick: () -> Unit) {
    TextButton(
        onClick = onClick,
        colors = ButtonDefaults.textButtonColors(
            contentColor = if (selected) MaterialTheme.colorScheme.primary else Color.White,
        ),
        contentPadding = PaddingValues(horizontal = 10.dp, vertical = 6.dp),
        modifier = Modifier
            .height(36.dp)
            .semantics {
                contentDescription = description
                this.selected = selected
            },
    ) {
        Text(label, style = MaterialTheme.typography.labelLarge, maxLines = 1)
    }
}

/** The Screen tab's More: the picture's quality and, for a developer, the stats line. */
@Composable
internal fun MoreMenu(
    expanded: Boolean,
    onDismiss: () -> Unit,
    dataSaver: Boolean,
    onDataSaver: (Boolean) -> Unit,
    developer: Boolean,
    showStats: Boolean,
    onShowStats: (Boolean) -> Unit,
) {
    DropdownMenu(expanded = expanded, onDismissRequest = onDismiss) {
        DropdownMenuItem(
            text = { Text(stringResource(R.string.pc_mirror_quality_sharp)) },
            onClick = {
                onDataSaver(false)
                onDismiss()
            },
            trailingIcon = { RadioButton(selected = !dataSaver, onClick = null) },
        )
        DropdownMenuItem(
            text = { Text(stringResource(R.string.pc_mirror_quality_saver)) },
            onClick = {
                onDataSaver(true)
                onDismiss()
            },
            trailingIcon = { RadioButton(selected = dataSaver, onClick = null) },
        )
        if (developer) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.pc_mirror_show_stats)) },
                onClick = { onShowStats(!showStats) },
                trailingIcon = { Switch(checked = showStats, onCheckedChange = null) },
            )
        }
    }
}

/** The portrait keys under the picture, as tall as the remote's mouse buttons. */
internal val ACTION_KEY_HEIGHT = 48.dp

/** The keys on the full-screen rails: 44 dp to touch, over their edge. */
private val RAIL_KEY_HEIGHT = 48.dp

/** At most [fraction] of the height on offer, however tall the content. */
internal fun Modifier.atMostFractionOfHeight(fraction: Float): Modifier = layout { measurable, constraints ->
    val most = if (constraints.hasBoundedHeight) {
        (constraints.maxHeight * fraction).roundToInt().coerceAtLeast(constraints.minHeight)
    } else {
        constraints.maxHeight
    }
    val placeable = measurable.measure(constraints.copy(maxHeight = most))
    layout(placeable.width, placeable.height) { placeable.place(0, 0) }
}
