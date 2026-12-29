// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.agents

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import app.g7link.android.R
import app.g7link.android.core.Core
import app.g7link.android.core.OpenTranscript
import app.g7link.android.core.agentReadEarlier
import app.g7link.android.core.agentReadSteps
import app.g7link.android.core.agentShorten
import app.g7link.android.ui.theme.G7Icons
import app.g7link.core.AgentRow
import app.g7link.core.AgentThreadState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** How long a row waits for its steps before it opens without them. */
private const val OPEN_WAIT_MS = 250L

/** What a transcript's screen reads as its reader goes: the exchanges before the oldest here, and the steps behind a row. */
@Stable
internal class TranscriptReader(private val core: Core, private val open: OpenTranscript, private val scope: CoroutineScope) {
    var loadingEarlier by mutableStateOf(false)
        private set

    val loadEarlier: () -> Unit = {
        if (!loadingEarlier) {
            loadingEarlier = true
            scope.launch {
                try {
                    core.agentReadEarlier(open)
                } finally {
                    loadingEarlier = false
                }
            }
        }
    }

    /**
     * A tap on the row [key] of [rows]: it opens or closes ([turn]). The steps
     * it was shown without are read first, and it doesn't wait for them long.
     */
    fun toggle(rows: List<AgentRow>, key: String, isOpen: Boolean, turn: ((Set<String>) -> Set<String>) -> Unit) {
        val behind = StepsBehind.of(rows, key)
        when {
            behind.itself -> scope.launch { read(behind) }
            isOpen -> turn { it - key }
            behind.runs.isEmpty() -> turn { it + key }
            else -> scope.launch {
                val reading = launch { read(behind) }
                withTimeoutOrNull(OPEN_WAIT_MS) { reading.join() }
                turn { it + key }
            }
        }
    }

    private suspend fun read(behind: StepsBehind) {
        // One that can't be read is said once.
        for (run in behind.runs) if (!core.agentReadSteps(open, run)) break
    }
}

/**
 * Leaves the steps out of a transcript again whenever it got a good deal longer, but for the rows in
 * [openKeys]. Only while [list] shows its end: nothing goes from under who reads further up.
 */
@Composable
internal fun KeepShort(core: Core, open: OpenTranscript, items: Int, state: AgentThreadState?, openKeys: Set<String>, list: LazyListState) {
    val keys by rememberUpdatedState(openKeys)
    val now by rememberUpdatedState(state)
    val steps by rememberUpdatedState(items / STEP)
    LaunchedEffect(open, list) {
        snapshotFlow { steps.takeIf { it * STEP >= Transcript.LONG && !list.canScrollForward && !list.isScrollInProgress } }
            .collect { long -> if (long != null) now?.let { core.agentShorten(open, it, keys) } }
    }
}

private const val STEP = 100

/** Stands for the steps left out before the ones under it: a tap brings them in. */
@Composable
internal fun LeftOutRow(row: AgentRow, loading: Boolean, actions: RowActions) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 34.dp)
            .clip(RoundedCornerShape(6.dp))
            .clickable(enabled = !loading, role = Role.Button) { actions.toggle(row.key) },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Spacer(Modifier.width(GUTTER + 4.dp))
        Box(Modifier.size(GLYPH), contentAlignment = Alignment.Center) {
            if (loading) {
                CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 2.dp)
            } else {
                Icon(G7Icons.history, contentDescription = null, tint = muted, modifier = Modifier.size(GLYPH))
            }
        }
        Spacer(Modifier.width(8.dp))
        Text(stringResource(R.string.agents_steps_earlier), style = MaterialTheme.typography.bodyMedium, color = muted, maxLines = 1)
    }
}
