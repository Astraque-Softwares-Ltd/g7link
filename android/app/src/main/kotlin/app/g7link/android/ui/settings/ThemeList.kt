// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.settings

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.ui.theme.Appearance
import app.g7link.android.ui.theme.G7Icons
import app.g7link.android.ui.theme.G7SectionLabel
import app.g7link.android.ui.theme.Palettes
import app.g7link.android.ui.theme.ThemeColors
import app.g7link.android.ui.theme.isDark
import app.g7link.android.ui.theme.themeColors

/**
 * The themes: G7, then the palettes from G7 Linux. Each row previews its colors
 * as the mode shows them; picking one only recolors.
 */
@Composable
internal fun ThemeList(appearance: Appearance, onSelect: (String) -> Unit) {
    val systemDark = androidx.compose.foundation.isSystemInDarkTheme()
    fun colorsOf(id: String) = themeColors(id, isDark(appearance.copy(theme = id), systemDark))
    Column(Modifier.selectableGroup()) {
        G7SectionLabel(stringResource(R.string.settings_theme))
        Text(
            stringResource(R.string.settings_theme_note),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 12.dp, end = 12.dp, bottom = 6.dp),
        )
        ThemeRow(
            name = "G7",
            sublabel = stringResource(R.string.theme_g7_sub),
            colors = colorsOf("quiet"),
            selected = appearance.theme == "quiet",
            onClick = { onSelect("quiet") },
        )
        Palettes.families.forEach { family ->
            ThemeRow(
                name = family.name,
                sublabel = stringResource(
                    if (family.light == null) R.string.theme_dark_only else R.string.theme_light_and_dark,
                ),
                colors = colorsOf(family.id),
                selected = appearance.theme == family.id,
                onClick = { onSelect(family.id) },
            )
        }
    }
}

/** A theme: a tile in its ground with its accent and five tints, its name, and a check when it's on. */
@Composable
private fun ThemeRow(name: String, sublabel: String, colors: ThemeColors, selected: Boolean, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(10.dp)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clip(shape)
            .then(if (selected) Modifier.background(scheme.surfaceContainer) else Modifier)
            .selectable(selected = selected, role = Role.RadioButton, onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        val tints = colors.tints
        Column(
            modifier = Modifier
                .size(width = 76.dp, height = 40.dp)
                .clip(RoundedCornerShape(8.dp))
                .background(colors.palette.surface)
                .border(1.dp, scheme.outlineVariant, RoundedCornerShape(8.dp))
                .padding(horizontal = 8.dp, vertical = 6.dp),
            verticalArrangement = Arrangement.SpaceBetween,
        ) {
            Box(
                Modifier
                    .size(width = 34.dp, height = 6.dp)
                    .background(colors.palette.primary, RoundedCornerShape(3.dp)),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(3.dp)) {
                listOf(tints.blue, tints.green, tints.amber, tints.red, tints.pink).forEach { dot ->
                    Box(Modifier.size(7.dp).background(dot, CircleShape))
                }
            }
        }
        Column(Modifier.weight(1f)) {
            Text(name, style = MaterialTheme.typography.bodyLarge, color = scheme.onSurface)
            Text(sublabel, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
        }
        Icon(
            G7Icons.check,
            contentDescription = null,
            tint = scheme.primary,
            modifier = Modifier.size(18.dp).alpha(if (selected) 1f else 0f),
        )
    }
}
