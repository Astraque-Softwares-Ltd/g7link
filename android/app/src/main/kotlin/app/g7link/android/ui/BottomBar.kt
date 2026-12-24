// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.ui.theme.g7StateFraction
import androidx.compose.ui.graphics.graphicsLayer

internal enum class Tab { Home, Guide, Settings }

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
        listOf(
            Triple(Tab.Home, app.g7link.android.ui.theme.G7Icons.home, R.string.home_title),
            Triple(Tab.Guide, app.g7link.android.ui.theme.G7Icons.guide, R.string.home_guide_title),
            Triple(Tab.Settings, app.g7link.android.ui.theme.G7Icons.settings, R.string.settings_title),
        ).forEach { (item, icon, label) ->
            val selected = item == selectedTab
            androidx.compose.foundation.layout.Column(
                modifier = Modifier
                    .weight(1f)
                    .selectable(selected = selected, role = Role.Tab) { onSelectTab(item) }
                    .padding(vertical = 6.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = androidx.compose.foundation.layout.Arrangement.spacedBy(3.dp),
            ) {
                // The tab's colors change as it's drawn, not recomposed.
                val selectedShown = g7StateFraction(selected)
                Box {
                    Icon(
                        imageVector = icon,
                        contentDescription = null,
                        tint = scheme.onSurfaceVariant,
                        modifier = Modifier.size(22.dp).graphicsLayer { alpha = 1f - selectedShown.value },
                    )
                    Icon(
                        imageVector = icon,
                        contentDescription = null,
                        tint = scheme.primary,
                        modifier = Modifier.size(22.dp).graphicsLayer { alpha = selectedShown.value },
                    )
                }
                val labelIdle = scheme.onSurfaceVariant
                val labelSelected = scheme.onSurface
                androidx.compose.foundation.text.BasicText(
                    stringResource(label),
                    style = MaterialTheme.typography.labelMedium,
                    color = { androidx.compose.ui.graphics.lerp(labelIdle, labelSelected, selectedShown.value) },
                    maxLines = 1,
                )
            }
        }
    }
}
