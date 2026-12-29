// SPDX-License-Identifier: GPL-3.0-or-later
//! `AppController`: app-wide state and commands for QML (core status, this
//! PC, capabilities, ringing, appearance) plus the tray icon.

use std::{pin::Pin, sync::atomic::Ordering};

use cxx_qt_lib::{QString, QStringList};

use crate::{core_host, sys::tray};

mod any_thread;
mod clipboard;
mod guide;
mod home;
mod initialize;
mod palette;
mod phones;
mod prompts;
mod refresh;
mod relays;
mod retention;
mod shelf;
mod shelf_items;
mod tasks;
#[cfg(test)]
mod tests;
mod upkeep;

use any_thread::{CONTROLLER, UI_CHECK};
pub(crate) use any_thread::{
    describe, open_dialer, show_dismissed, show_message, show_message_with_action, show_offline_queued_toast,
    show_page, show_update, toggle_notifications_pause,
};
pub use any_thread::{is_quit_requested, request_activation, request_quit, set_ui_check};
use home::{note_interactive, release_home_summary};
pub(crate) use home::{on_home_event, update_home_calls, update_home_sms};
pub(super) use refresh::devices_shown;
pub use shelf::{is_shelf_open, toggle_shelf_from_anywhere};
pub use tasks::handle_jump_task;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qmap.h");
        type QMap_QString_QVariant = cxx_qt_lib::QMap<cxx_qt_lib::QMapPair_QString_QVariant>;
        include!("cxx-qt-lib/qlist.h");
        type QList_QVariant = cxx_qt_lib::QList<cxx_qt_lib::QVariant>;
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        /// "starting", "ready" or "failed".
        #[qproperty(QString, status)]
        #[qproperty(QString, error)]
        /// This PC's name and device ID, as phones see them.
        #[qproperty(QString, device_name)]
        #[qproperty(QString, device_id)]
        /// This PC's distribution as a mark token ("" when it has none) and
        /// its name and version ("Ubuntu 26.04"), read once at start.
        #[qproperty(QString, distro)]
        #[qproperty(QString, os_label)]
        #[qproperty(bool, has_devices)]
        /// Bumped whenever any capability matrix changes, so bindings that
        /// call `featureState` re-evaluate.
        #[qproperty(i32, caps_revision)]
        /// Pop-ups for phone notifications are paused.
        #[qproperty(bool, notifications_paused)]
        /// Bumped when a device toggle is changed from this PC.
        #[qproperty(i32, toggles_revision)]
        /// Bumped whenever a phone's quick settings toggles change.
        #[qproperty(i32, phone_toggles_revision)]
        /// Name of the device making this PC ring ("" when not ringing).
        #[qproperty(QString, ringing_from)]
        #[qproperty(QStringList, ringing_devices)]
        #[qproperty(bool, system_dark)]
        #[qproperty(bool, reduce_motion)]
        /// KDE's animation speed: durations are multiplied by it (1 is normal).
        #[qproperty(f64, motion_factor)]
        /// Battery saver is on: decorative animation rests.
        #[qproperty(bool, power_saver)]
        /// G7 Linux's current light and dark themes, for "Match G7 Linux", as
        /// JSON: `{ light, dark }`, each `{ name, dark, colors }` (colors null: G7's own).
        #[qproperty(QString, launcher_theme)]
        /// Whether the desktop shows this app's notifications.
        #[qproperty(bool, toasts_enabled)]
        #[qproperty(QString, version)]
        /// The Connection Doctor's findings, as JSON: [{ id, outcome:
        /// "ok" | "warn" | "fail", title, detail, fix? }].
        #[qproperty(QString, doctor_checks)]
        /// The last times a device was offline, newest first, as JSON: [{ device, label,
        /// started, ended }], in Unix seconds (`ended` 0: still offline). "" until known.
        #[qproperty(QString, doctor_drops)]
        /// Checking, or fixing.
        #[qproperty(bool, doctor_busy)]
        #[qproperty(QString, relay_probes)]
        #[qproperty(bool, relay_check_busy)]
        /// This copy updates itself (it's installed).
        #[qproperty(bool, can_update)]
        /// A newer version that's available ("" when none).
        #[qproperty(QString, update_version)]
        /// It's installed already, and starts once G7 Link relaunches.
        #[qproperty(bool, update_installed)]
        /// That version for its dialog, as JSON: { title, short, size, password, installed,
        /// news: [{ kind: "added" | "changed" | "fixed", text }], notes } ("" when none).
        #[qproperty(QString, update_details)]
        /// This version, just installed, as JSON: { version, from, news, notes }
        /// ("" when it isn't new, or the user has seen it).
        #[qproperty(QString, updated)]
        /// Why the last try to update didn't work, until the next one.
        #[qproperty(QString, update_problem)]
        /// Checking for or installing an update.
        #[qproperty(bool, update_busy)]
        /// How far the update's download is, 0 to 1 (-1: not downloading,
        /// or the size isn't known yet).
        #[qproperty(f64, update_progress)]
        /// What the update is doing ("" when idle).
        #[qproperty(QString, update_status)]
        /// Device ID and name of a phone asking to control this PC for the
        /// first time while `remote_input` is off ("" when none).
        #[qproperty(QString, remote_prompt_device_id)]
        #[qproperty(QString, remote_prompt_device_name)]
        /// Device ID and name of a phone asking to use Bluetooth with this PC
        /// while `ble_link` is off ("" when none).
        #[qproperty(QString, ble_prompt_device_id)]
        #[qproperty(QString, ble_prompt_device_name)]
        /// Device ID and name of a phone asking to use Agents on this PC for
        /// the first time while its `agents` toggle is off ("" when none).
        #[qproperty(QString, agents_prompt_device_id)]
        #[qproperty(QString, agents_prompt_device_name)]
        /// Device ID and name of a phone asking to see the sessions started on
        /// this PC while its `agent_sessions` toggle is off ("" when none).
        #[qproperty(QString, agent_sessions_prompt_device_id)]
        #[qproperty(QString, agent_sessions_prompt_device_name)]
        /// Device ID and name of a phone asking to reply into sessions started
        /// on this PC while its `agent_reply` toggle is off ("" when none).
        #[qproperty(QString, agent_reply_prompt_device_id)]
        #[qproperty(QString, agent_reply_prompt_device_name)]
        /// Device ID and name of a phone asking to view this PC's screen
        /// while `pc_mirror` is off ("" when none), plus active sharing indicator.
        #[qproperty(QString, pc_mirror_prompt_device_id)]
        #[qproperty(QString, pc_mirror_prompt_device_name)]
        #[qproperty(bool, pc_mirror_active)]
        #[qproperty(QString, pc_mirror_device_name)]
        /// Whether the presentation laser pointer overlay is showing, and its
        /// normalized position on the primary screen (`0.0..=1.0`).
        #[qproperty(bool, laser_active)]
        #[qproperty(f32, laser_x)]
        #[qproperty(f32, laser_y)]
        /// Primary physical adapter used for Wake-on-LAN ("" when none).
        #[qproperty(QString, wake_adapter)]
        /// `"enabled"`, `"disabled"`, `"unknown"`, or `"none"`.
        #[qproperty(QString, wake_state)]
        /// True when `wake_adapter` is wired Ethernet, false for Wi-Fi or none.
        #[qproperty(bool, wake_wired)]
        /// Selected navigation page and device index, kept in Rust across tray
        /// unloads so the window can be destroyed in the background.
        #[qproperty(QString, current_page)]
        #[qproperty(i32, current_device)]
        /// Phone number to pre-fill in the Calls page dialer when opened from a
        /// clipboard context chip ("" when none).
        #[qproperty(QString, pending_dial)]
        /// Encrypted local clipboard history as JSON:
        /// `[{ id, kind, text, imageDataUrl, deviceName, incoming, timestamp, pinned }]`.
        #[qproperty(QString, clipboard_history)]
        /// Latest 4 timeline entries for the Home page card, as JSON.
        #[qproperty(QString, timeline_preview)]
        /// Bumped whenever the Home card's summary (unread messages, missed calls,
        /// latest photo) changes for the watched phone.
        #[qproperty(i32, home_summary_revision)]
        /// Continuity Camera state (in-flight request and fallback paste prompt).
        #[qproperty(bool, continuity_camera_busy)]
        #[qproperty(QString, continuity_camera_status)]
        #[qproperty(QString, continuity_camera_mode)]
        #[qproperty(bool, continuity_paste_prompt_visible)]
        #[qproperty(QString, continuity_paste_prompt_title)]
        #[qproperty(QString, continuity_paste_prompt_body)]
        #[qproperty(QString, continuity_paste_target_name)]
        /// Command Palette state and latest open latency measurement.
        #[qproperty(bool, command_palette_open)]
        #[qproperty(QString, command_palette_results)]
        #[qproperty(f64, command_palette_open_ms)]
        /// Local storage and retention counts/sizes for Settings → Data & storage, as JSON.
        #[qproperty(QString, data_retention_summary)]
        /// LocalSend LAN sharing state and discovered peers (`[{ id, alias, deviceModel, deviceType, fingerprint, ip, port, protocol }]`).
        #[qproperty(bool, localsend_enabled)]
        #[qproperty(bool, localsend_receiving)]
        #[qproperty(QString, localsend_peers_json)]
        /// Slide-out edge Shelf state and JSON items (`""` while closed so nothing runs while hidden).
        #[qproperty(bool, shelf_open)]
        #[qproperty(QString, shelf_items)]
        /// Pre-encoded QR code path and module size for the Android release APK link.
        #[qproperty(QString, apk_qr_path)]
        #[qproperty(i32, apk_qr_size)]
        #[qproperty(QString, apk_qr_svg)]
        /// In-app Features Guide reader sheet state and markdown/plain text body.
        #[qproperty(bool, guide_doc_open)]
        #[qproperty(QString, guide_doc_title)]
        #[qproperty(QString, guide_doc_body)]
        /// Control target ID highlighted by `"Show me"` in the Features guide (`""` when none).
        #[qproperty(QString, highlight_target)]
        type AppController = super::AppControllerRust;

        /// Enables or disables LocalSend LAN discovery and file sharing.
        #[qinvokable]
        fn toggle_localsend(self: Pin<&mut AppController>, enabled: bool);
        /// Triggers an immediate LocalSend multicast/HTTP discovery announcement.
        #[qinvokable]
        fn refresh_localsend(self: Pin<&mut AppController>);

        /// The primary display's work area in physical pixels: `{x, y, width, height}`
        /// (empty when unknown). QML divides by `Screen.devicePixelRatio`.
        #[qinvokable]
        fn work_area(self: &AppController) -> QMap_QString_QVariant;

        /// Toggles the slide-out Shelf panel at the screen edge without stealing focus.
        #[qinvokable]
        fn toggle_shelf(self: Pin<&mut AppController>);
        /// Hides the Shelf panel and releases its cached items.
        #[qinvokable]
        fn close_shelf(self: Pin<&mut AppController>);
        /// Recomputes the Shelf items while the Shelf is open.
        #[qinvokable]
        fn refresh_shelf(self: Pin<&mut AppController>);
        /// Keeps the Shelf window on top without taking focus or a taskbar entry.
        #[qinvokable]
        fn style_shelf_window(self: &AppController);
        /// Starts a native OS drag-out operation for a Shelf item (photo, screenshot, clip, or file).
        #[qinvokable]
        fn start_shelf_drag(
            self: &AppController,
            kind: &QString,
            id_or_path: &QString,
            text: &QString,
        ) -> bool;
        /// Sends files, images, links, or text dropped onto the Shelf to the active phone.
        #[qinvokable]
        fn drop_to_shelf(self: &AppController, urls: &QList_QVariant, text: &QString);
        /// Opens, reveals, saves, or copies a Shelf item.
        #[qinvokable]
        fn activate_shelf_item(self: &AppController, kind: &QString, action: &QString, id_or_path: &QString);

        /// Asks a paired device to ring (or stop).
        #[qinvokable]
        fn ring(self: Pin<&mut AppController>, device: &QString, on: bool);
        /// Stops this PC ringing.
        #[qinvokable]
        fn stop_ringing(self: Pin<&mut AppController>);
        /// Allows a paired phone to control this PC's mouse and keyboard (from
        /// the one-time prompt sheet).
        #[qinvokable]
        fn allow_remote_input(self: Pin<&mut AppController>, device: &QString);
        /// Dismisses the one-time remote input prompt without enabling the toggle.
        #[qinvokable]
        fn dismiss_remote_prompt(self: Pin<&mut AppController>);
        /// Lets the phone in the Agents prompt use Agents on this PC (turns
        /// its `agents` toggle on), then closes the prompt.
        #[qinvokable]
        fn allow_agents_prompt(self: Pin<&mut AppController>);
        /// Closes the Agents prompt without allowing it.
        #[qinvokable]
        fn dismiss_agents_prompt(self: Pin<&mut AppController>);
        /// Lets the phone in the sessions prompt see the sessions started on
        /// this PC (turns its `agent_sessions` toggle on), then closes the prompt.
        #[qinvokable]
        fn allow_agent_sessions_prompt(self: Pin<&mut AppController>);
        /// Closes the sessions prompt without allowing it.
        #[qinvokable]
        fn dismiss_agent_sessions_prompt(self: Pin<&mut AppController>);
        /// Lets the phone in the reply prompt type replies into sessions on
        /// this PC (turns its `agent_reply` toggle on), then closes the prompt.
        #[qinvokable]
        fn allow_agent_reply_prompt(self: Pin<&mut AppController>);
        /// Closes the reply prompt without allowing it.
        #[qinvokable]
        fn dismiss_agent_reply_prompt(self: Pin<&mut AppController>);
        /// Lets a paired phone use Bluetooth with this PC (from its prompt sheet).
        #[qinvokable]
        fn allow_ble_link(self: Pin<&mut AppController>, device: &QString);
        /// Closes the Bluetooth prompt without allowing it: the phone is told no.
        #[qinvokable]
        fn dismiss_ble_prompt(self: Pin<&mut AppController>);
        /// Allows a paired phone to view this PC's screen for the current session only.
        #[qinvokable]
        fn allow_pc_mirror_once(self: Pin<&mut AppController>, device: &QString);
        /// Allows a paired phone to view this PC's screen and enables `pc_mirror` for that device.
        #[qinvokable]
        fn allow_pc_mirror_device(self: Pin<&mut AppController>, device: &QString);
        /// Dismisses the reverse-mirror consent prompt without allowing screen capture.
        #[qinvokable]
        fn dismiss_pc_mirror_prompt(self: Pin<&mut AppController>);
        /// Immediately stops sharing this PC's screen with any phone.
        #[qinvokable]
        fn stop_pc_mirror(self: Pin<&mut AppController>);
        /// Reconnects to phones that aren't connected and syncs connected
        /// ones (notifications, media).
        #[qinvokable]
        fn sync_now(self: Pin<&mut AppController>);
        /// Pauses or resumes pop-ups for phone notifications.
        #[qinvokable]
        fn toggle_notifications_paused(self: Pin<&mut AppController>);
        #[qinvokable]
        fn unpair(self: Pin<&mut AppController>, device: &QString);

        /// Stops reconnecting to a paired phone by itself, or starts again.
        #[qinvokable]
        #[cxx_name = "setReconnect"]
        fn set_reconnect(self: Pin<&mut AppController>, device: &QString, on: bool);

        /// `{ state, limit, action, target, minutes, reason }` for a feature
        /// of a device (see docs/architecture/capabilities.md).
        #[qinvokable]
        fn feature_state(self: &AppController, device: &QString, feature: &QString) -> QMap_QString_QVariant;
        /// `[{ name, on }]`: what the user allows this device to do.
        #[qinvokable]
        fn device_toggles(self: &AppController, device: &QString) -> QList_QVariant;
        /// The Wi-Fi networks this PC has saved, as a JSON array of names.
        #[qinvokable]
        #[cxx_name = "wifiNetworks"]
        fn wifi_networks(self: &AppController) -> QString;
        /// The saved network the PC joins when this phone turns its hotspot on ("" for none).
        #[qinvokable]
        #[cxx_name = "hotspotNetwork"]
        fn hotspot_network(self: &AppController, device: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "setHotspotNetwork"]
        fn set_hotspot_network(self: &AppController, device: &QString, network: &QString);
        #[qinvokable]
        fn set_device_toggle(self: Pin<&mut AppController>, device: &QString, name: &QString, on: bool);
        /// Latest quick settings toggles for a phone as JSON (`""` when unknown).
        #[qinvokable]
        fn phone_toggles(self: &AppController, device: &QString) -> QString;
        /// Changes one quick settings toggle on a phone (`id`: `"dnd"`,
        /// `"ringer"`, `"flashlight"`, `"volume"`, `"brightness"`, `"wifi"`,
        /// `"bluetooth"`).
        #[qinvokable]
        fn set_phone_toggle(self: Pin<&mut AppController>, device: &QString, id: &QString, value: &QString);

        /// Sends what's copied on this PC to a device.
        #[qinvokable]
        #[cxx_name = "sendClipboard"]
        fn send_clipboard(self: &AppController, device: &QString);
        /// Sends an item from local clipboard history to a device (or queues it when offline).
        #[qinvokable]
        fn send_clipboard_history(self: &AppController, device: &QString, id: &QString);
        /// Copies an item from local clipboard history back to the PC clipboard.
        #[qinvokable]
        fn copy_clipboard_history(self: &AppController, id: &QString);
        /// Pins or unpins an item in local clipboard history.
        #[qinvokable]
        fn pin_clipboard_history(self: &AppController, id: &QString, pinned: bool);
        /// Deletes one item from local clipboard history.
        #[qinvokable]
        fn delete_clipboard_history(self: &AppController, id: &QString);
        /// Clears all items from local clipboard history.
        #[qinvokable]
        fn clear_clipboard_history(self: &AppController);
        /// Runs the suggested action for the most recently received clipboard item.
        #[qinvokable]
        fn run_clip_suggestion(self: &AppController);
        /// Hands off a web link, video URL (with timestamp), `geo:` URI, or street address to a phone.
        #[qinvokable]
        fn open_link_on_phone(self: &AppController, device: &QString, text: &QString);
        /// Whether `text` is a web link, video URL, `geo:` URI, or street address that can be handed off.
        #[qinvokable]
        fn is_handoff_text(self: &AppController, text: &QString) -> bool;

        /// Starts a Continuity Camera capture (`"photo"` or `"scan"`) on the active phone.
        #[qinvokable]
        fn start_continuity_camera(self: &AppController, mode: &QString);
        /// Cancels an active Continuity Camera capture request.
        #[qinvokable]
        fn cancel_continuity_camera(self: &AppController);
        /// Pastes the captured Continuity Camera image into the current external window.
        #[qinvokable]
        fn confirm_continuity_paste(self: &AppController);
        /// Dismisses the missing-window paste confirmation prompt, keeping the image on the clipboard.
        #[qinvokable]
        fn dismiss_continuity_paste(self: &AppController);

        /// Opens the Command Palette and populates initial results from local state.
        #[qinvokable]
        fn open_command_palette(self: Pin<&mut AppController>);
        /// Closes the Command Palette.
        #[qinvokable]
        fn close_command_palette(self: Pin<&mut AppController>);
        /// Updates the Command Palette search results for `query`.
        #[qinvokable]
        fn search_command_palette(self: Pin<&mut AppController>, query: &QString);
        /// Executes a Command Palette item by ID and closes the palette.
        #[qinvokable]
        fn run_command_palette(self: Pin<&mut AppController>, id: &QString);
        /// Records when the Command Palette UI finished rendering its first frame.
        #[qinvokable]
        fn note_command_palette_shown(self: Pin<&mut AppController>);

        /// Re-reads whether the desktop shows this app's notifications (the user
        /// may have changed it in Settings).
        #[qinvokable]
        #[cxx_name = "refreshToastsEnabled"]
        fn refresh_toasts_enabled(self: Pin<&mut AppController>);
        /// Whether the main window is showing (not hidden to the tray or
        /// minimized): links to devices are checked more often then.
        #[qinvokable]
        #[cxx_name = "setInteractive"]
        fn set_interactive(self: &AppController, on: bool);

        /// Opens the Connection Doctor and checks the connection.
        #[qinvokable]
        fn run_doctor(self: Pin<&mut AppController>);
        /// Whether this run is `--ui-check` (the main window then tours every
        /// screen once).
        #[qinvokable]
        fn is_ui_check(self: &AppController) -> bool;
        /// Checks the connection and this PC again without opening the
        /// Doctor (the welcome screen's checks).
        #[qinvokable]
        fn recheck_doctor(self: Pin<&mut AppController>);
        /// Runs one of the Doctor's fixes ("firewall", "network-settings",
        /// "reconnect"), then checks again.
        #[qinvokable]
        fn doctor_fix(self: Pin<&mut AppController>, fix: &QString);

        /// Checks for an update now and says what it found.
        #[qinvokable]
        fn check_for_updates(self: Pin<&mut AppController>);
        /// Looks quietly whether there's an update, or one was just installed (the
        /// window came to the front).
        #[qinvokable]
        fn look_for_update(self: &AppController);
        /// Downloads and installs the update found, or relaunches into the one
        /// that's installed.
        #[qinvokable]
        fn install_update(self: Pin<&mut AppController>);
        /// What came with this version was seen: `updated` empties.
        #[qinvokable]
        fn seen_updated(self: &AppController);

        /// The folder with the app's logs, as a file URL.
        #[qinvokable]
        fn logs_url(self: &AppController) -> QString;

        /// Opens a paired phone's storage folder in the file manager.
        #[qinvokable]
        fn open_phone_storage(self: &AppController, device: &QString);
        /// Tells the event-driven Home summary which phone the Home page is showing (`""` when hidden).
        #[qinvokable]
        fn watch_home_summary(self: &AppController, device: &QString);
        /// Glanceable Home summary for `device` as JSON.
        #[qinvokable]
        fn home_summary(self: &AppController, device: &QString) -> QString;
        /// Releases idle UI caches and trims the working set when closed to tray.
        #[qinvokable]
        fn trim_working_set(self: &AppController);

        /// Recomputes `data_retention_summary` from local stores and disk caches.
        #[qinvokable]
        fn refresh_data_retention(self: Pin<&mut AppController>);
        #[qinvokable]
        fn relay_snapshot(self: &AppController) -> QString;
        #[qinvokable]
        fn edit_relay(self: &AppController, url: &QString, action: &QString) -> QString;
        #[qinvokable]
        fn check_relays(self: Pin<&mut AppController>);
        #[qinvokable]
        fn network_interfaces(self: &AppController) -> QString;
        #[qinvokable]
        fn select_relay_interface(self: Pin<&mut AppController>, name: &QString) -> QString;
        /// Clears local notification history (in-memory, on-disk JSON, and cached notification images).
        #[qinvokable]
        fn clear_notification_history(self: Pin<&mut AppController>);
        /// Clears cached SMS/MMS threads, chat threads/messages, and downloaded attachment files.
        #[qinvokable]
        fn clear_message_cache(self: Pin<&mut AppController>);
        /// Clears cached photo thumbnails and viewer files on disk (without touching phone photos).
        #[qinvokable]
        fn clear_photo_thumbnails(self: Pin<&mut AppController>);
        /// Clears received file transfer history records (without deleting saved files in Downloads).
        #[qinvokable]
        fn clear_received_file_history(self: Pin<&mut AppController>);
        /// Clears all local histories and caches across all 6 categories while keeping paired devices and settings intact.
        #[qinvokable]
        fn clear_everything(self: Pin<&mut AppController>);
        /// Copies plain text to the clipboard and shows a confirmation toast.
        #[qinvokable]
        fn copy_text(self: &AppController, text: &QString);
        /// Loads a guide topic from `docs/guide/<doc_name>.md` (or built-in guide text) into the in-app reader sheet.
        #[qinvokable]
        fn open_guide_doc(self: Pin<&mut AppController>, doc_name: &QString);
        /// Closes the in-app Features Guide reader sheet.
        #[qinvokable]
        fn close_guide_doc(self: Pin<&mut AppController>);
        /// Sets `highlight_target` so the target control pulses with an accent ring for 2 seconds.
        #[qinvokable]
        fn trigger_highlight(self: Pin<&mut AppController>, target: &QString);
        /// Clears `highlight_target`.
        #[qinvokable]
        fn clear_highlight(self: Pin<&mut AppController>);

        /// A short message for the user (e.g. a command failed).
        #[qsignal]
        fn toast(self: Pin<&mut AppController>, message: QString);
        /// The phone didn't take a change to one of its quick settings.
        #[qsignal]
        #[cxx_name = "phoneToggleFailed"]
        fn phone_toggle_failed(self: Pin<&mut AppController>, device: QString, id: QString);
        /// A short message with a context action chip (e.g. a received clip).
        #[qsignal]
        fn toast_with_action(self: Pin<&mut AppController>, message: QString, action_label: QString);
        /// Show the main window (tray click, second launch).
        #[qsignal]
        fn activate_requested(self: Pin<&mut AppController>);
        /// The user chose Quit in the tray.
        #[qsignal]
        fn quit_requested(self: Pin<&mut AppController>);
        /// Show the update's dialog.
        #[qsignal]
        fn update_requested(self: Pin<&mut AppController>);
        /// Show the Connection Doctor.
        #[qsignal]
        fn doctor_requested(self: Pin<&mut AppController>);
        /// Open the Send files picker on the Home page.
        #[qsignal]
        fn file_picker_requested(self: Pin<&mut AppController>);
        /// Open the Handoff document picker on the Home page.
        #[qsignal]
        fn handoff_file_picker_requested(self: Pin<&mut AppController>);
    }

    impl cxx_qt::Threading for AppController {}
    impl cxx_qt::Initialize for AppController {}
}

#[derive(Default)]
pub struct AppControllerRust {
    status: QString,
    error: QString,
    device_name: QString,
    device_id: QString,
    distro: QString,
    os_label: QString,
    has_devices: bool,
    caps_revision: i32,
    notifications_paused: bool,
    toggles_revision: i32,
    phone_toggles_revision: i32,
    ringing_from: QString,
    ringing_devices: QStringList,
    system_dark: bool,
    reduce_motion: bool,
    motion_factor: f64,
    power_saver: bool,
    launcher_theme: QString,
    toasts_enabled: bool,
    version: QString,
    doctor_checks: QString,
    doctor_drops: QString,
    doctor_busy: bool,
    can_update: bool,
    update_version: QString,
    update_installed: bool,
    update_details: QString,
    updated: QString,
    update_problem: QString,
    update_busy: bool,
    update_progress: f64,
    update_status: QString,
    remote_prompt_device_id: QString,
    remote_prompt_device_name: QString,
    ble_prompt_device_id: QString,
    ble_prompt_device_name: QString,
    agents_prompt_device_id: QString,
    agents_prompt_device_name: QString,
    agent_sessions_prompt_device_id: QString,
    agent_sessions_prompt_device_name: QString,
    agent_reply_prompt_device_id: QString,
    agent_reply_prompt_device_name: QString,
    pc_mirror_prompt_device_id: QString,
    pc_mirror_prompt_device_name: QString,
    pc_mirror_active: bool,
    pc_mirror_device_name: QString,
    laser_active: bool,
    laser_x: f32,
    laser_y: f32,
    wake_adapter: QString,
    wake_state: QString,
    wake_wired: bool,
    current_page: QString,
    current_device: i32,
    pending_dial: QString,
    clipboard_history: QString,
    timeline_preview: QString,
    home_summary_revision: i32,
    continuity_camera_busy: bool,
    continuity_camera_status: QString,
    continuity_camera_mode: QString,
    continuity_paste_prompt_visible: bool,
    continuity_paste_prompt_title: QString,
    continuity_paste_prompt_body: QString,
    continuity_paste_target_name: QString,
    command_palette_open: bool,
    command_palette_results: QString,
    command_palette_open_ms: f64,
    data_retention_summary: QString,
    relay_probes: QString,
    relay_check_busy: bool,
    relay_check_generation: u64,
    relay_check_task: Option<tokio::task::AbortHandle>,
    localsend_enabled: bool,
    localsend_receiving: bool,
    localsend_peers_json: QString,
    shelf_open: bool,
    shelf_items: QString,
    /// The Shelf was asked to open and waits for its items.
    shelf_opening: bool,
    /// Counts the Shelf opening and closing, so items prepared for an earlier
    /// opening aren't shown.
    shelf_generation: u64,
    shelf_preparing: OneAtATime,
    apk_qr_path: QString,
    apk_qr_size: i32,
    apk_qr_svg: QString,
    guide_doc_open: bool,
    guide_doc_title: QString,
    guide_doc_body: QString,
    highlight_target: QString,
    last_tray_tooltip: String,
    tray: Option<tray::Tray>,
}

/// One background job at a time: asking while one runs asks for one more
/// after it, however many times it's asked.
#[derive(Debug, Default)]
struct OneAtATime {
    running: bool,
    again: bool,
}

impl OneAtATime {
    /// Whether to start a job now; otherwise one more is noted for after the
    /// running one.
    fn start(&mut self) -> bool {
        if self.running {
            self.again = true;
            return false;
        }
        self.running = true;
        true
    }

    /// The running job ended: whether to run the one more asked for meanwhile,
    /// which then counts as running.
    fn finish(&mut self) -> bool {
        self.running = std::mem::take(&mut self.again);
        self.running
    }
}

impl qobject::AppController {
    pub fn is_ui_check(&self) -> bool {
        UI_CHECK.load(Ordering::Acquire)
    }

    pub fn set_interactive(&self, on: bool) {
        core_host::set_interactive(on);
        note_interactive(on);
    }

    pub fn trim_working_set(&self) {
        release_home_summary();
        crate::webcam::release_idle_resources();
        crate::photos::release_idle_resources();
        crate::messages::release_idle_resources();
        crate::calls::release_idle_resources();
        super::native::ffi::trim_memory_caches();
    }

    pub fn work_area(&self) -> cxx_qt_lib::QMap<cxx_qt_lib::QMapPair_QString_QVariant> {
        let mut map = cxx_qt_lib::QMap::<cxx_qt_lib::QMapPair_QString_QVariant>::default();
        if let Some((x, y, w, h)) = crate::sys::work_area() {
            for (key, value) in [("x", x), ("y", y), ("width", w), ("height", h)] {
                map.insert(QString::from(key), cxx_qt_lib::QVariant::from(&value));
            }
        }
        map
    }

    pub fn trigger_highlight(mut self: Pin<&mut Self>, target: &QString) {
        // "__"-prefixed targets are internal test commands (window size, screenshots). In a
        // release build nothing may reach them, e.g. through `--task show-me:__grab__:...`.
        if !cfg!(debug_assertions) && String::from(target).starts_with("__") {
            return;
        }
        self.as_mut().set_highlight_target(target.clone());
    }

    pub fn clear_highlight(mut self: Pin<&mut Self>) {
        self.as_mut().set_highlight_target(QString::default());
    }
}

impl Drop for AppControllerRust {
    fn drop(&mut self) {
        if let Some(cell) = CONTROLLER.get() {
            *cell.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }
}
