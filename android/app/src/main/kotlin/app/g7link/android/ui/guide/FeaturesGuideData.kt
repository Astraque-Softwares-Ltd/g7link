// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.guide

import android.content.Context
import androidx.annotation.StringRes
import app.g7link.android.R
import app.g7link.android.core.CoreState

/**
 * High-level area filter tabs on the Features Guide screen.
 */
enum class FeatureArea(
    val id: String,
    @StringRes val labelRes: Int,
) {
    All("all", R.string.guide_area_all),
    NotificationsCalls("notifications_calls", R.string.guide_area_notifications_calls),
    Messages("messages", R.string.guide_area_messages),
    ClipboardFiles("clipboard_files", R.string.guide_area_clipboard_files),
    MirroringCamera("mirroring_camera", R.string.guide_area_mirroring_camera),
    InputControl("input_control", R.string.guide_area_input_control),
    PowerNetwork("power_network", R.string.guide_area_power_network),
}

/**
 * In-app destinations that "Show me" can navigate to, scroll into view, and pulse-highlight.
 */
enum class GuideHighlightTarget {
    HOME_PAIR_PC,
    HOME_PC_CARD,
    HOME_PC_AUDIO,
    HOME_CLIPBOARD_HISTORY,
    HOME_TIMELINE,
    HOME_SEND_QUEUE,
    HOME_SETUP_PERMISSIONS,
    HOME_LOCALSEND,
    SETTINGS_AWAY,
    SETTINGS_NOTIFICATIONS,
    SETTINGS_CONTROL,
    SETTINGS_BACKGROUND,
    SETTINGS_CALLS_CONTACTS,
    SETTINGS_PHOTOS_STORAGE,
    SETTINGS_CLIPBOARD,
    SETTINGS_LOCALSEND,
    SETTINGS_DATA_STORAGE,
}

/**
 * Quick action to grant a missing permission or enable a missing capability directly from a feature card.
 */
enum class GuideFixAction(
    @StringRes val buttonLabelRes: Int,
) {
    GRANT_NOTIFICATIONS(R.string.guide_fix_grant),
    GRANT_BATTERY(R.string.guide_fix_allow),
    GRANT_CALLS(R.string.guide_fix_grant),
    GRANT_SMS_CONTACTS(R.string.guide_fix_grant),
    GRANT_PHOTOS(R.string.guide_fix_grant),
    GRANT_STORAGE(R.string.guide_fix_grant),
    OPEN_ACCESSIBILITY(R.string.guide_fix_enable),
    ENABLE_ELEVATED(R.string.guide_fix_enable),
    ENABLE_DND(R.string.guide_fix_grant),
    ENABLE_WRITE_SETTINGS(R.string.guide_fix_grant),
    PAIR_PC(R.string.guide_fix_pair),
}

/**
 * Live availability badge shown on each feature card.
 */
sealed interface FeatureLiveBadge {
    @get:StringRes
    val labelRes: Int

    data object Available : FeatureLiveBadge {
        override val labelRes: Int = R.string.guide_badge_available
    }

    data class NeedsPermission(
        @StringRes val permissionNameRes: Int,
    ) : FeatureLiveBadge {
        override val labelRes: Int = R.string.guide_badge_needs_permission
    }

    data class NeedsPowerLevel(
        @StringRes val levelNameRes: Int,
    ) : FeatureLiveBadge {
        override val labelRes: Int = R.string.guide_badge_needs_power
    }

    data object ConnectPcToCheck : FeatureLiveBadge {
        override val labelRes: Int = R.string.guide_badge_connect_pc
    }
}

/**
 * Complete documentation and live-status metadata for one feature in the Features Guide.
 */
@androidx.compose.runtime.Immutable
data class FeatureGuideEntry(
    val id: String,
    val area: FeatureArea,
    @StringRes val titleRes: Int,
    @StringRes val summaryRes: Int,
    val keywords: List<String>,
    @StringRes val whereTextRes: Int,
    val showMeTarget: GuideHighlightTarget?,
    val externalStepResIds: List<Int> = emptyList(),
    @StringRes val needsSummaryRes: Int,
    val whatYouNeedResIds: List<Int>,
    val stepByStepPhoneResIds: List<Int>,
    val stepByStepPcResIds: List<Int>,
    val optionsExplainedResIds: List<Int>,
    @StringRes val dataAndPrivacyRes: Int,
    @StringRes val limitsRes: Int,
    val evaluateBadge: (CoreState) -> FeatureLiveBadge,
    val evaluateFixAction: (CoreState) -> GuideFixAction?,
)

/**
 * Full catalog of G7 Link features for the Android Features Guide.
 */
object FeaturesGuideCatalog {
    val entries: List<FeatureGuideEntry> =
        notificationGuides + clipboardFileGuides + mirroringCameraGuides + inputPowerGuides

    fun filter(
        context: Context,
        area: FeatureArea,
        searchQuery: String,
    ): List<FeatureGuideEntry> {
        val q = searchQuery.trim().lowercase()
        return entries.filter { entry ->
            val matchesArea = area == FeatureArea.All || entry.area == area
            val matchesQuery = q.isEmpty() ||
                context.getString(entry.titleRes).lowercase().contains(q) ||
                context.getString(entry.summaryRes).lowercase().contains(q) ||
                context.getString(entry.whereTextRes).lowercase().contains(q) ||
                context.getString(entry.needsSummaryRes).lowercase().contains(q) ||
                entry.keywords.any { it.lowercase().contains(q) }
            matchesArea && matchesQuery
        }
    }

    fun filter(
        area: FeatureArea,
        searchQuery: String,
    ): List<FeatureGuideEntry> {
        val q = searchQuery.trim().lowercase()
        return entries.filter { entry ->
            val matchesArea = area == FeatureArea.All || entry.area == area
            val matchesQuery = q.isEmpty() ||
                entry.id.lowercase().contains(q) ||
                entry.keywords.any { it.lowercase().contains(q) }
            matchesArea && matchesQuery
        }
    }
}
