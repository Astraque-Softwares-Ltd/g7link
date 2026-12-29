// SPDX-License-Identifier: GPL-3.0-or-later
//! G7 Link for Linux.
//!
//! One process: Rust runs the core (`g7link-core`) and OS integration,
//! Qt Quick draws the UI. Windows are created when opened and destroyed when
//! closed; the app keeps running in the tray (docs/PLAN.md §5).

// What QML gets of the recorder is one long `json!`.
#![recursion_limit = "256"]

mod adb_pairing;
mod agents;
mod atomic_file;
mod automations;
mod badges;
mod battery;
mod ble_link;
mod bridge;
mod bt_phones;
mod calls;
mod clipboard;
mod command_palette;
mod continuity_camera;
mod copy;
mod core_host;
mod deck;
mod doctor;
mod feed;
mod folder_sync;
mod hotspot;
mod i18n;
mod icons;
mod input_share;
mod launch;
mod launcher_theme;
mod links;
mod local_api;
mod logging;
mod mark;
mod media;
mod media_file;
mod messages;
mod mirror;
mod notification_store;
mod notifications;
mod obs;
mod own_exe;
mod pc_audio_stream;
mod pc_capture;
mod pc_mirror;
mod pc_notifications;
mod pc_storage;
mod phone_mic;
mod phone_player;
mod phone_sound;
mod photo_backup;
mod photos;
mod play_on_phone;
mod qr;
mod recorder;
mod recordings;
mod remote;
mod send_to;
mod settings;
mod sound_figures;
mod startup;
mod state;
mod storage;
#[path = "linux/mod.rs"]
mod sys;
mod transfers;
mod update_relay;
mod updater;
mod version;
mod webcam;
mod why_offline;

use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use cxx_qt_lib::{QQmlApplicationEngine, QString, QUrl};
use g7link_core::{
    MediaAction, MediaError, MirrorInput, MirrorStart, Platform, PowerAction, StorageEntry, StorageError,
    StorageReadFile, StorageWriteDone,
};

use crate::{
    launch::Request,
    sys::single_instance::{self, Instance},
};

/// How many fonts `build.rs` compiles in.
const BUNDLED_FONTS: i32 = 2;

/// Rings the PC when a phone asks ("find my PC").
#[derive(Debug)]
struct DesktopPlatform;

impl Platform for DesktopPlatform {
    fn start_ringing(&self) {
        sys::sound::start_ringing();
    }
    fn stop_ringing(&self) {
        sys::sound::stop_ringing();
    }
    fn set_clipboard(&self, text: &str) -> Result<(), String> {
        sys::clipboard::write(text)
    }
    fn set_clipboard_rich(&self, text: &str, html: Option<&str>, rtf: Option<&str>) -> Result<(), String> {
        sys::clipboard::write_rich(text, html, rtf)
    }
    fn set_clipboard_private(&self, text: &str) -> Result<(), String> {
        sys::clipboard::write_private(text)
    }
    fn clear_clipboard_private(&self, text: &str) {
        sys::clipboard::clear_private(text);
    }
    fn set_clipboard_image(&self, mime: &str, bytes: &[u8]) -> Result<(), String> {
        sys::clipboard::write_image(mime, bytes)
    }
    fn power(&self, action: PowerAction) -> Result<(), String> {
        links::power(action)
    }
    fn open_link(&self, from: &g7link_core::DeviceId, url: &str, user_shared: bool) -> Result<(), String> {
        if user_shared { links::open_shared(*from, url) } else { links::ask_to_open(*from, url) }
    }
    fn media_command(
        &self,
        player: &str,
        action: MediaAction,
        position: Option<u64>,
        value: Option<&str>,
    ) -> Result<(), MediaError> {
        media::local_command(player, action, position, value)
    }
    fn media_art(&self, key: &str) -> Option<(Vec<u8>, g7link_core::ArtFormat)> {
        media::local_art(key)
    }
    fn media_icon(&self, key: &str) -> Option<Vec<u8>> {
        media::local_icon(key)
    }
    fn mirror_requested(&self, peer: &g7link_core::DeviceId, options: &MirrorStart) -> Result<(), String> {
        if options.session != g7link_core::MIRROR_SCREEN {
            return Err("unsupported mirror session on PC".into());
        }
        pc_mirror::start(*peer, options.clone());
        Ok(())
    }
    fn mirror_stop_requested(&self, peer: &g7link_core::DeviceId, session: u32) {
        if session == g7link_core::MIRROR_SCREEN {
            pc_mirror::stop_for(peer);
        }
    }
    fn mirror_keyframe_requested(&self, peer: &g7link_core::DeviceId, session: u32) {
        if session == g7link_core::MIRROR_SCREEN {
            pc_mirror::request_keyframe(peer);
        }
    }
    fn mirror_input(&self, peer: &g7link_core::DeviceId, session: u32, input: MirrorInput) {
        pc_mirror::handle_input(peer, session, input);
    }
    fn pc_capture_shot(
        &self,
        peer: &g7link_core::DeviceId,
        prompt: g7link_core::CapturePrompt,
    ) -> Result<PathBuf, g7link_core::PcCaptureError> {
        pc_capture::shot(*peer, prompt)
    }
    fn pc_capture_record_start(
        &self,
        peer: &g7link_core::DeviceId,
        prompt: g7link_core::CapturePrompt,
    ) -> Result<(), g7link_core::PcCaptureError> {
        pc_capture::record_start(*peer, prompt)
    }
    fn pc_capture_record_stop(
        &self,
        peer: &g7link_core::DeviceId,
    ) -> Result<PathBuf, g7link_core::PcCaptureError> {
        pc_capture::record_stop(*peer)
    }
    fn mirror_sink(
        &self,
        peer: &g7link_core::DeviceId,
        session: u32,
    ) -> Option<std::sync::Arc<dyn g7link_core::MirrorSink>> {
        mirror::sink(peer, session)
    }
    fn mic_sink(&self, peer: &g7link_core::DeviceId) -> Option<std::sync::Arc<dyn g7link_core::MicSink>> {
        phone_mic::sink(peer)
    }
    fn webcam_sink(
        &self,
        peer: &g7link_core::DeviceId,
    ) -> Option<std::sync::Arc<dyn g7link_core::WebcamSink>> {
        webcam::sink(peer)
    }
    fn remote_input(
        &self,
        peer: &g7link_core::DeviceId,
        input: g7link_core::RemoteInput,
    ) -> Result<(), String> {
        remote::handle_input(peer, input)
    }
    fn deck_press(&self, peer: &g7link_core::DeviceId, tile: &str) -> Result<(), String> {
        deck::handle_press(peer, tile)
    }
    fn agent_request(
        &self,
        from: &g7link_core::DeviceId,
        request: g7link_core::AgentRequest,
    ) -> Result<g7link_core::AgentReply, g7link_core::AgentFailure> {
        agents::handle_request(from, request)
    }
    fn set_pc_audio(
        &self,
        peer: &g7link_core::DeviceId,
        volume: Option<u8>,
        muted: Option<bool>,
    ) -> Result<(), String> {
        deck::handle_set_audio(peer, volume, muted)
    }
    fn set_pc_audio_output(&self, _peer: &g7link_core::DeviceId, id: &str) -> Result<(), String> {
        deck::handle_set_output(id)
    }
    fn storage_list(&self, path: &str) -> Result<Vec<StorageEntry>, StorageError> {
        pc_storage::storage_list(path)
    }
    fn storage_open_read(&self, path: &str) -> Result<StorageReadFile, StorageError> {
        pc_storage::storage_open_read(path)
    }
    fn storage_write(
        &self,
        path: &str,
        staged: &std::path::Path,
        modified: Option<i64>,
    ) -> Result<StorageWriteDone, StorageError> {
        pc_storage::storage_write(path, staged, modified)
    }
    fn storage_mkdir(&self, path: &str) -> Result<(), StorageError> {
        pc_storage::storage_mkdir(path)
    }
    fn storage_rename(&self, path: &str, new_name: &str) -> Result<(), StorageError> {
        pc_storage::storage_rename(path, new_name)
    }
    fn storage_delete(&self, path: &str, confirmed: bool) -> Result<(), StorageError> {
        pc_storage::storage_delete(path, confirmed)
    }
}

/// Command-line options (also used by shortcuts and autostart).
#[derive(Debug, Default)]
struct Options {
    /// Where to keep data (default: ~/.local/share/G7Link).
    data_dir: Option<PathBuf>,
    /// Start in the tray without opening the window (autostart).
    minimized: bool,
    /// Started by the updater's relauncher, as the new version.
    updated: bool,
    /// `--send-to <device> <files…>`: a file manager's "Send to" entry.
    send_to: Option<(String, Vec<PathBuf>)>,
    /// `--share <targets…>`: files, links or text to share with a phone.
    share: Option<sys::share_target::SharedPayload>,
    /// `--task <action>`: an action from the app's launcher menu.
    task: Option<String>,
    /// Ask the running app to quit.
    quit: bool,
    /// Quit the running app and undo what it set up on this PC (see
    /// `uninstall`). Data is kept.
    uninstall: bool,
    /// Elevated helper (under `pkexec`): load `v4l2loopback` for the webcam,
    /// keep it loaded at boot, and exit.
    register_vcam: bool,
    /// Elevated helper (under `pkexec`): unload `v4l2loopback`, stop loading
    /// it at boot, and exit.
    unregister_vcam: bool,
    /// `--ui-check` (needs `--data-dir`): open the main window, quit after
    /// [`UI_CHECK_SECONDS`], and fail if QML reported a warning or an error.
    /// Qt's messages go to stderr.
    ui_check: bool,
    /// `--version` / `-V`: print the version and exit.
    version: bool,
    /// `--phone-app`: print where to get the Android app, with a QR code to
    /// scan, and exit.
    phone_app: bool,
}

/// How long `--ui-check` keeps the window open: long enough for the window
/// to load and settle, and for its tour of every page, menu and window.
const UI_CHECK_SECONDS: u64 = 16;

fn parse_options() -> Options {
    parse_options_from(std::env::args_os().skip(1))
}

fn parse_options_from<I: IntoIterator<Item = std::ffi::OsString>>(iter: I) -> Options {
    let mut options = Options::default();
    let mut paths = Vec::new();
    let mut share_targets = Vec::new();
    let mut in_share = false;
    let mut args = iter.into_iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--data-dir") => {
                in_share = false;
                options.data_dir = args.next().map(PathBuf::from);
            }
            Some("--minimized") => {
                in_share = false;
                options.minimized = true;
            }
            Some("--quit") => {
                in_share = false;
                options.quit = true;
            }
            Some("--uninstall") => {
                in_share = false;
                options.uninstall = true;
            }
            Some("--ui-check") => {
                in_share = false;
                options.ui_check = true;
            }
            Some("--version" | "-V") => {
                in_share = false;
                options.version = true;
            }
            Some("--phone-app") => {
                in_share = false;
                options.phone_app = true;
            }
            Some(updater::UPDATED_ARG) => {
                in_share = false;
                options.updated = true;
            }
            Some(sys::vcam::REGISTER_ARG) => {
                in_share = false;
                options.register_vcam = true;
            }
            Some(sys::vcam::UNREGISTER_ARG) => {
                in_share = false;
                options.unregister_vcam = true;
            }
            Some(send_to::ARG) => {
                in_share = false;
                let device = args.next().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
                options.send_to = Some((device, Vec::new()));
            }
            Some(sys::jumplist::ARG) => {
                in_share = false;
                options.task =
                    args.next().map(|a| a.to_string_lossy().into_owned()).filter(|s| !s.is_empty());
            }
            Some(sys::share_target::ARG) => {
                in_share = true;
            }
            _ if in_share && !arg.to_string_lossy().starts_with('-') => {
                share_targets.push(arg.to_string_lossy().into_owned());
            }
            // File managers add the chosen files after the entry's arguments.
            _ if !arg.to_string_lossy().starts_with('-') => paths.push(PathBuf::from(arg)),
            // Qt reads its own options; ignore everything else.
            _ => {
                in_share = false;
            }
        }
    }
    if let Some((_, files)) = &mut options.send_to {
        *files = paths;
        // Sending doesn't need the window.
        options.minimized = true;
    } else if share_targets.is_empty() && !paths.is_empty() {
        // Desktop entry `Exec=g7link-desktop %U` passes URLs or dropped files
        // as positional arguments without `--share`.
        share_targets = paths.into_iter().map(|p| p.to_string_lossy().into_owned()).collect();
    }
    if matches!(options.task.as_deref(), Some("send-clipboard" | "find-phone" | "take-photo"))
        || options.task.as_deref().is_some_and(recorder::is_task)
    {
        options.minimized = true;
    }
    if !share_targets.is_empty() {
        let payload = sys::share_target::parse_targets(&share_targets);
        if !payload.is_empty() {
            options.share = Some(payload);
            options.minimized = true;
        }
    }
    options
}

fn default_data_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("G7Link")
}

/// The data folder holds messages, notifications, contacts and logs, so only
/// the user may open it. Earlier versions left it, and the database, logs and
/// lists in it, readable by every account on the computer.
fn make_data_dir_private(data_dir: &Path) {
    let restrict = |path: &Path, mode: u32| {
        if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)) {
            eprintln!("g7link: can't restrict {}: {e}", path.display());
        }
    };
    restrict(data_dir, 0o700);
    for dir in [data_dir.to_path_buf(), logging::logs_dir(data_dir)] {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            // The entry's own type: a symlink is left alone, not followed.
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            if entry.metadata().is_ok_and(|m| m.permissions().mode() & 0o077 != 0) {
                restrict(&entry.path(), 0o600);
            }
        }
    }
}

/// Network changes come in bursts; tell the core once things settle.
fn watch_network() {
    static PENDING: AtomicBool = AtomicBool::new(false);
    sys::net::watch(|| {
        if PENDING.swap(true, Ordering::AcqRel) {
            return;
        }
        core_host::spawn(async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            PENDING.store(false, Ordering::Release);
            core_host::refresh_wake().await;
            if let Some(node) = core_host::node() {
                tracing::debug!("network changed");
                node.network_changed().await;
            }
        });
    });
}

/// Phone notifications as desktop notifications, sent by "G7 Link" with the
/// app's icon (written as a PNG, which the notification server needs as a
/// file).
fn start_toasts() {
    let icon = core_host::host().data_dir.join("cache").join("g7link.png");
    sys::toast::start(icon, notifications::on_toast);
}

/// Removes what the app set up on this PC: the "Send to" entries, the file
/// manager's phone bookmarks, open notifications, the menu entry and starting
/// with the computer. Unloading the webcam module needs administrator rights.
fn uninstall() {
    tracing::info!("uninstalling");
    if let Err(e) = send_to::remove_all() {
        tracing::warn!(error = %e, "can't remove the Send to entries");
    }
    storage::unregister_all();
    let _ = sys::vcam::unregister_module();
    sys::toast::unregister();
    sys::jumplist::unregister();
    startup::remove();
}

/// The Android app released with this build.
fn phone_app_url() -> String {
    let version = env!("CARGO_PKG_VERSION");
    format!("{}v{version}/G7Link-{version}-android.apk", feed::RELEASE_DOWNLOADS)
}

/// Prints where to get the Android app, and a QR code of it to scan with the
/// phone.
fn print_phone_app() {
    use std::io::IsTerminal;

    let url = phone_app_url();
    match qr::terminal(&url, std::io::stdout().is_terminal()) {
        Ok(code) => print!("{code}"),
        Err(e) => eprintln!("g7link: couldn't draw the QR code: {e}"),
    }
    println!("Scan it with your phone's camera to get the G7 Link app, or open:");
    println!("{url}");
}

fn install_panic_logging() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!("panic: {info}");
        default(info);
    }));
}

fn main() -> ExitCode {
    let options = parse_options();
    if options.version {
        println!("g7link-desktop {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    if options.phone_app {
        print_phone_app();
        return ExitCode::SUCCESS;
    }
    if options.register_vcam {
        return match sys::vcam::register_module() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("g7link: register-vcam failed: {e}");
                ExitCode::FAILURE
            }
        };
    }
    if options.unregister_vcam {
        return match sys::vcam::unregister_module() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("g7link: unregister-vcam failed: {e}");
                ExitCode::FAILURE
            }
        };
    }
    // The check starts the whole app, so never on the user's own data.
    if options.ui_check && options.data_dir.is_none() {
        eprintln!("g7link: --ui-check needs --data-dir");
        return ExitCode::FAILURE;
    }
    let data_dir = options.data_dir.clone().unwrap_or_else(default_data_dir);
    if let Err(e) = std::fs::create_dir_all(&data_dir) {
        eprintln!("g7link: can't create {}: {e}", data_dir.display());
        return ExitCode::FAILURE;
    }
    make_data_dir_private(&data_dir);
    logging::init(&data_dir);
    install_panic_logging();
    // Home and the other phone pages only load with a paired phone, and a
    // page that fails to load must fail the check.
    if options.ui_check
        && let Err(e) = g7link_core::add_ui_check_phone(&data_dir)
    {
        eprintln!("g7link: --ui-check: can't add the pretend phone: {e}");
        return ExitCode::FAILURE;
    }
    tracing::info!(version = env!("CARGO_PKG_VERSION"), minimized = options.minimized, "starting");

    if options.uninstall {
        uninstall();
    }
    let request = if options.quit || options.uninstall {
        Request::Quit
    } else if let Some((device, paths)) = options.send_to.clone() {
        Request::Send { device, paths }
    } else if let Some(shared) = options.share.clone() {
        Request::Share { files: shared.files, url: shared.url, text: shared.text }
    } else if let Some(action) = options.task.clone() {
        Request::Task { action }
    } else {
        Request::Show
    };
    let instance = match single_instance::acquire(&data_dir) {
        // Nothing running to quit.
        Ok(Instance::Primary(_)) if request == Request::Quit => return ExitCode::SUCCESS,
        Ok(Instance::Primary(primary)) => Some(&*Box::leak(Box::new(primary))),
        Ok(Instance::Secondary) => {
            // Without the request, the running instance still shows itself.
            let left = launch::queue(&data_dir, &request);
            if let Err(e) = &left {
                tracing::warn!(error = %e, "can't pass the request on");
            }
            single_instance::wake(&data_dir, left.is_err());
            tracing::info!("already running; passed the request on");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            tracing::warn!(error = %e, "single-instance check failed; continuing");
            None
        }
    };

    // Logging out or shutting down sends SIGTERM: quit as Quit does, so
    // phone storage is unmounted instead of left behind.
    sys::quit_on_signals(bridge::app::request_quit);
    sys::jumplist::register(options.data_dir.as_deref());
    if let Err(e) = core_host::start(data_dir.clone(), Arc::new(DesktopPlatform)) {
        tracing::error!(error = %e, "can't start the core runtime");
        return ExitCode::FAILURE;
    }
    // The node starts in the background, so wait for it: the beacon carries
    // its device ID.
    core_host::spawn(async {
        if let Some(node) = core_host::wait_for_node().await {
            sys::ble_beacon::start(node.device_id());
            // Once the beacon worker has looked at BlueZ.
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            ble_link::started();
        }
    });
    core_host::host().hub.update(|s| {
        notification_store::load(&data_dir, s);
        state::Changes::APPS | state::Changes::HISTORY
    });
    notification_store::start(data_dir.clone());
    std::thread::spawn(notifications::prune_images);
    watch_network();
    hotspot::start();
    sys::text_focus::watch(remote::text_focus_changed, remote::text_state_changed, remote::keep_app_icon);
    start_toasts();
    // The Share sheet and notification buttons, after an update (#84).
    clipboard::start();
    sys::smtc::start(media::on_flyout);
    sys::media_sessions::start(media::local_changed);
    deck::init(&data_dir);
    agents::start();
    let settings = settings::Settings::load(&data_dir);
    settings.apply_runtime();
    clipboard::set_auto_send(settings.auto_clipboard);
    clipboard::set_history_enabled(settings.clipboard_history);
    clipboard::set_suggest_actions(settings.suggest_clipboard_actions);
    notifications::set_auto_copy_otp(settings.auto_copy_otp);
    notifications::set_sync_dnd(settings.sync_dnd);
    notifications::set_hold_when_locked(settings.hold_when_locked);
    notifications::start_lock_watch();
    calls::set_pause_media_on_call(settings.pause_media_on_call);
    calls::keep_phone_media_on_phone();
    pc_mirror::set_mute_while_watched(settings.mute_while_watched);
    recordings::init(&settings);
    send_to::set_enabled(settings.send_to_menu);
    battery::set_enabled(settings.battery_alerts);
    storage::start();
    folder_sync::start_poller();
    photo_backup::start();
    webcam::init(&settings);
    phone_mic::init(&settings);
    local_api::init(&settings);
    sys::tray::update_hotkeys(settings.hotkeys());
    recorder::init();
    let updated_from = updater::note_running_version(&data_dir);
    if updated_from.is_some() {
        let asked = settings::Settings::update(&data_dir, |s| {
            s.ask_for_star_after_update();
        });
        if let Err(e) = asked {
            tracing::warn!(error = %e, "can't save settings");
        }
    }
    // A test instance (own data folder) leaves the user's menu and sign-in
    // alone.
    if options.data_dir.is_none() {
        send_to::start();
        startup::start(settings.start_with_windows);
        updater::set_auto(settings.auto_update);
        // Kept from the first run: going by the version alone, a nightly install
        // would leave Nightly as soon as it took a release.
        let channel = version::Channel::parse(&settings.update_channel).unwrap_or_else(|| {
            let own = updater::channel();
            let kept = settings::Settings::update(&data_dir, |s| s.update_channel = own.as_str().into());
            if let Err(e) = kept {
                tracing::warn!(error = %e, "can't save settings");
            }
            own
        });
        updater::set_channel(channel);
        updater::start();
        match (updated_from, options.updated) {
            (Some(previous), _) => updater::announce_update(previous, !options.minimized),
            // Reopened by the relauncher, still on this version.
            (None, true) => updater::announce_update_failed(!options.minimized),
            (None, false) => {}
        }
    }
    // Requests left while no instance was running, then this launch's own.
    for waiting in launch::drain(&data_dir) {
        if matches!(
            waiting,
            Request::Send { .. } | Request::Share { .. } | Request::TaskNotify { .. } | Request::Task { .. }
        ) {
            send_to::handle(waiting);
        }
    }
    if matches!(request, Request::Send { .. } | Request::Share { .. } | Request::Task { .. }) {
        send_to::handle(request);
    }

    if options.ui_check {
        bridge::app::set_ui_check();
        bridge::native::ffi::prepare_qt_for_ui_check();
    } else {
        bridge::native::ffi::prepare_qt(&logging::logs_dir(&data_dir).to_string_lossy());
    }
    bridge::native::ffi::set_ui_scale(i32::from(settings::Settings::load(&data_dir).ui_scale));
    let mut app = bridge::native::ffi::create_qt_app();
    if let Some(mut app) = app.as_mut() {
        app.as_mut().set_application_name(&QString::from("G7Link"));
        app.as_mut().set_application_version(&QString::from(env!("CARGO_PKG_VERSION")));
    }
    // Before any QML loads, so every string is right on the first pass.
    i18n::install(&settings::Settings::load(&data_dir).language);
    bridge::native::ffi::keep_running_without_windows();
    // Text falls back to system fonts if these are missing, so it's not fatal.
    let fonts = bridge::native::ffi::load_bundled_fonts();
    if fonts < BUNDLED_FONTS {
        tracing::warn!(loaded = fonts, expected = BUNDLED_FONTS, "some bundled fonts didn't load");
    }
    for size in [16, 20, 24, 32, 40, 48, 64, 256] {
        bridge::native::ffi::add_app_icon_image(size, &mark::render(size as usize));
    }
    bridge::native::ffi::apply_app_icon();

    if let Some(instance) = instance {
        let data_dir = data_dir.clone();
        instance.watch(move |show| {
            let requests = launch::drain(&data_dir);
            if show && requests.is_empty() {
                bridge::app::request_activation();
            }
            requests.into_iter().for_each(send_to::handle);
        });
    }

    let mut engine = QQmlApplicationEngine::new();
    if let Some(mut engine) = engine.as_mut() {
        bridge::native::ffi::register_qml_app_engine(engine.as_mut());
        engine.load(&QUrl::from("qrc:/qt/qml/app/g7link/qml/App.qml"));
    }
    if options.ui_check {
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(UI_CHECK_SECONDS));
            bridge::app::request_quit();
        });
    }
    let code = if bridge::app::is_quit_requested() { 0 } else { app.as_mut().map_or(1, |app| app.exec()) };

    tracing::info!(code, "shutting down");
    // QML first (it holds references into Qt), then the core.
    drop(engine);
    mirror::stop_decoders();
    pc_audio_stream::set_enabled(false);
    pc_capture::shutdown();
    recorder::shutdown();
    pc_mirror::stop_all();
    local_api::stop();
    sys::ble_beacon::stop();
    webcam::shutdown();
    storage::shutdown();
    sys::net::stop();
    core_host::shutdown();
    drop(app);
    if options.ui_check {
        let problems = bridge::native::ffi::qml_problem_count();
        if problems > 0 {
            eprintln!("g7link: --ui-check: {problems} QML warning(s) or error(s), see above");
            return ExitCode::FAILURE;
        }
        eprintln!("g7link: --ui-check: no QML warnings");
    }
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

#[cfg(test)]
mod tests {
    /// Qt gives its windows the icon of this exact name, or else a generic one.
    use std::ffi::OsString;

    use super::*;

    #[test]
    fn parse_options_recognizes_share_flag() {
        let opts = parse_options_from(
            ["--data-dir", "/tmp/g7link-test", "--share", "/tmp/photo.jpg", "https://example.com"]
                .into_iter()
                .map(OsString::from),
        );
        assert_eq!(opts.data_dir, Some(PathBuf::from("/tmp/g7link-test")));
        assert!(opts.minimized);
        assert_eq!(
            opts.share,
            Some(sys::share_target::SharedPayload {
                files: vec![PathBuf::from("/tmp/photo.jpg")],
                url: Some("https://example.com".into()),
                text: None,
            })
        );
    }

    #[test]
    fn parse_options_recognizes_ui_check_flag() {
        let opts = parse_options_from(
            ["--ui-check", "--data-dir", "/tmp/g7link-test"].into_iter().map(OsString::from),
        );
        assert!(opts.ui_check);
        assert!(!opts.minimized);
        assert_eq!(opts.data_dir, Some(PathBuf::from("/tmp/g7link-test")));
        assert!(!parse_options_from(["--minimized"].into_iter().map(OsString::from)).ui_check);
    }

    #[test]
    fn parse_options_recognizes_task_flag() {
        let find_opts = parse_options_from(
            ["--data-dir", "/tmp/g7link-test", "--task", "find-phone"].into_iter().map(OsString::from),
        );
        assert_eq!(find_opts.data_dir, Some(PathBuf::from("/tmp/g7link-test")));
        assert_eq!(find_opts.task.as_deref(), Some("find-phone"));
        assert!(find_opts.minimized);

        let timeline_opts = parse_options_from(
            ["--data-dir", "/tmp/g7link-test", "--task", "open-timeline"].into_iter().map(OsString::from),
        );
        assert_eq!(timeline_opts.task.as_deref(), Some("open-timeline"));
        assert!(!timeline_opts.minimized);
    }

    #[test]
    fn the_phone_app_is_the_apk_released_with_this_version() {
        let version = env!("CARGO_PKG_VERSION");
        let url = phone_app_url();
        assert!(url.starts_with(feed::RELEASE_DOWNLOADS));
        assert!(url.ends_with(&format!("/v{version}/G7Link-{version}-android.apk")), "{url}");
    }

    #[test]
    fn parse_options_recognizes_version_and_positional_desktop_uris() {
        let ver = parse_options_from(["--version"].into_iter().map(OsString::from));
        assert!(ver.version);
        let phone_app = parse_options_from(["--phone-app"].into_iter().map(OsString::from));
        assert!(phone_app.phone_app);

        let web_opts = parse_options_from(["https://example.com"].into_iter().map(OsString::from));
        assert!(web_opts.minimized);
        assert_eq!(
            web_opts.share,
            Some(sys::share_target::SharedPayload {
                files: Vec::new(),
                url: Some("https://example.com".into()),
                text: None,
            })
        );

        {
            let uri_opts = parse_options_from(["tel:+15551234567"].into_iter().map(OsString::from));
            assert!(uri_opts.minimized);
            assert_eq!(
                uri_opts.share,
                Some(sys::share_target::SharedPayload {
                    files: Vec::new(),
                    url: Some("tel:+15551234567".into()),
                    text: None,
                })
            );
        }
    }
}
