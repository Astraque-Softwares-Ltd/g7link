// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.guide

import app.g7link.android.R

/** Controlling the PC, its power and the network, in the order the guide lists them. */
internal val inputPowerGuides: List<FeatureGuideEntry> = listOf(
    // 20. Control PC
    FeatureGuideEntry(
        id = "control_pc_remote",
        area = FeatureArea.InputControl,
        titleRes = R.string.guide_remote_title,
        summaryRes = R.string.guide_remote_summary,
        keywords = listOf("control pc", "touchpad", "trackpad", "mouse", "keyboard", "air mouse", "presentation", "laser", "remote", "dictate"),
        whereTextRes = R.string.guide_remote_where,
        showMeTarget = GuideHighlightTarget.HOME_PC_CARD,
        needsSummaryRes = R.string.guide_remote_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_remote_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_remote_phone_1,
            R.string.guide_remote_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_remote_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_remote_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_remote_privacy,
        limitsRes = R.string.guide_remote_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 21. Assist
    FeatureGuideEntry(
        id = "control_phone_from_pc",
        area = FeatureArea.InputControl,
        titleRes = R.string.guide_assist_title,
        summaryRes = R.string.guide_assist_summary,
        keywords = listOf("assist", "accessibility", "input", "type from pc", "mouse", "keyboard", "control from pc"),
        whereTextRes = R.string.guide_assist_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_CONTROL,
        needsSummaryRes = R.string.guide_assist_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_assist_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_assist_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_assist_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_assist_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_assist_privacy,
        limitsRes = R.string.guide_assist_limits,
        evaluateBadge = { state ->
            if (!state.inputAccess && !state.elevated) {
                FeatureLiveBadge.NeedsPowerLevel(R.string.guide_req_assist_or_elevated)
            } else if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            if (!state.inputAccess && !state.elevated) GuideFixAction.OPEN_ACCESSIBILITY else null
        },
    ),

    // 22. Elevated
    FeatureGuideEntry(
        id = "elevated_mode",
        area = FeatureArea.InputControl,
        titleRes = R.string.guide_elevated_title,
        summaryRes = R.string.guide_elevated_summary,
        keywords = listOf("elevated", "wireless debugging", "adb", "shizuku", "power level", "background clipboard"),
        whereTextRes = R.string.guide_elevated_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_CONTROL,
        needsSummaryRes = R.string.guide_elevated_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_elevated_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_elevated_phone_1,
            R.string.guide_elevated_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_elevated_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_elevated_opt_1,
            R.string.guide_elevated_opt_2,
        ),
        dataAndPrivacyRes = R.string.guide_elevated_privacy,
        limitsRes = R.string.guide_elevated_limits,
        evaluateBadge = { state ->
            if (!state.elevated) {
                FeatureLiveBadge.NeedsPowerLevel(R.string.guide_req_elevated)
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            if (!state.elevated) GuideFixAction.ENABLE_ELEVATED else null
        },
    ),

    // 23. Deck
    FeatureGuideEntry(
        id = "deck_control_surface",
        area = FeatureArea.InputControl,
        titleRes = R.string.guide_deck_title,
        summaryRes = R.string.guide_deck_summary,
        keywords = listOf("deck", "stream deck", "macros", "shortcuts", "cpu", "ram", "gauges", "buttons"),
        whereTextRes = R.string.guide_deck_where,
        showMeTarget = GuideHighlightTarget.HOME_PC_CARD,
        needsSummaryRes = R.string.guide_deck_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_deck_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_deck_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_deck_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_deck_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_deck_privacy,
        limitsRes = R.string.guide_deck_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 24. Desk Mode
    FeatureGuideEntry(
        id = "desk_mode",
        area = FeatureArea.InputControl,
        titleRes = R.string.guide_desk_title,
        summaryRes = R.string.guide_desk_summary,
        keywords = listOf("desk mode", "desk clock", "standby", "clock", "oled", "nightstand", "always on"),
        whereTextRes = R.string.guide_desk_where,
        showMeTarget = GuideHighlightTarget.HOME_PC_CARD,
        needsSummaryRes = R.string.guide_desk_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_desk_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_desk_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_desk_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_desk_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_desk_privacy,
        limitsRes = R.string.guide_desk_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 25. Wake PC
    FeatureGuideEntry(
        id = "ring_lock_sleep_wake",
        area = FeatureArea.PowerNetwork,
        titleRes = R.string.guide_wake_title,
        summaryRes = R.string.guide_wake_summary,
        keywords = listOf("wake pc", "wake", "wol", "wake on lan", "power"),
        whereTextRes = R.string.guide_wake_where,
        showMeTarget = GuideHighlightTarget.HOME_PC_CARD,
        needsSummaryRes = R.string.guide_wake_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_wake_need_1,
            R.string.guide_wake_need_2,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_wake_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_wake_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_wake_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_wake_privacy,
        limitsRes = R.string.guide_wake_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 26. Quick actions
    FeatureGuideEntry(
        id = "phone_quick_toggles",
        area = FeatureArea.PowerNetwork,
        titleRes = R.string.guide_quick_title,
        summaryRes = R.string.guide_quick_summary,
        keywords = listOf("quick actions", "toggles", "ring", "lock", "sleep", "dnd", "do not disturb", "flashlight", "brightness", "widget"),
        whereTextRes = R.string.guide_quick_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_CONTROL,
        needsSummaryRes = R.string.guide_quick_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_quick_need_1,
            R.string.guide_quick_need_2,
            R.string.guide_quick_need_3,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_quick_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_quick_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_quick_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_quick_privacy,
        limitsRes = R.string.guide_quick_limits,
        evaluateBadge = { state ->
            if (!state.dndAccess) {
                FeatureLiveBadge.NeedsPermission(R.string.guide_req_dnd)
            } else if (!state.writeSettingsAccess && !state.elevated) {
                FeatureLiveBadge.NeedsPermission(R.string.guide_req_write_settings)
            } else if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            when {
                !state.dndAccess -> GuideFixAction.ENABLE_DND
                !state.writeSettingsAccess && !state.elevated -> GuideFixAction.ENABLE_WRITE_SETTINGS
                else -> null
            }
        },
    ),

    // 27. Connect over mobile data
    FeatureGuideEntry(
        id = "away_mode_and_usb",
        area = FeatureArea.PowerNetwork,
        titleRes = R.string.guide_away_title,
        summaryRes = R.string.guide_away_summary,
        keywords = listOf("connect over mobile data", "mobile data", "lte", "5g", "relay", "usb", "tethering", "adb", "network"),
        whereTextRes = R.string.guide_away_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_AWAY,
        needsSummaryRes = R.string.guide_away_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_away_need_1,
            R.string.guide_away_need_2,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_away_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_away_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_away_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_away_privacy,
        limitsRes = R.string.guide_away_limits,
        evaluateBadge = { state ->
            if (!state.backgroundUnrestricted) {
                FeatureLiveBadge.NeedsPermission(R.string.guide_req_unrestricted_battery)
            } else if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            if (!state.backgroundUnrestricted) GuideFixAction.GRANT_BATTERY else null
        },
    ),

    // 28. Connection Doctor
    FeatureGuideEntry(
        id = "connection_doctor",
        area = FeatureArea.PowerNetwork,
        titleRes = R.string.guide_doctor_title,
        summaryRes = R.string.guide_doctor_summary,
        keywords = listOf("connection doctor", "battery", "background", "companion", "ble", "diagnostics", "troubleshooting"),
        whereTextRes = R.string.guide_doctor_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_BACKGROUND,
        needsSummaryRes = R.string.guide_doctor_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_doctor_need_1,
            R.string.guide_doctor_need_2,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_doctor_phone_1,
            R.string.guide_doctor_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_doctor_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_doctor_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_doctor_privacy,
        limitsRes = R.string.guide_doctor_limits,
        evaluateBadge = { state ->
            if (!state.backgroundUnrestricted) {
                FeatureLiveBadge.NeedsPermission(R.string.guide_req_unrestricted_battery)
            } else if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            if (!state.backgroundUnrestricted) GuideFixAction.GRANT_BATTERY else null
        },
    ),
)
