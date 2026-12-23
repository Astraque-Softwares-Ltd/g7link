// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.home

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import app.g7link.android.ui.guide.GuideHighlightTarget

/** The keys of the items in Home's list that a "Show me" can jump to. */
internal object HomeKeys {
    const val HEADER = "home_header"
    const val NO_PC = "no_paired_pc_card"
    const val PC_SEND = "pc_send"
    const val PC_CONTROL = "pc_control"
    const val SETUP = "permissions_setup_card"
    const val ACTIVITY = "activity"
    const val SEND_QUEUE = "send_queue"
    const val LOCALSEND = "localsend_card"
}

/**
 * Where a jump to [target] lands in Home's list, whose items have the keys [shown], in order; null when
 * what it would show isn't in the list now, or isn't Home's.
 */
internal fun homeJumpIndex(target: GuideHighlightTarget, shown: List<Any?>): Int? {
    val key = when (target) {
        GuideHighlightTarget.HOME_PAIR_PC -> HomeKeys.HEADER
        // Without a PC, the row that pairs one is highlighted in its place.
        GuideHighlightTarget.HOME_PC_CARD -> if (HomeKeys.NO_PC in shown) HomeKeys.NO_PC else HomeKeys.PC_SEND
        GuideHighlightTarget.HOME_PC_AUDIO -> HomeKeys.PC_CONTROL
        GuideHighlightTarget.HOME_CLIPBOARD_HISTORY, GuideHighlightTarget.HOME_TIMELINE -> HomeKeys.ACTIVITY
        GuideHighlightTarget.HOME_SEND_QUEUE -> HomeKeys.SEND_QUEUE
        GuideHighlightTarget.HOME_SETUP_PERMISSIONS -> HomeKeys.SETUP
        GuideHighlightTarget.HOME_LOCALSEND -> HomeKeys.LOCALSEND
        GuideHighlightTarget.SETTINGS_AWAY,
        GuideHighlightTarget.SETTINGS_NOTIFICATIONS,
        GuideHighlightTarget.SETTINGS_CONTROL,
        GuideHighlightTarget.SETTINGS_BACKGROUND,
        GuideHighlightTarget.SETTINGS_CALLS_CONTACTS,
        GuideHighlightTarget.SETTINGS_PHOTOS_STORAGE,
        GuideHighlightTarget.SETTINGS_CLIPBOARD,
        GuideHighlightTarget.SETTINGS_LOCALSEND,
        GuideHighlightTarget.SETTINGS_DATA_STORAGE,
        -> return null
    }
    return shown.indexOf(key).takeIf { it >= 0 }
}

/**
 * The keys of a list's items, in order, on screen or not; null for an item without one. Noted while the
 * list is put together, so they can't differ from what it holds.
 */
internal class ShownItems {
    var keys: List<Any?> = emptyList()
        private set

    /** Adds [content] to [scope], noting each item's key. */
    fun note(scope: LazyListScope, content: LazyListScope.() -> Unit) {
        val noting = NotingItems(scope)
        noting.content()
        keys = noting.keys
    }
}

/** Passes items on to [scope] as they are, and notes their keys. */
private class NotingItems(private val scope: LazyListScope) : LazyListScope {
    val keys = mutableListOf<Any?>()

    override fun item(key: Any?, contentType: Any?, content: @Composable LazyItemScope.() -> Unit) {
        keys.add(key)
        scope.item(key, contentType, content)
    }

    override fun items(
        count: Int,
        key: ((index: Int) -> Any)?,
        contentType: (index: Int) -> Any?,
        itemContent: @Composable LazyItemScope.(index: Int) -> Unit,
    ) {
        for (index in 0 until count) keys.add(key?.invoke(index))
        scope.items(count, key, contentType, itemContent)
    }
}

/** A [LazyColumn] that keeps the keys of its items in [shown]. */
@Composable
internal fun NotedLazyColumn(
    shown: ShownItems,
    state: LazyListState,
    contentPadding: PaddingValues,
    modifier: Modifier = Modifier,
    content: LazyListScope.() -> Unit,
) {
    LazyColumn(state = state, modifier = modifier, contentPadding = contentPadding) { shown.note(this, content) }
}
