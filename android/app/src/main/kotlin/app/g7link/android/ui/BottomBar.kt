// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.ui.theme.G7Icons

internal enum class Tab(@param:StringRes val label: Int) {
    Home(R.string.home_title),
    Guide(R.string.home_guide_title),
    Settings(R.string.settings_title),
}

/** Solid for the tab that's open, an outline for the others. */
private fun Tab.icon(open: Boolean): ImageVector = when (this) {
    Tab.Home -> if (open) G7Icons.homeSolid else G7Icons.home
    Tab.Guide -> if (open) G7Icons.guideSolid else G7Icons.guide
    Tab.Settings -> if (open) G7Icons.settingsSolid else G7Icons.settings
}

@Composable
internal fun G7BottomBar(selectedTab: Tab, onSelectTab: (Tab) -> Unit, modifier: Modifier = Modifier) {
    val scheme = MaterialTheme.colorScheme
    val line = scheme.outlineVariant
    androidx.compose.foundation.layout.Row(
        modifier = modifier
            .fillMaxWidth()
            .background(scheme.background)
            .drawBehind { drawRect(line, size = androidx.compose.ui.geometry.Size(size.width, 1.dp.toPx())) }
            .windowInsetsPadding(androidx.compose.foundation.layout.WindowInsets.navigationBars)
            .padding(top = 6.dp, bottom = 6.dp)
            .selectableGroup(),
    ) {
        Tab.entries.forEach { item ->
            val selected = item == selectedTab
            androidx.compose.foundation.layout.Column(
                modifier = Modifier
                    .weight(1f)
                    .selectable(selected, interactionSource = null, indication = null, role = Role.Tab) { onSelectTab(item) }
                    .padding(vertical = 6.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(3.dp),
            ) {
                Icon(
                    imageVector = item.icon(selected),
                    contentDescription = null,
                    tint = if (selected) scheme.primary else scheme.onSurfaceVariant,
                    modifier = Modifier.size(22.dp),
                )
                Text(
                    stringResource(item.label),
                    style = MaterialTheme.typography.labelMedium,
                    fontWeight = if (selected) FontWeight.SemiBold else null,
                    color = if (selected) scheme.onSurface else scheme.onSurfaceVariant,
                    maxLines = 1,
                )
            }
        }
    }
}
