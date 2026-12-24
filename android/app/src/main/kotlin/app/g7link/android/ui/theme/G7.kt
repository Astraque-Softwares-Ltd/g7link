// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.theme

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import kotlinx.coroutines.launch

/** The G7 mark in the accent color, with nothing behind it. */
@Composable
fun G7Mark(modifier: Modifier = Modifier, large: Boolean = false) {
    Icon(
        G7Icons.mark,
        contentDescription = stringResource(R.string.app_name),
        tint = MaterialTheme.colorScheme.primary,
        modifier = modifier.size(if (large) 48.dp else 24.dp),
    )
}

/** The screen's one primary action: full width, lavender. */
@Composable
fun G7PrimaryButton(label: String, onClick: () -> Unit, modifier: Modifier = Modifier, enabled: Boolean = true) {
    val scheme = MaterialTheme.colorScheme
    Box(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(scheme.primary)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(14.dp)
            .then(if (enabled) Modifier else Modifier.alpha(0.45f)),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, style = MaterialTheme.typography.titleSmall, color = scheme.onPrimary, maxLines = 1)
    }
}

/**
 * A raised, quiet button: clicks, keys, secondary actions. [selected] is a
 * mode that's on, drawn in the accent so it reads at a glance;
 * [onLongClick] is a second action on a hold.
 */
@Composable
fun G7RaisedButton(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    selected: Boolean = false,
    onLongClick: (() -> Unit)? = null,
) {
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(10.dp)
    val selectedShown = g7StateFraction(selected)
    val enabledShown = g7StateFraction(enabled)
    val labelIdle = scheme.onSurfaceVariant
    val labelSelected = scheme.primary
    Box(
        modifier = modifier
            .heightIn(min = 48.dp)
            .clip(shape)
            .g7Plate(
                selectedShown,
                scheme.primary.copy(alpha = 0.18f),
                scheme.primary,
                shape,
                under = scheme.surfaceContainer,
            )
            .combinedClickable(enabled = enabled, role = Role.Button, onLongClick = onLongClick, onClick = onClick)
            .semantics { this.selected = selected }
            .padding(horizontal = 8.dp, vertical = 12.dp)
            .graphicsLayer { alpha = DISABLED_ALPHA + (1f - DISABLED_ALPHA) * enabledShown.value },
        contentAlignment = Alignment.Center,
    ) {
        BasicText(
            label,
            style = MaterialTheme.typography.labelLarge,
            color = { lerp(labelIdle, labelSelected, selectedShown.value) },
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** A bare icon button in a tint, for toolbars. */
@Composable
fun G7IconButton(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    tint: Color = Color.Unspecified,
    enabled: Boolean = true,
    filled: Boolean = false,
    selected: Boolean = false,
) {
    val scheme = MaterialTheme.colorScheme
    val description = contentDescription
    val shape = RoundedCornerShape(10.dp)
    val selectedShown = g7StateFraction(selected)
    val enabledShown = g7StateFraction(enabled)
    Box(
        modifier = modifier
            .heightIn(min = 48.dp)
            .clip(shape)
            // A mode that's on: the accent, so it reads at a glance.
            .g7Plate(
                selectedShown,
                scheme.primary.copy(alpha = 0.18f),
                scheme.primary,
                shape,
                under = if (filled) scheme.surfaceContainer else Color.Transparent,
            )
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics {
                this.contentDescription = description
                this.selected = selected
            }
            .padding(12.dp)
            .graphicsLayer { alpha = DISABLED_ALPHA + (1f - DISABLED_ALPHA) * enabledShown.value },
        contentAlignment = Alignment.Center,
    ) {
        // The accent icon fades in over the plain one, so the change is drawn, not recomposed.
        Icon(
            imageVector = icon,
            contentDescription = null,
            tint = if (tint == Color.Unspecified) scheme.onSurface else tint,
            modifier = Modifier.size(22.dp).graphicsLayer { alpha = 1f - selectedShown.value },
        )
        Icon(
            imageVector = icon,
            contentDescription = null,
            tint = scheme.primary,
            modifier = Modifier.size(22.dp).graphicsLayer { alpha = selectedShown.value },
        )
    }
}

/**
 * A sub-screen's header: Back, the title, and a muted note after it. With
 * [onNoteClick] the whole title row opens something about the note, and a
 * chevron after it says so.
 */
@Composable
fun G7Header(
    title: String,
    onBack: (() -> Unit)?,
    modifier: Modifier = Modifier,
    note: String? = null,
    noteColor: Color = Color.Unspecified,
    onNoteClick: (() -> Unit)? = null,
    trailing: (@Composable RowScope.() -> Unit)? = null,
) {
    Row(
        modifier = modifier.fillMaxWidth().padding(start = 4.dp, end = 8.dp, top = 4.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (onBack != null) {
            G7IconButton(
                icon = G7Icons.back,
                contentDescription = stringResource(R.string.action_back),
                onClick = onBack,
            )
        } else {
            Box(Modifier.size(8.dp))
        }
        val tappable = if (onNoteClick != null) {
            Modifier
                .heightIn(min = 48.dp)
                .clip(RoundedCornerShape(10.dp))
                .clickable(role = Role.Button, onClick = onNoteClick)
                .padding(horizontal = 4.dp)
        } else {
            Modifier
        }
        Row(
            modifier = Modifier.weight(1f).then(tappable),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                title,
                style = MaterialTheme.typography.titleMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false),
            )
            val shownColor = if (noteColor == Color.Unspecified) MaterialTheme.colorScheme.onSurfaceVariant else noteColor
            if (!note.isNullOrEmpty()) {
                Text(
                    note,
                    style = MaterialTheme.typography.labelMedium,
                    color = shownColor,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    // Room for the chevron after it.
                    modifier = if (onNoteClick != null) Modifier.weight(1f, fill = false) else Modifier,
                )
            }
            if (onNoteClick != null) {
                Icon(
                    imageVector = G7Icons.chevronDown,
                    contentDescription = null,
                    tint = shownColor,
                    modifier = Modifier.size(16.dp),
                )
            }
        }
        trailing?.invoke(this)
    }
}

/** Text tabs: the picked one sits on the selection fill. */
@Composable
fun <T> G7Tabs(
    options: List<Pair<T, String>>,
    selected: T,
    onSelect: (T) -> Unit,
    modifier: Modifier = Modifier,
) {
    val scheme = MaterialTheme.colorScheme
    val reducedMotion = LocalReducedMotion.current
    val selectedIndex = options.indexOfFirst { it.first == selected }
    // Where each tab sits (left, width), written as they're placed: the indicator slides between them.
    val spans = remember(options.size) { FloatArray(options.size * 2) }
    var placed by remember { mutableIntStateOf(0) }
    val indicatorLeft = remember { Animatable(0f) }
    val indicatorWidth = remember { Animatable(0f) }
    LaunchedEffect(selectedIndex, placed) {
        if (selectedIndex < 0 || placed == 0) return@LaunchedEffect
        val left = spans[selectedIndex * 2]
        val width = spans[selectedIndex * 2 + 1]
        if (reducedMotion || indicatorWidth.value == 0f) {
            indicatorLeft.snapTo(left)
            indicatorWidth.snapTo(width)
        } else {
            launch { indicatorLeft.animateTo(left, G7Motion.follow()) }
            indicatorWidth.animateTo(width, G7Motion.follow())
        }
    }
    val fill = scheme.primary.copy(alpha = 0.18f)
    val edge = scheme.primary
    Row(
        modifier = modifier
            .horizontalScroll(rememberScrollState())
            .drawWithCache {
                val radius = 8.dp.toPx()
                val edgeWidth = 1.dp.toPx()
                val stroke = Stroke(width = edgeWidth)
                onDrawBehind {
                    val width = indicatorWidth.value
                    if (selectedIndex >= 0 && width > 0f) {
                        val left = indicatorLeft.value
                        drawRoundRect(fill, Offset(left, 0f), Size(width, size.height), CornerRadius(radius))
                        val inset = edgeWidth / 2f
                        drawRoundRect(
                            edge,
                            Offset(left + inset, inset),
                            Size(width - edgeWidth, size.height - edgeWidth),
                            CornerRadius(radius - inset),
                            style = stroke,
                        )
                    }
                }
            },
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        val labelIdle = scheme.onSurfaceVariant
        val labelSelected = scheme.primary
        options.forEachIndexed { index, (value, label) ->
            val isSelected = value == selected
            val selectedShown = g7StateFraction(isSelected)
            BasicText(
                label,
                style = MaterialTheme.typography.labelLarge,
                color = { lerp(labelIdle, labelSelected, selectedShown.value) },
                maxLines = 1,
                modifier = Modifier
                    .onPlaced { coordinates ->
                        val left = coordinates.positionInParent().x
                        val width = coordinates.size.width.toFloat()
                        if (index * 2 + 1 < spans.size &&
                            (spans[index * 2] != left || spans[index * 2 + 1] != width)
                        ) {
                            spans[index * 2] = left
                            spans[index * 2 + 1] = width
                            placed++
                        }
                    }
                    .clip(RoundedCornerShape(8.dp))
                    .clickable(role = Role.Tab) { onSelect(value) }
                    .semantics { this.selected = isSelected; role = Role.Tab }
                    .padding(horizontal = 12.dp, vertical = 8.dp),
            )
        }
    }
}

/**
 * A flat slider: a thin track filled in [tint] up to a small round thumb, like
 * G7's own bars, in place of Material's thick two-part track and bar thumb.
 */
@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
fun G7Slider(
    value: Float,
    onValueChange: (Float) -> Unit,
    modifier: Modifier = Modifier,
    valueRange: ClosedFloatingPointRange<Float> = 0f..1f,
    onValueChangeFinished: (() -> Unit)? = null,
    tint: Color = MaterialTheme.colorScheme.primary,
    trackColor: Color = MaterialTheme.colorScheme.surfaceContainerHigh,
    enabled: Boolean = true,
) {
    androidx.compose.material3.Slider(
        value = value,
        onValueChange = onValueChange,
        modifier = modifier,
        enabled = enabled,
        valueRange = valueRange,
        onValueChangeFinished = onValueChangeFinished,
        thumb = {
            Box(Modifier.size(14.dp).clip(RoundedCornerShape(7.dp)).background(tint))
        },
        track = { state ->
            val span = (state.valueRange.endInclusive - state.valueRange.start).takeIf { it > 0f } ?: 1f
            val fraction = ((state.value - state.valueRange.start) / span).coerceIn(0f, 1f)
            androidx.compose.foundation.Canvas(Modifier.fillMaxWidth().heightIn(min = 6.dp)) {
                val height = 6.dp.toPx()
                val top = (size.height - height) / 2f
                val radius = androidx.compose.ui.geometry.CornerRadius(height / 2f, height / 2f)
                drawRoundRect(
                    color = trackColor,
                    topLeft = androidx.compose.ui.geometry.Offset(0f, top),
                    size = androidx.compose.ui.geometry.Size(size.width, height),
                    cornerRadius = radius,
                )
                drawRoundRect(
                    color = tint,
                    topLeft = androidx.compose.ui.geometry.Offset(0f, top),
                    size = androidx.compose.ui.geometry.Size(size.width * fraction, height),
                    cornerRadius = radius,
                )
            }
        },
    )
}

/** A dot in a status color, before a line of status text. */
@Composable
fun G7StatusDot(color: Color, modifier: Modifier = Modifier) {
    Box(modifier.size(6.dp).clip(RoundedCornerShape(3.dp)).background(color))
}
