// SPDX-License-Identifier: GPL-3.0-or-later
//! Builds the QML module `app.g7link` (QML files compiled ahead of time,
//! Rust QObjects, C++ helpers), and compiles in the bundled fonts, shaders
//! and translations.

use std::{
    fs,
    path::{Path, PathBuf},
};

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

const QML: &[&str] = &[
    "qml/App.qml",
    "qml/IslandWindow.qml",
    "qml/LaserOverlay.qml",
    "qml/MainWindow.qml",
    "qml/MirrorWindow.qml",
    "qml/RecorderBar.qml",
    "qml/RecorderFloat.qml",
    "qml/RecorderGround.qml",
    "qml/RecorderNotes.qml",
    "qml/RecorderPen.qml",
    "qml/RecorderCountdown.qml",
    "qml/RecorderPicker.qml",
    "qml/RecorderRoom.qml",
    "qml/RecorderStage.qml",
    "qml/RecorderWindow.qml",
    "qml/RecordingsCutter.qml",
    "qml/RecordingsGrid.qml",
    "qml/RecordingsTimeline.qml",
    "qml/RecordingsWindow.qml",
    "qml/RecordingsZooms.qml",
    "qml/ShelfWindow.qml",
    "qml/components/ActionRow.qml",
    "qml/components/AgentAnswerRow.qml",
    "qml/components/AgentBlock.qml",
    "qml/components/AgentBranchMenu.qml",
    "qml/components/AgentChanges.qml",
    "qml/components/AgentCode.qml",
    "qml/components/AgentCommandList.qml",
    "qml/components/AgentCommitBox.qml",
    "qml/components/AgentComposer.qml",
    "qml/components/AgentDiffFiles.qml",
    "qml/components/AgentDiffView.qml",
    "qml/components/AgentDock.qml",
    "qml/components/AgentFoldLine.qml",
    "qml/components/AgentFolderCard.qml",
    "qml/components/AgentFoundRow.qml",
    "qml/components/AgentGitFileRow.qml",
    "qml/components/AgentGitPanel.qml",
    "qml/components/AgentGitStrip.qml",
    "qml/components/AgentGroupLine.qml",
    "qml/components/AgentHitRow.qml",
    "qml/components/AgentImageStrip.qml",
    "qml/components/AgentImport.qml",
    "qml/components/AgentJobOutput.qml",
    "qml/components/AgentLeftOutLine.qml",
    "qml/components/AgentLiveLine.qml",
    "qml/components/AgentMark.qml",
    "qml/components/AgentMarkLine.qml",
    "qml/components/AgentMentionList.qml",
    "qml/components/AgentMergeDialog.qml",
    "qml/components/AgentModeMenu.qml",
    "qml/components/AgentModePicker.qml",
    "qml/components/AgentModelPicker.qml",
    "qml/components/AgentPhoneBar.qml",
    "qml/components/AgentPhoneNote.qml",
    "qml/components/AgentPhonePanel.qml",
    "qml/components/AgentPickRow.qml",
    "qml/components/AgentPlanCard.qml",
    "qml/components/AgentPlaceTree.qml",
    "qml/components/AgentPlanFrame.qml",
    "qml/components/AgentPopupLegend.qml",
    "qml/components/AgentPrCard.qml",
    "qml/components/AgentPrComment.qml",
    "qml/components/AgentPrDetail.qml",
    "qml/components/AgentPrDialog.qml",
    "qml/components/AgentPrList.qml",
    "qml/components/AgentPrRow.qml",
    "qml/components/AgentPushButton.qml",
    "qml/components/AgentQueue.qml",
    "qml/components/AgentQuestionDock.qml",
    "qml/components/AgentQuoteChip.qml",
    "qml/components/AgentRewindDialog.qml",
    "qml/components/AgentRow.qml",
    "qml/components/AgentRowActions.qml",
    "qml/components/AgentRunMenu.qml",
    "qml/components/AgentRunPanel.qml",
    "qml/components/AgentRunWith.qml",
    "qml/components/AgentScriptRows.qml",
    "qml/components/AgentSearch.qml",
    "qml/components/AgentSetup.qml",
    "qml/components/AgentSnoozeMenu.qml",
    "qml/components/AgentStateMark.qml",
    "qml/components/AgentSwitchDialog.qml",
    "qml/components/AgentTable.qml",
    "qml/components/AgentThoughtLine.qml",
    "qml/components/AgentTimelineView.qml",
    "qml/components/AgentToolLine.qml",
    "qml/components/AgentWorktreeDialog.qml",
    "qml/components/AgentWorktreeFields.qml",
    "qml/components/AppsSheet.qml",
    "qml/components/Avatar.qml",
    "qml/components/Button.qml",
    "qml/components/CallCard.qml",
    "qml/components/CaptionButtons.qml",
    "qml/components/Chip.qml",
    "qml/components/CodeDigits.qml",
    "qml/components/CommandPalette.qml",
    "qml/components/DeviceMark.qml",
    "qml/components/Divider.qml",
    "qml/components/DoctorSheet.qml",
    "qml/components/DropsList.qml",
    "qml/components/Field.qml",
    "qml/components/G7ScrollBar.qml",
    "qml/components/HistoryItem.qml",
    "qml/components/Icon.qml",
    "qml/components/IconButton.qml",
    "qml/components/Keycap.qml",
    "qml/components/ListRow.qml",
    "qml/components/LockChip.qml",
    "qml/components/NotificationItem.qml",
    "qml/components/NowPlaying.qml",
    "qml/components/PairPhoneSheet.qml",
    "qml/components/PhoneHeader.qml",
    "qml/components/PhonePicture.qml",
    "qml/components/PopupMenu.qml",
    "qml/components/QrCode.qml",
    "qml/components/RelaySheet.qml",
    "qml/components/RoundedImage.qml",
    "qml/components/SectionLabel.qml",
    "qml/components/Segmented.qml",
    "qml/components/Sheet.qml",
    "qml/components/SizeKeeper.qml",
    "qml/components/Spinner.qml",
    "qml/components/StarPrompt.qml",
    "qml/components/StateFill.qml",
    "qml/components/StatusDot.qml",
    "qml/components/Tip.qml",
    "qml/components/Toast.qml",
    "qml/components/Toggle.qml",
    "qml/components/TouchpadGlide.qml",
    "qml/components/TransferItem.qml",
    "qml/components/ValueSlider.qml",
    "qml/components/WindowPlacement.qml",
    "qml/components/SwitchBar.qml",
    "qml/components/TextAction.qml",
    "qml/components/Txt.qml",
    "qml/components/UpdateRow.qml",
    "qml/components/UpdateSheet.qml",
    "qml/pages/AgentsPage.qml",
    "qml/pages/AppsPage.qml",
    "qml/pages/CallsPage.qml",
    "qml/pages/DeckPage.qml",
    "qml/pages/FeaturesGuidePage.qml",
    "qml/pages/HomePage.qml",
    "qml/pages/MessagesPage.qml",
    "qml/pages/PairingPanel.qml",
    "qml/pages/PhotosPage.qml",
    "qml/pages/SettingsPage.qml",
    "qml/pages/TimelinePage.qml",
    "qml/pages/WalkthroughPage.qml",
    "qml/pages/WelcomePage.qml",
    "qml/main/MainFooter.qml",
    "qml/main/MainHeader.qml",
    "qml/main/MainPrompts.qml",
    "qml/main/MainSidebar.qml",
    "qml/pages/agents/AgentsBulkBar.qml",
    "qml/pages/agents/AgentsContinueSheet.qml",
    "qml/pages/agents/AgentsDeleteSheet.qml",
    "qml/pages/agents/AgentsDetails.qml",
    "qml/pages/agents/AgentsDiff.qml",
    "qml/pages/agents/AgentsFolderHeader.qml",
    "qml/pages/agents/AgentsFolderSheet.qml",
    "qml/pages/agents/AgentsHeader.qml",
    "qml/pages/agents/AgentsLinkSheet.qml",
    "qml/pages/agents/AgentsList.qml",
    "qml/pages/agents/AgentsListSection.qml",
    "qml/pages/agents/AgentsMenus.qml",
    "qml/pages/agents/AgentsNewFolderHead.qml",
    "qml/pages/agents/AgentsNewFolders.qml",
    "qml/pages/agents/AgentsNewThread.qml",
    "qml/pages/agents/AgentsPlanLine.qml",
    "qml/pages/agents/AgentsReplyBar.qml",
    "qml/pages/agents/AgentsRestartSheet.qml",
    "qml/pages/agents/AgentsServerLine.qml",
    "qml/pages/agents/AgentsSessionBar.qml",
    "qml/pages/agents/AgentsState.qml",
    "qml/pages/agents/AgentsThread.qml",
    "qml/pages/agents/AgentsTranscript.qml",
    "qml/pages/calls/CallsList.qml",
    "qml/pages/calls/CallsSide.qml",
    "qml/pages/deck/DeckSound.qml",
    "qml/pages/deck/DeckTileEditor.qml",
    "qml/pages/deck/DeckTileLook.qml",
    "qml/pages/deck/DeckTiles.qml",
    "qml/pages/guide/GuideArticle.qml",
    "qml/pages/guide/GuideCatalog.qml",
    "qml/pages/guide/GuideFeatureList.qml",
    "qml/pages/guide/GuideReader.qml",
    "qml/pages/home/HomeActionBar.qml",
    "qml/pages/home/HomeAppSheet.qml",
    "qml/pages/home/HomeClipboardSheet.qml",
    "qml/pages/home/HomeDevice.qml",
    "qml/pages/home/HomeFeed.qml",
    "qml/pages/home/HomeHistorySheet.qml",
    "qml/pages/home/HomeImageSheet.qml",
    "qml/pages/home/HomeLocalSend.qml",
    "qml/pages/home/HomeNicknameSheet.qml",
    "qml/pages/home/HomePhone.qml",
    "qml/pages/home/HomePhoneControls.qml",
    "qml/pages/home/HomeSide.qml",
    "qml/pages/home/HomeText.qml",
    "qml/pages/home/HomeTransfers.qml",
    "qml/pages/home/HomeWebcam.qml",
    "qml/pages/messages/MessagesAttachment.qml",
    "qml/pages/messages/MessagesCleared.qml",
    "qml/pages/messages/MessagesComposer.qml",
    "qml/pages/messages/MessagesHeader.qml",
    "qml/pages/messages/MessagesHues.qml",
    "qml/pages/messages/MessagesList.qml",
    "qml/pages/messages/MessagesPicture.qml",
    "qml/pages/messages/MessagesRecipients.qml",
    "qml/pages/messages/MessagesThread.qml",
    "qml/pages/photos/PhotosCopyButton.qml",
    "qml/pages/photos/PhotosGrid.qml",
    "qml/pages/photos/PhotosViewer.qml",
    "qml/pages/settings/SettingGroup.qml",
    "qml/pages/settings/SettingRow.qml",
    "qml/pages/settings/SettingsAbout.qml",
    "qml/pages/settings/SettingsAppearance.qml",
    "qml/pages/settings/SettingsCamera.qml",
    "qml/pages/settings/SettingsClearAllSheet.qml",
    "qml/pages/settings/SettingsClearSheet.qml",
    "qml/pages/settings/SettingsConnection.qml",
    "qml/pages/settings/SettingsCreditsSheet.qml",
    "qml/pages/settings/SettingsDangerAction.qml",
    "qml/pages/settings/SettingsFiles.qml",
    "qml/pages/settings/SettingsFolderSheet.qml",
    "qml/pages/settings/SettingsGeneral.qml",
    "qml/pages/settings/SettingsHotspotSheet.qml",
    "qml/pages/settings/SettingsInterfaceSheet.qml",
    "qml/pages/settings/SettingsLanguageSheet.qml",
    "qml/pages/settings/SettingsNotifications.qml",
    "qml/pages/settings/SettingsOutputSheet.qml",
    "qml/pages/settings/SettingsPhone.qml",
    "qml/pages/settings/SettingsPrivacy.qml",
    "qml/pages/settings/SettingsSections.qml",
    "qml/pages/settings/SettingsShortcuts.qml",
    "qml/pages/settings/SettingsThemeRow.qml",
    "qml/pages/settings/SettingsUnpairSheet.qml",
    "qml/shelf/ShelfClipCard.qml",
    "qml/shelf/ShelfDropZone.qml",
    "qml/shelf/ShelfFileRow.qml",
    "qml/shelf/ShelfIcon.qml",
    "qml/shelf/ShelfMediaCard.qml",
];

/// QML singletons.
const QML_SINGLETONS: &[&str] = &[
    "qml/Tokens.qml",
    "qml/Palettes.qml",
    "qml/Theme.qml",
    "qml/Icons.qml",
    "qml/G7Glyphs.qml",
    "qml/components/AgentPalette.qml",
    "qml/components/AgentGitGlyphs.qml",
    "qml/components/AgentProjects.qml",
    "qml/components/AgentMarks.qml",
    "qml/components/AgentMotion.qml",
    "qml/components/DeviceMarks.qml",
];

/// Bundled fonts (in `assets/fonts`), compiled in under `:/fonts/`.
const FONTS: &[&str] = &["Figtree.ttf", "GeistMono-Variable.ttf"];

fn write_if_changed(path: &Path, content: impl AsRef<[u8]>) {
    let bytes = content.as_ref();
    if fs::read(path).ok().as_deref() != Some(bytes) {
        fs::write(path, bytes).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    }
}

/// Writes a resource file listing the fonts (they live outside this crate,
/// so each needs an alias) and returns its path.
fn fonts_qrc() -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
    let mut qrc = String::from("<RCC>\n  <qresource prefix=\"/fonts\">\n");
    for font in FONTS {
        let path = dir.join(font).canonicalize().unwrap_or_else(|e| panic!("missing font {font}: {e}"));
        println!("cargo::rerun-if-changed={}", path.display());
        qrc.push_str(&format!("    <file alias=\"{font}\">{}</file>\n", qrc_path(&path)));
    }
    qrc.push_str("  </qresource>\n</RCC>\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("fonts.qrc");
    write_if_changed(&out, qrc);
    out
}

/// `path` as rcc takes it: forward slashes, without the verbatim prefix
/// canonicalize adds.
fn qrc_path(path: &Path) -> String {
    path.display().to_string().trim_start_matches(r"\\?\").replace('\\', "/")
}

/// Writes a resource file listing the phone makers' and Linux distributions'
/// marks (`assets/marks/makers`, `assets/marks/distros`; plans/device-marks.md),
/// each aliased by its file name under `/marks/makers` and `/marks/distros`,
/// and the credits for them (`TRADEMARKS.md`, under `/docs`). Returns its path.
fn marks_qrc() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut qrc = String::from("<RCC>\n");
    for kind in ["makers", "distros"] {
        let dir = root.join("assets/marks").join(kind);
        println!("cargo::rerun-if-changed={}", dir.display());
        let mut files: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .filter(|path| matches!(path.extension().and_then(|e| e.to_str()), Some("svg" | "png")))
            .collect();
        files.sort();
        qrc.push_str(&format!("  <qresource prefix=\"/marks/{kind}\">\n"));
        for path in files {
            let path = path.canonicalize().unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            println!("cargo::rerun-if-changed={}", path.display());
            let name = path.file_name().and_then(|n| n.to_str()).expect("a mark's file name is UTF-8");
            qrc.push_str(&format!("    <file alias=\"{name}\">{}</file>\n", qrc_path(&path)));
        }
        qrc.push_str("  </qresource>\n");
    }
    let trademarks = root.join("TRADEMARKS.md").canonicalize().expect("TRADEMARKS.md");
    println!("cargo::rerun-if-changed={}", trademarks.display());
    qrc.push_str("  <qresource prefix=\"/docs\">\n");
    qrc.push_str(&format!("    <file alias=\"TRADEMARKS.md\">{}</file>\n", qrc_path(&trademarks)));
    qrc.push_str("  </qresource>\n</RCC>\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("marks.qrc");
    write_if_changed(&out, qrc);
    out
}

/// Shaders, served under `qrc:/shaders/`.
const SHADERS: &[&str] = &["nv12.frag", "nv12.vert"];

/// Compiles the shaders with Qt's `qsb` when it can be found (next to qmake, or on PATH),
/// otherwise uses the compiled copies committed beside the sources. Returns the qrc path.
fn shaders_qrc() -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let qsb = std::env::var_os("QMAKE")
        .map(PathBuf::from)
        .and_then(|qmake| qmake.parent().map(|bin| bin.join("qsb")))
        .unwrap_or_else(|| PathBuf::from("qsb"));
    let mut qrc = String::from("<RCC>\n  <qresource prefix=\"/shaders\">\n");
    for shader in SHADERS {
        let source = src.join(shader);
        let committed = src.join(format!("{shader}.qsb"));
        println!("cargo::rerun-if-changed={}", source.display());
        println!("cargo::rerun-if-changed={}", committed.display());
        let built = out.join(format!("{shader}.qsb"));
        // A scene graph material's vertex shader is drawn in batches, which needs its own variant.
        let batchable: &[&str] = if shader.ends_with(".vert") { &["--batchable"] } else { &[] };
        let compiled = std::process::Command::new(&qsb)
            .args(batchable)
            .args(["--glsl", "100es,120,150", "--hlsl", "50", "--msl", "12", "-o"])
            .arg(&built)
            .arg(&source)
            .status()
            .is_ok_and(|s| s.success());
        let path = if compiled { built } else { committed };
        let path = path.display().to_string().replace('\\', "/");
        qrc.push_str(&format!("    <file alias=\"{shader}.qsb\">{path}</file>\n"));
    }
    qrc.push_str("  </qresource>\n</RCC>\n");
    let qrc_path = out.join("shaders.qrc");
    write_if_changed(&qrc_path, qrc);
    qrc_path
}

fn find_lrelease() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("LRELEASE") {
        let p = PathBuf::from(custom);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(qmake) = std::env::var_os("QMAKE").map(PathBuf::from)
        && let Some(bin_dir) = qmake.parent()
    {
        for name in ["lrelease", "lrelease-qt6"] {
            let candidate = bin_dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for candidate in [
        "/usr/lib/qt6/bin/lrelease",
        "/usr/lib64/qt6/bin/lrelease",
        "/usr/bin/lrelease-qt6",
        "/usr/bin/lrelease",
    ] {
        let p = PathBuf::from(candidate);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn offered_languages(manifest_dir: &Path) -> std::collections::HashSet<String> {
    let mut set = std::collections::HashSet::new();
    let i18n_rs = manifest_dir.join("src").join("i18n.rs");
    println!("cargo:rerun-if-changed={}", i18n_rs.display());
    let Ok(src) = fs::read_to_string(&i18n_rs) else {
        return set;
    };
    let Some((_, rest)) = src.split_once("pub const LANGUAGES") else {
        return set;
    };
    let Some((table, _)) = rest.split_once("];") else {
        return set;
    };
    for part in table.split('(').skip(1) {
        if let Some(after_quote) = part.strip_prefix('"')
            && let Some((code, _)) = after_quote.split_once('"')
            && !code.is_empty()
        {
            set.insert(code.to_string());
        }
    }
    set
}

fn compile_translations() {
    let Ok(manifest_dir) = std::env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    let manifest_path = Path::new(&manifest_dir);
    let offered = offered_languages(manifest_path);
    let i18n_dir = manifest_path.join("i18n");
    println!("cargo:rerun-if-changed={}", i18n_dir.display());
    let Ok(entries) = fs::read_dir(&i18n_dir) else {
        return;
    };
    let ts_files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("ts"))
        .collect();
    for ts in &ts_files {
        println!("cargo:rerun-if-changed={}", ts.display());
    }
    if ts_files.is_empty() {
        return;
    }
    let Some(lrelease) = find_lrelease() else {
        println!(
            "cargo:warning=lrelease not found; skipping .qm compilation (install qt6-l10n-tools or set LRELEASE)"
        );
        return;
    };
    let Ok(out_dir) = std::env::var("OUT_DIR") else {
        return;
    };
    let out_path = PathBuf::from(out_dir);
    let profile_dir = out_path.ancestors().nth(3).map(Path::to_path_buf);

    for ts in ts_files {
        let Some(stem) = ts.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(lang) = stem.strip_prefix("g7link_") else {
            continue;
        };
        if !offered.contains(lang) {
            continue;
        }
        let qm_name = format!("{stem}.qm");
        let out_qm = out_path.join(&qm_name);
        let compiled = std::process::Command::new(&lrelease)
            .arg("-silent")
            .arg(&ts)
            .arg("-qm")
            .arg(&out_qm)
            .status()
            .is_ok_and(|s| s.success());
        if compiled && let Some(ref target_dir) = profile_dir {
            let _ = fs::copy(&out_qm, target_dir.join(&qm_name));
        }
    }
}

/// A QML file that isn't in the module builds, and then the page that uses it
/// doesn't open: better that the build stops.
fn check_every_qml_file_is_listed(dir: &Path) {
    println!("cargo:rerun-if-changed={}", dir.display());
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("can't list {}: {e}", dir.display())) {
        let path = entry.unwrap_or_else(|e| panic!("can't list {}: {e}", dir.display())).path();
        if path.is_dir() {
            check_every_qml_file_is_listed(&path);
        } else if path.extension().is_some_and(|e| e == "qml") {
            let listed = QML.iter().chain(QML_SINGLETONS).any(|f| Path::new(f) == path);
            assert!(listed, "{} isn't in build.rs's QML list", path.display());
            // Listed as the wrong one of the two, it keeps the window from opening.
            let source = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
            assert_eq!(
                source.lines().any(|l| l.trim() == "pragma Singleton"),
                QML_SINGLETONS.iter().any(|f| Path::new(f) == path),
                "{}: `pragma Singleton` and build.rs's QML_SINGLETONS don't agree",
                path.display()
            );
        }
    }
}

fn main() {
    println!("cargo::rustc-check-cfg=cfg(linux_ffmpeg_video)");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        build_linux_video_codec();
    }
    for qml in QML.iter().chain(QML_SINGLETONS.iter()) {
        println!("cargo:rerun-if-changed={qml}");
    }
    check_every_qml_file_is_listed(Path::new("qml"));
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        compile_translations();
    }
    let module = QmlModule::new("app.g7link")
        .qml_files(QML.iter().map(|f| QmlFile::from(*f)))
        .qml_files(QML_SINGLETONS.iter().map(|f| QmlFile::from(*f).singleton(true)));
    let mut builder = CxxQtBuilder::new_qml_module(module).qt_module("Quick");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        builder = builder.qt_module("Widgets");
    }
    builder
        .include_dir("cpp")
        .cpp_files([
            "cpp/app_helpers.cpp",
            "cpp/linux_clipboard.cpp",
            "cpp/linux_tray.cpp",
            "cpp/native_window.h",
            "cpp/native_window.cpp",
            "cpp/panel_paint.cpp",
            "cpp/touchpad_scroll.cpp",
            "cpp/video_view.h",
            "cpp/video_view.cpp",
        ])
        .qrc(fonts_qrc())
        .qrc(shaders_qrc())
        .qrc(marks_qrc())
        .files([
            "src/bridge/native.rs",
            "src/bridge/agents.rs",
            "src/bridge/app.rs",
            "src/bridge/calls.rs",
            "src/bridge/devices.rs",
            "src/bridge/history.rs",
            "src/bridge/media.rs",
            "src/bridge/messages.rs",
            "src/bridge/mirror.rs",
            "src/bridge/notifications.rs",
            "src/bridge/pairing.rs",
            "src/bridge/panel.rs",
            "src/bridge/phone_mic.rs",
            "src/bridge/photo_backup.rs",
            "src/bridge/photos.rs",
            "src/bridge/prefs.rs",
            "src/bridge/recorder.rs",
            "src/bridge/takes.rs",
            "src/bridge/timeline.rs",
            "src/bridge/transfers.rs",
            "src/bridge/webcam.rs",
        ])
        .build();

    println!("cargo:rustc-link-lib=Qt6Quick");
    println!("cargo:rustc-link-lib=Qt6Widgets");
    println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN:$ORIGIN/lib:$ORIGIN/../lib:$ORIGIN/../lib/g7link");
    println!("cargo:rerun-if-changed=cpp/app_helpers.h");
    println!("cargo:rerun-if-changed=cpp/app_helpers.cpp");
    println!("cargo:rerun-if-changed=cpp/linux_clipboard.cpp");
    println!("cargo:rerun-if-changed=cpp/linux_tray.cpp");
    println!("cargo:rerun-if-changed=cpp/qt_main_thread.h");
    println!("cargo:rerun-if-changed=cpp/qt_thread_sync.h");
    println!("cargo:rerun-if-changed=cpp/native_window.h");
    println!("cargo:rerun-if-changed=cpp/native_window.cpp");
    println!("cargo:rerun-if-changed=cpp/panel_paint.h");
    println!("cargo:rerun-if-changed=cpp/panel_paint.cpp");
    println!("cargo:rerun-if-changed=cpp/touchpad_scroll.h");
    println!("cargo:rerun-if-changed=cpp/touchpad_scroll.cpp");
    println!("cargo:rerun-if-changed=cpp/video_view.h");
    println!("cargo:rerun-if-changed=cpp/video_view.cpp");
}

fn build_linux_video_codec() {
    println!("cargo::rerun-if-changed=cpp/linux_video_codec.h");
    println!("cargo::rerun-if-changed=cpp/linux_video_codec.cpp");
    println!("cargo::rerun-if-changed=cpp/linux_video_ffmpeg.h");
    println!("cargo::rerun-if-changed=cpp/linux_video_encoder.h");
    println!("cargo::rerun-if-changed=cpp/linux_video_decoder.h");
    println!("cargo::rerun-if-changed=cpp/linux_video_aac.h");
    println!("cargo::rerun-if-changed=cpp/linux_video_builtin.h");
    println!("cargo::rerun-if-changed=cpp/linux_video_dispatch.cpp");
    let libraries =
        ["libavcodec", "libavutil"].map(|name| pkg_config::Config::new().cargo_metadata(false).probe(name));
    let [Ok(codec), Ok(util)] = libraries else { return };
    let mut build = cc::Build::new();
    build.cpp(true).std("c++17").define("G7LINK_BUILTIN_VIDEO", None).file("cpp/linux_video_codec.cpp");
    for path in codec.include_paths.iter().chain(&util.include_paths) {
        build.include(path);
    }
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .file("cpp/linux_video_dispatch.cpp")
        .compile("g7link_linux_video_dispatch");
    build.compile("g7link_linux_video_codec");
    println!("cargo::rustc-link-lib=dl");
    println!("cargo::rustc-cfg=linux_ffmpeg_video");
}
