// SPDX-License-Identifier: GPL-3.0-or-later
package app.g7link.android.ui.guide

import app.g7link.android.R

/** Mirroring, the camera and the recorder, in the order the guide lists them. */
internal val mirroringCameraGuides: List<FeatureGuideEntry> = listOf(
    // 15. Screen mirroring
    FeatureGuideEntry(
        id = "phone_screen_mirroring",
        area = FeatureArea.MirroringCamera,
        titleRes = R.string.guide_mirror_title,
        summaryRes = R.string.guide_mirror_summary,
        keywords = listOf("screen mirroring", "mirror", "screen", "cast", "display", "audio", "stream", "view pc screen"),
        whereTextRes = R.string.guide_mirror_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_CONTROL,
        needsSummaryRes = R.string.guide_mirror_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_mirror_need_1,
            R.string.guide_mirror_need_2,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_mirror_phone_1,
            R.string.guide_mirror_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_mirror_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_mirror_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_mirror_privacy,
        limitsRes = R.string.guide_mirror_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 16. App streams
    FeatureGuideEntry(
        id = "phone_app_windows",
        area = FeatureArea.MirroringCamera,
        titleRes = R.string.guide_apps_title,
        summaryRes = R.string.guide_apps_summary,
        keywords = listOf("app streams", "app window", "virtual display", "elevated", "wireless debugging", "shizuku", "apps"),
        whereTextRes = R.string.guide_apps_where,
        showMeTarget = GuideHighlightTarget.SETTINGS_CONTROL,
        needsSummaryRes = R.string.guide_apps_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_apps_need_1,
            R.string.guide_apps_need_2,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_apps_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_apps_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_apps_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_apps_privacy,
        limitsRes = R.string.guide_apps_limits,
        evaluateBadge = { state ->
            if (!state.elevated) {
                FeatureLiveBadge.NeedsPowerLevel(R.string.guide_req_elevated)
            } else if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { state ->
            if (!state.elevated) GuideFixAction.ENABLE_ELEVATED else null
        },
    ),

    // 17. Phone as webcam
    FeatureGuideEntry(
        id = "phone_as_pc_webcam",
        area = FeatureArea.MirroringCamera,
        titleRes = R.string.guide_webcam_title,
        summaryRes = R.string.guide_webcam_summary,
        keywords = listOf("phone as webcam", "webcam", "camera", "video", "front", "back", "1080p", "4k"),
        whereTextRes = R.string.guide_webcam_where,
        showMeTarget = GuideHighlightTarget.HOME_PC_CARD,
        needsSummaryRes = R.string.guide_webcam_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_webcam_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_webcam_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_webcam_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_webcam_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_webcam_privacy,
        limitsRes = R.string.guide_webcam_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 18. Continuity camera
    FeatureGuideEntry(
        id = "continuity_camera",
        area = FeatureArea.MirroringCamera,
        titleRes = R.string.guide_continuity_title,
        summaryRes = R.string.guide_continuity_summary,
        keywords = listOf("continuity camera", "scan document", "take photo", "camera", "scanner", "crop"),
        whereTextRes = R.string.guide_continuity_where,
        showMeTarget = GuideHighlightTarget.HOME_PC_CARD,
        needsSummaryRes = R.string.guide_continuity_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_continuity_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_continuity_phone_1,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_continuity_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_continuity_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_continuity_privacy,
        limitsRes = R.string.guide_continuity_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),

    // 19. Voice recorder
    FeatureGuideEntry(
        id = "voice_recorder",
        area = FeatureArea.MirroringCamera,
        titleRes = R.string.guide_recorder_title,
        summaryRes = R.string.guide_recorder_summary,
        keywords = listOf("voice recorder", "voice", "recorder", "microphone", "audio", "notes", "markers", "m4a"),
        whereTextRes = R.string.guide_recorder_where,
        showMeTarget = GuideHighlightTarget.HOME_PC_CARD,
        needsSummaryRes = R.string.guide_recorder_needs,
        whatYouNeedResIds = listOf(
            R.string.guide_recorder_need_1,
        ),
        stepByStepPhoneResIds = listOf(
            R.string.guide_recorder_phone_1,
            R.string.guide_recorder_phone_2,
        ),
        stepByStepPcResIds = listOf(
            R.string.guide_recorder_pc_1,
        ),
        optionsExplainedResIds = listOf(
            R.string.guide_recorder_opt_1,
        ),
        dataAndPrivacyRes = R.string.guide_recorder_privacy,
        limitsRes = R.string.guide_recorder_limits,
        evaluateBadge = { state ->
            if (state.devices.none { it.online }) {
                FeatureLiveBadge.ConnectPcToCheck
            } else {
                FeatureLiveBadge.Available
            }
        },
        evaluateFixAction = { null },
    ),
)
