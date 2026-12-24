// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.guide

import app.g7link.android.R

/** The clipboard, files, photos and the timeline, in the order the guide lists them. */
internal val clipboardFileGuides: List<FeatureGuideEntry> = listOf(
    // 5. Clipboard
    FeatureGuideEntry(
        id = "clipboard_sync",
        area = FeatureArea.ClipboardFiles,
        titleRes = R.string.guide_clip_title,
        summaryRes = R.string.guide_clip_summary,
        keywords = listOf("clipboard", "copy", "paste", "history", "clips", "text", "image"),
        whereTextRes = R.string.guide_clip_where,
        showMeTarget = GuideHighlightTarget.HOME_CLIPBOARD_HISTORY,
        needsSummaryRes = R.string.guide_clip_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_clip_need_1,
            R.string.guide_clip_need_2,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_clip_phone_1,
            R.string.guide_clip_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_clip_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_clip_opt_1,
            R.string.guide_clip_opt_2,
            R.string.guide_clip_opt_3,
        ),
        dataAndPrivacyRes = R.string.guide_clip_privacy,
        limitsRes = R.string.guide_clip_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 6. Send clipboard
    FeatureGuideEntry(
        id = "quick_settings_clipboard_tile",
        area = FeatureArea.ClipboardFiles,
        titleRes = R.string.guide_tile_title,
        summaryRes = R.string.guide_tile_summary,
        keywords = listOf("send clipboard", "quick settings", "tile", "clipboard", "shade"),
        whereTextRes = R.string.guide_tile_where,
        showMeTarget = null,
        externalStepResIds = listOf(
            R.string.guide_tile_ext_1,
            R.string.guide_tile_ext_2,
            R.string.guide_tile_ext_3,
        ),
        needsSummaryRes = R.string.guide_tile_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_tile_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_tile_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_tile_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_tile_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_tile_privacy,
        limitsRes = R.string.guide_tile_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 7. Send files
    FeatureGuideEntry(
        id = "send_files_and_folders",
        area = FeatureArea.ClipboardFiles,
        titleRes = R.string.guide_files_title,
        summaryRes = R.string.guide_files_summary,
        keywords = listOf("send files", "files", "folders", "transfer", "send", "receive", "downloads", "usb", "wifi"),
        whereTextRes = R.string.guide_files_where,
        showMeTarget = GuideHighlightTarget.HOME_PC_CARD,
        needsSummaryRes = R.string.guide_files_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_files_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_files_phone_1,
            R.string.guide_files_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_files_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_files_opt_1,
            R.string.guide_files_opt_2,
        ),
        dataAndPrivacyRes = R.string.guide_files_privacy,
        limitsRes = R.string.guide_files_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 8. Send queue
    FeatureGuideEntry(
        id = "waiting_to_send_queue",
        area = FeatureArea.ClipboardFiles,
        titleRes = R.string.guide_queue_title,
        summaryRes = R.string.guide_queue_summary,
        keywords = listOf("send queue", "queue", "waiting to send", "offline", "retry", "cancel", "stage"),
        whereTextRes = R.string.guide_queue_where,
        showMeTarget = GuideHighlightTarget.HOME_SEND_QUEUE,
        needsSummaryRes = R.string.guide_queue_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_queue_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_queue_phone_1,
            R.string.guide_queue_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_queue_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_queue_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_queue_privacy,
        limitsRes = R.string.guide_queue_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 9. Send to PC
    FeatureGuideEntry(
        id = "share_sheet_handoff",
        area = FeatureArea.ClipboardFiles,
        titleRes = R.string.guide_share_title,
        summaryRes = R.string.guide_share_summary,
        keywords = listOf("send to pc", "share", "handoff", "open on pc", "link", "url", "browser", "document"),
        whereTextRes = R.string.guide_share_where,
        showMeTarget = null,
        externalStepResIds = listOf(
            R.string.guide_share_ext_1,
            R.string.guide_share_ext_2,
        ),
        needsSummaryRes = R.string.guide_share_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_share_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_share_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_share_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_share_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_share_privacy,
        limitsRes = R.string.guide_share_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 10. Storage in the file manager
    FeatureGuideEntry(
        id = "browse_phone_storage",
        area = FeatureArea.ClipboardFiles,
        titleRes = R.string.guide_storage_title,
        summaryRes = R.string.guide_storage_summary,
        keywords = listOf("storage in file explorer", "storage", "file explorer", "mount", "folders", "saf", "browse"),
        whereTextRes = R.string.guide_storage_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_PHOTOS_STORAGE,
        needsSummaryRes = R.string.guide_storage_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_storage_need_1,
            R.string.guide_storage_need_2,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_storage_phone_1,
            R.string.guide_storage_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_storage_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_storage_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_storage_privacy,
        limitsRes = R.string.guide_storage_limits,
        evaluateBadge = { state ->
            val hasStoragePerm = state.storageAllFilesAccess || state.storageSafFolders.isNotEmpty()
            if (!hasStoragePerm) {
                FeatureLiveBadge.NeedsPermission(R.string.guide_req_storage)
            } else if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            val hasStoragePerm = state.storageAllFilesAccess || state.storageSafFolders.isNotEmpty()
            if (!hasStoragePerm) GuideFixAction.GRANT_STORAGE else null
        },
    ),

    // 11. Browse PC files
    FeatureGuideEntry(
        id = "browse_pc_files",
        area = FeatureArea.ClipboardFiles,
        titleRes = R.string.guide_pc_files_title,
        summaryRes = R.string.guide_pc_files_summary,
        keywords = listOf("browse pc files", "browse pc", "pc files", "download", "remote storage", "folders"),
        whereTextRes = R.string.guide_pc_files_where,
        showMeTarget = GuideHighlightTarget.HOME_PC_CARD,
        needsSummaryRes = R.string.guide_pc_files_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_pc_files_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_pc_files_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_pc_files_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_pc_files_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_pc_files_privacy,
        limitsRes = R.string.guide_pc_files_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 12. Photos
    FeatureGuideEntry(
        id = "recent_photos",
        area = FeatureArea.ClipboardFiles,
        titleRes = R.string.guide_photos_title,
        summaryRes = R.string.guide_photos_summary,
        keywords = listOf("photos", "gallery", "camera roll", "pictures", "images", "thumbnails"),
        whereTextRes = R.string.guide_photos_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_PHOTOS_STORAGE,
        needsSummaryRes = R.string.guide_photos_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_photos_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_photos_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_photos_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_photos_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_photos_privacy,
        limitsRes = R.string.guide_photos_limits,
        evaluateBadge = { state ->
            if (!state.photoAccess) {
                FeatureLiveBadge.NeedsPermission(R.string.guide_req_photos)
            } else if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            if (!state.photoAccess) GuideFixAction.GRANT_PHOTOS else null
        },
    ),

    // 13. Timeline
    FeatureGuideEntry(
        id = "timeline_history",
        area = FeatureArea.ClipboardFiles,
        titleRes = R.string.guide_timeline_title,
        summaryRes = R.string.guide_timeline_summary,
        keywords = listOf("timeline", "history", "activity", "log", "search", "resend"),
        whereTextRes = R.string.guide_timeline_where,
        showMeTarget = GuideHighlightTarget.HOME_TIMELINE,
        needsSummaryRes = R.string.guide_timeline_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_timeline_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_timeline_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_timeline_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_timeline_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_timeline_privacy,
        limitsRes = R.string.guide_timeline_limits,
        evaluateBadge = { FeatureLiveBadge.Available },
        evaluateFixAction = { null },
    ),

    // 14. LocalSend
    FeatureGuideEntry(
        id = "localsend_lan",
        area = FeatureArea.ClipboardFiles,
        titleRes = R.string.guide_localsend_title,
        summaryRes = R.string.guide_localsend_summary,
        keywords = listOf("localsend", "lan", "nearby", "unpaired", "share", "wifi"),
        whereTextRes = R.string.guide_localsend_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_LOCALSEND,
        needsSummaryRes = R.string.guide_localsend_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_localsend_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_localsend_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_localsend_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_localsend_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_localsend_privacy,
        limitsRes = R.string.guide_localsend_limits,
        evaluateBadge = { FeatureLiveBadge.Available },
        evaluateFixAction = { null },
    ),
)
