// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.guide

import app.g7link.android.R

/** Notifications, calls and messages, in the order the guide lists them. */
internal val notificationGuides: List<FeatureGuideEntry> = listOf(
    // 1. Notifications
    FeatureGuideEntry(
        id = "notification_mirroring",
        area = FeatureArea.NotificationsCalls,
        titleRes = R.string.guide_notif_title,
        summaryRes = R.string.guide_notif_summary,
        keywords = listOf("notifications", "alerts", "reply", "dismiss", "mirror", "toast"),
        whereTextRes = R.string.guide_notif_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_NOTIFICATIONS,
        needsSummaryRes = R.string.guide_notif_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_notif_need_1,
            R.string.guide_notif_need_2,
            R.string.guide_notif_need_3,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_notif_phone_1,
            R.string.guide_notif_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_notif_pc_1,
            R.string.guide_notif_pc_2,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_notif_opt_1,
            R.string.guide_notif_opt_2,
        ),
        dataAndPrivacyRes = R.string.guide_notif_privacy,
        limitsRes = R.string.guide_notif_limits,
        evaluateBadge = { state ->
            if (!state.notificationAccess) {
                FeatureLiveBadge.NeedsPermission(R.string.guide_req_notification_access)
            } else if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            if (!state.notificationAccess) GuideFixAction.GRANT_NOTIFICATIONS else null
        },
    ),

    // 2. Calls
    FeatureGuideEntry(
        id = "incoming_calls",
        area = FeatureArea.NotificationsCalls,
        titleRes = R.string.guide_calls_title,
        summaryRes = R.string.guide_calls_summary,
        keywords = listOf("calls", "phone", "dial", "ring", "hang up", "answer", "call log", "speakerphone"),
        whereTextRes = R.string.guide_calls_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_CALLS_CONTACTS,
        needsSummaryRes = R.string.guide_calls_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_calls_need_1,
            R.string.guide_calls_need_2,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_calls_phone_1,
            R.string.guide_calls_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_calls_pc_1,
            R.string.guide_calls_pc_2,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_calls_opt_1,
            R.string.guide_calls_opt_2,
        ),
        dataAndPrivacyRes = R.string.guide_calls_privacy,
        limitsRes = R.string.guide_calls_limits,
        evaluateBadge = { state ->
            if (!state.callAccess) {
                FeatureLiveBadge.NeedsPermission(R.string.guide_req_calls)
            } else if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            if (!state.callAccess) GuideFixAction.GRANT_CALLS else null
        },
    ),

    // 3. Now playing
    FeatureGuideEntry(
        id = "media_and_pc_audio",
        area = FeatureArea.NotificationsCalls,
        titleRes = R.string.guide_media_title,
        summaryRes = R.string.guide_media_summary,
        keywords = listOf("now playing", "media", "music", "audio", "speaker", "volume", "mute", "spotify", "youtube"),
        whereTextRes = R.string.guide_media_where,
        showMeTarget = GuideHighlightTarget.HOME_PC_CARD,
        needsSummaryRes = R.string.guide_media_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_media_need_1,
            R.string.guide_media_need_2,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_media_phone_1,
            R.string.guide_media_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_media_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_media_opt_1,
            R.string.guide_media_opt_2,
        ),
        dataAndPrivacyRes = R.string.guide_media_privacy,
        limitsRes = R.string.guide_media_limits,
        evaluateBadge = { state ->
            if (!state.notificationAccess) {
                FeatureLiveBadge.NeedsPermission(R.string.guide_req_notification_access)
            } else if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            if (!state.notificationAccess) GuideFixAction.GRANT_NOTIFICATIONS else null
        },
    ),

    // 4. Messages
    FeatureGuideEntry(
        id = "sms_mms_messages",
        area = FeatureArea.Messages,
        titleRes = R.string.guide_sms_title,
        summaryRes = R.string.guide_sms_summary,
        keywords = listOf("messages", "sms", "mms", "text", "chat", "contacts", "attachments"),
        whereTextRes = R.string.guide_sms_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_CALLS_CONTACTS,
        needsSummaryRes = R.string.guide_sms_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_sms_need_1,
            R.string.guide_sms_need_2,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_sms_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_sms_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_sms_opt_1,
            R.string.guide_sms_opt_2,
        ),
        dataAndPrivacyRes = R.string.guide_sms_privacy,
        limitsRes = R.string.guide_sms_limits,
        evaluateBadge = { state ->
            if (!state.smsAccess || !state.contactsAccess) {
                FeatureLiveBadge.NeedsPermission(R.string.guide_req_sms_contacts)
            } else if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            if (!state.smsAccess || !state.contactsAccess) GuideFixAction.GRANT_SMS_CONTACTS else null
        },
    ),
)
