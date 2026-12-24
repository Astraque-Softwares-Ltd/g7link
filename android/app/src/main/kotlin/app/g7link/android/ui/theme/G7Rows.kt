// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.theme

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.text.BasicText
import androidx.compose.ui.graphics.graphicsLayer

/** A group's label: small, muted, sentence case. */
@Composable
fun G7SectionLabel(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = modifier
            .padding(start = 12.dp, end = 12.dp, top = 14.dp, bottom = 4.dp)
            .semantics { heading() },
    )
}

/**
 * A row: a tinted icon, a label (and maybe a line under it), a muted note on the
 * right, and whatever [trailing] adds. At least 48 dp tall, with a 10 dp corner
 * when it highlights. [active] is a mode or session that's on (drawn in the
 * accent); [busy] is an action under way (a spinner, and no second tap).
 */
/** How far a disabled control fades. */
internal const val DISABLED_ALPHA = 0.45f

@Composable
fun G7Row(
    label: String,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    tint: Color = Color.Unspecified,
    sublabel: String? = null,
    note: String? = null,
    enabled: Boolean = true,
    highlighted: Boolean = false,
    role: Role = Role.Button,
    active: Boolean = false,
    busy: Boolean = false,
    onClick: (() -> Unit)? = null,
    trailing: (@Composable RowScope.() -> Unit)? = null,
) {
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(10.dp)
    val activeShown = g7StateFraction(active)
    val highlightShown = g7StateFraction(highlighted && !active)
    val enabledShown = g7StateFraction(enabled)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clip(shape)
            .g7Plate(highlightShown, scheme.surfaceContainerHigh, edge = null, shape)
            .g7Plate(activeShown, scheme.primary.copy(alpha = 0.14f), scheme.primary, shape)
            .then(
                if (onClick != null) {
                    Modifier.clickable(enabled = enabled && !busy, role = role, onClick = onClick)
                } else {
                    Modifier
                },
            )
            .semantics { if (active) selected = true }
            .padding(horizontal = 12.dp, vertical = 6.dp)
            .graphicsLayer { alpha = DISABLED_ALPHA + (1f - DISABLED_ALPHA) * enabledShown.value },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        // The icon sits on the label's first line, however many lines the text takes.
        Row(Modifier.weight(1f), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            if (icon != null) {
                FirstLineIcon(
                    icon = icon,
                    tint = if (tint == Color.Unspecified) scheme.onSurfaceVariant else tint,
                    style = MaterialTheme.typography.bodyLarge,
                )
            }
            Column(Modifier.weight(1f)) {
                val labelIdle = scheme.onSurface
                val labelActive = scheme.primary
                BasicText(
                    label,
                    style = MaterialTheme.typography.bodyLarge,
                    color = { lerp(labelIdle, labelActive, activeShown.value) },
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                if (!sublabel.isNullOrEmpty()) {
                    Text(
                        sublabel,
                        style = MaterialTheme.typography.bodySmall,
                        color = scheme.onSurfaceVariant,
                        maxLines = 3,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
        if (!note.isNullOrEmpty()) {
            Text(
                note,
                style = MaterialTheme.typography.bodyMedium,
                color = scheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (busy) {
            androidx.compose.material3.CircularProgressIndicator(
                modifier = Modifier.size(18.dp),
                strokeWidth = 2.dp,
                color = scheme.primary,
            )
        }
        trailing?.invoke(this)
    }
}

/**
 * A leading icon centred on the first line of text set in [style], for a row
 * whose text can wrap: the row lays it out at the top, and the text beside it
 * starts at the same top.
 */
@Composable
fun FirstLineIcon(icon: ImageVector, tint: Color, style: TextStyle, modifier: Modifier = Modifier, size: Dp = 22.dp) {
    val lineHeight = with(LocalDensity.current) {
        if (style.lineHeight.isSp) style.lineHeight.toDp() else size
    }
    Box(modifier.height(lineHeight), contentAlignment = Alignment.Center) {
        Icon(
            imageVector = icon,
            contentDescription = null,
            tint = tint,
            modifier = Modifier.requiredSize(size),
        )
    }
}

/** A row with a switch; the whole row toggles it. */
@Composable
fun G7SwitchRow(
    label: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    tint: Color = Color.Unspecified,
    sublabel: String? = null,
    enabled: Boolean = true,
    highlighted: Boolean = false,
) {
    G7Row(
        label = label,
        modifier = modifier,
        icon = icon,
        tint = tint,
        sublabel = sublabel,
        enabled = enabled,
        highlighted = highlighted,
        role = Role.Switch,
        onClick = { onCheckedChange(!checked) },
    ) {
        G7Switch(checked = checked, onCheckedChange = null, enabled = enabled)
    }
}

@Composable
fun G7Switch(checked: Boolean, onCheckedChange: ((Boolean) -> Unit)?, enabled: Boolean = true) {
    Switch(checked = checked, onCheckedChange = onCheckedChange, enabled = enabled, colors = g7SwitchColors())
}

/** A small action at the end of a row: Allow, Open, Stop. */
@Composable
fun G7RowAction(
    label: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    accent: Boolean = false,
    enabled: Boolean = true,
) {
    val scheme = MaterialTheme.colorScheme
    Text(
        label,
        style = MaterialTheme.typography.labelLarge,
        color = if (accent) scheme.onPrimary else scheme.onSurface,
        maxLines = 1,
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .background(if (accent) scheme.primary else scheme.surfaceContainer)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 7.dp)
            .then(if (enabled) Modifier else Modifier.alpha(0.45f)),
    )
}
