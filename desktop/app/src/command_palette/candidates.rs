// SPDX-License-Identifier: GPL-3.0-or-later
//! What the palette offers: every action with the words it is found by.

use std::{collections::HashSet, path::PathBuf};

use g7link_core::{ClipboardItemKind, DeviceId, LinkState, SmsReplyKind, TimelineKind, sms_reply_kind};

use super::{PaletteCandidate, with_state};
use crate::{core_host, i18n::tr, settings::Settings};

/// Builds the full set of searchable Command Palette candidates synchronously
/// from in-memory state and local SQLite.
pub(super) fn build_candidates() -> Vec<PaletteCandidate> {
    let settings = Settings::load(&core_host::host().data_dir);
    let (devices, toggles_map, wake_subtitle) = core_host::host().hub.read(|s| {
        let devs: Vec<(usize, DeviceId, String, bool)> = s
            .devices
            .iter()
            .enumerate()
            .map(|(idx, d)| (idx, d.id, d.info.name.clone(), matches!(d.link, LinkState::Online { .. })))
            .collect();
        let wake_sub = match s.wake.primary() {
            Some(a) if s.wake.state_str() == "enabled" => tr!("CommandPalette", "Ready on %1", a.label),
            Some(a) => format!("{} ({})", a.label, s.wake.state_str()),
            None => tr!("CommandPalette", "Check Wake-on-LAN status in Settings"),
        };
        (devs, s.toggles.clone(), wake_sub)
    });

    let preferred = with_state(|s| s.preferred_device);
    let primary = preferred
        .and_then(|pref| devices.iter().find(|(_, id, _, online)| *id == pref && *online))
        .or_else(|| devices.iter().find(|(_, _, _, online)| *online))
        .or_else(|| preferred.and_then(|pref| devices.iter().find(|(_, id, _, _)| *id == pref)))
        .or_else(|| devices.first())
        .cloned();
    let multi = devices.len() > 1;

    let mut out = Vec::with_capacity(128);

    // 1. Primary phone quick commands ("Send clipboard", "Find my phone", "Open last photo", "Record voice", etc.)
    if let Some((_, dev_id, ref dev_name, online)) = primary {
        let status_badge = if online { dev_name.clone() } else { format!("{dev_name} (offline)") };
        out.push(PaletteCandidate {
            id: format!("action:send_clipboard:{dev_id}"),
            title: tr!("CommandPalette", "Send clipboard"),
            subtitle: tr!("CommandPalette", "Send copied text or image to %1", dev_name),
            category: "Actions".into(),
            icon: "clipboard".into(),
            badge: status_badge.clone(),
            shortcut: String::new(),
            keywords: format!("send clipboard copy paste share text image {dev_name}"),
            base_boost: 95,
        });
        out.push(PaletteCandidate {
            id: format!("action:ring:{dev_id}"),
            title: tr!("CommandPalette", "Find my phone"),
            subtitle: tr!("CommandPalette", "Make %1 ring at full volume", dev_name),
            category: "Actions".into(),
            icon: "ring".into(),
            badge: status_badge.clone(),
            shortcut: String::new(),
            keywords: format!("find my phone ring locate alarm lost {dev_name}"),
            base_boost: 92,
        });
        out.push(PaletteCandidate {
            id: format!("action:open_last_photo:{dev_id}"),
            title: tr!("CommandPalette", "Open last photo"),
            subtitle: tr!("CommandPalette", "Open the newest photo or screenshot from %1", dev_name),
            category: "Actions".into(),
            icon: "photo".into(),
            badge: status_badge.clone(),
            shortcut: String::new(),
            keywords: format!("open last photo latest picture image camera screenshot {dev_name}"),
            base_boost: 90,
        });
        out.push(PaletteCandidate {
            id: format!("action:record_voice:{dev_id}"),
            title: tr!("CommandPalette", "Record voice"),
            subtitle: tr!("CommandPalette", "Open voice recordings folder for %1", dev_name),
            category: "Actions".into(),
            icon: "mic".into(),
            badge: status_badge.clone(),
            shortcut: String::new(),
            keywords: format!("record voice audio memo note microphone recordings {dev_name}"),
            base_boost: 84,
        });
    }

    // Shelf & Continuity Camera actions (global hotkeys shown as badges/shortcuts)
    out.push(PaletteCandidate {
        id: "action:toggle_shelf".into(),
        title: if crate::bridge::app::is_shelf_open() {
            tr!("CommandPalette", "Hide Shelf")
        } else {
            tr!("CommandPalette", "Open Shelf")
        },
        subtitle: tr!(
            "CommandPalette",
            "Slide-out edge panel with latest photo, screenshot, clipboard, and recent files"
        ),
        category: "Actions".into(),
        icon: "folder".into(),
        badge: "Shelf".into(),
        shortcut: settings.shelf_hotkey.clone(),
        keywords: "shelf panel edge drop zone latest photo screenshot clipboard recent files drag".into(),
        base_boost: 91,
    });
    out.push(PaletteCandidate {
        id: "action:record_screen".into(),
        title: tr!("CommandPalette", "Record Screen"),
        subtitle: tr!("CommandPalette", "Record this PC's screen, its sound and your microphone to a video"),
        category: "Actions".into(),
        icon: "record".into(),
        badge: String::new(),
        shortcut: settings.recorder_hotkey.clone(),
        keywords: "record screen recorder capture video desktop microphone loom".into(),
        base_boost: 90,
    });
    out.push(PaletteCandidate {
        id: "action:screen_recordings".into(),
        title: tr!("CommandPalette", "Screen Recordings"),
        subtitle: tr!("CommandPalette", "Watch, trim and join what was recorded on this PC"),
        category: "Actions".into(),
        icon: "video".into(),
        badge: String::new(),
        shortcut: String::new(),
        keywords: "screen recordings videos trim cut join edit recorder".into(),
        base_boost: 80,
    });
    out.push(PaletteCandidate {
        id: "action:continuity_photo".into(),
        title: tr!("CommandPalette", "Take photo with phone"),
        subtitle: tr!("CommandPalette", "Capture a photo on your phone and paste it into the active window"),
        category: "Actions".into(),
        icon: "camera".into(),
        badge: "Continuity".into(),
        shortcut: settings.continuity_photo_hotkey.clone(),
        keywords: "take photo with phone continuity camera capture picture paste".into(),
        base_boost: 88,
    });
    out.push(PaletteCandidate {
        id: "action:continuity_scan".into(),
        title: tr!("CommandPalette", "Scan document with phone"),
        subtitle: tr!("CommandPalette", "Scan a document on your phone and paste it into the active window"),
        category: "Actions".into(),
        icon: "clipboardList".into(),
        badge: "Continuity".into(),
        shortcut: settings.continuity_scan_hotkey.clone(),
        keywords: "scan document with phone continuity camera receipt paper pdf paste".into(),
        base_boost: 86,
    });
    let (link_title, link_sub, link_badge, link_keywords) = match crate::links::handoff_from_clipboard() {
        Some(h) => match h.kind {
            g7link_core::HandoffKind::MapLocation => (
                tr!("CommandPalette", "Open copied location in Maps on phone"),
                h.label,
                tr!("CommandPalette", "Handoff · Map"),
                "open copied link map location address directions geo handoff phone".to_owned(),
            ),
            g7link_core::HandoffKind::VideoLink => (
                tr!("CommandPalette", "Continue copied video on phone"),
                h.label,
                tr!("CommandPalette", "Handoff · Video"),
                "open copied link video youtube timestamp watch continue handoff phone".to_owned(),
            ),
            g7link_core::HandoffKind::WebLink => (
                tr!("CommandPalette", "Open copied link on phone"),
                h.label,
                "Handoff".to_owned(),
                "open copied link url browser web share handoff phone".to_owned(),
            ),
        },
        None => (
            tr!("CommandPalette", "Open copied link on phone"),
            "Send a web URL, video with timestamp, or map location on your clipboard to your phone"
                .to_owned(),
            "Handoff".to_owned(),
            "open copied link url browser web video youtube map address handoff phone".to_owned(),
        ),
    };
    out.push(PaletteCandidate {
        id: "action:pause_notifications".into(),
        title: if crate::notifications::paused() {
            tr!("CommandPalette", "Resume phone notifications")
        } else {
            tr!("CommandPalette", "Pause phone notifications")
        },
        subtitle: tr!("CommandPalette", "Stop pop-ups for a while. They still collect on Home."),
        category: "Actions".into(),
        icon: "bell".into(),
        badge: String::new(),
        shortcut: String::new(),
        keywords: "pause resume mute quiet silence notifications pop-ups presenting screen sharing".into(),
        base_boost: 60,
    });
    out.push(PaletteCandidate {
        id: "action:open_link".into(),
        title: link_title,
        subtitle: link_sub,
        category: "Actions".into(),
        icon: "globe".into(),
        badge: link_badge,
        shortcut: String::new(),
        keywords: link_keywords,
        base_boost: 78,
    });

    if let Some((_, dev_id, ref dev_name, _)) = primary {
        out.push(PaletteCandidate {
            id: format!("action:mirror_screen:{dev_id}"),
            title: tr!("CommandPalette", "Mirror phone screen"),
            subtitle: tr!("CommandPalette", "Stream %1's screen in a desktop window", dev_name),
            category: "Actions".into(),
            icon: "mirror".into(),
            badge: dev_name.clone(),
            shortcut: String::new(),
            keywords: format!("mirror phone screen cast display stream {dev_name}"),
            base_boost: 80,
        });
        let typing_active = crate::mirror::keyboard_device() == Some(dev_id);
        out.push(PaletteCandidate {
            id: format!("action:type_on_phone:{dev_id}"),
            title: if typing_active {
                tr!("CommandPalette", "Stop typing on phone")
            } else {
                tr!("CommandPalette", "Type on phone with PC keyboard")
            },
            subtitle: tr!(
                "CommandPalette",
                "Send live keystrokes and text to %1 without screen mirroring",
                dev_name
            ),
            category: "Actions".into(),
            icon: "keyboard".into(),
            badge: dev_name.clone(),
            shortcut: String::new(),
            keywords: format!("type on phone keyboard input text without mirroring {dev_name}"),
            base_boost: 79,
        });
        let webcam_streaming = matches!(
            crate::webcam::phase(),
            crate::webcam::Phase::Asking { .. } | crate::webcam::Phase::Streaming { .. }
        );
        out.push(PaletteCandidate {
            id: format!("action:webcam:{dev_id}"),
            title: if webcam_streaming {
                tr!("CommandPalette", "Stop phone webcam")
            } else {
                tr!("CommandPalette", "Use phone as webcam")
            },
            subtitle: tr!("CommandPalette", "Stream %1's camera into the G7 Link virtual webcam", dev_name),
            category: "Actions".into(),
            icon: "video".into(),
            badge: dev_name.clone(),
            shortcut: String::new(),
            keywords: format!("webcam camera video stream call zoom teams {dev_name}"),
            base_boost: 76,
        });
        out.push(PaletteCandidate {
            id: format!("action:handoff_file:{dev_id}"),
            title: tr!("CommandPalette", "Hand off document to phone"),
            subtitle: tr!(
                "CommandPalette",
                "Send a document to %1 and open it automatically upon arrival",
                dev_name
            ),
            category: "Actions".into(),
            icon: "send".into(),
            badge: tr!("CommandPalette", "Handoff · Doc"),
            shortcut: String::new(),
            keywords: format!("hand off handoff document file open pdf doc txt send {dev_name}"),
            base_boost: 77,
        });
        out.push(PaletteCandidate {
            id: format!("action:phone_storage:{dev_id}"),
            title: tr!("CommandPalette", "Browse phone storage in the file manager"),
            subtitle: tr!("CommandPalette", "Open %1's folder in your file manager", dev_name),
            category: "Actions".into(),
            icon: "folder".into(),
            badge: dev_name.clone(),
            shortcut: String::new(),
            keywords: format!("browse phone storage files explorer folder drive {dev_name}"),
            base_boost: 74,
        });
    }

    // Additional per-phone actions when multiple phones are paired
    if multi {
        let primary_id = primary.as_ref().map(|(_, id, _, _)| *id);
        for (_, dev_id, dev_name, online) in &devices {
            if Some(*dev_id) == primary_id {
                continue;
            }
            let badge = if *online { dev_name.clone() } else { format!("{dev_name} (offline)") };
            out.push(PaletteCandidate {
                id: format!("action:send_clipboard:{dev_id}"),
                title: tr!("CommandPalette", "Send clipboard to %1", dev_name),
                subtitle: tr!("CommandPalette", "Send copied text or image"),
                category: "Actions".into(),
                icon: "clipboard".into(),
                badge: badge.clone(),
                shortcut: String::new(),
                keywords: format!("send clipboard copy paste {dev_name}"),
                base_boost: 68,
            });
            out.push(PaletteCandidate {
                id: format!("action:ring:{dev_id}"),
                title: tr!("CommandPalette", "Find %1", dev_name),
                subtitle: tr!("CommandPalette", "Make phone ring at full volume"),
                category: "Actions".into(),
                icon: "ring".into(),
                badge: badge.clone(),
                shortcut: String::new(),
                keywords: format!("find my phone ring locate {dev_name}"),
                base_boost: 66,
            });
            out.push(PaletteCandidate {
                id: format!("action:open_last_photo:{dev_id}"),
                title: tr!("CommandPalette", "Open last photo from %1", dev_name),
                subtitle: tr!("CommandPalette", "Open newest photo or screenshot"),
                category: "Actions".into(),
                icon: "photo".into(),
                badge,
                shortcut: String::new(),
                keywords: format!("open last photo latest picture {dev_name}"),
                base_boost: 65,
            });
        }
    }

    // Wake PC, Sync now, Connection Doctor, Pair new phone
    out.push(PaletteCandidate {
        id: "action:wake_pc".into(),
        title: "Wake PC".into(),
        subtitle: wake_subtitle,
        category: "Actions".into(),
        icon: "power".into(),
        badge: "Wake-on-LAN".into(),
        shortcut: String::new(),
        keywords: "wake pc wake on lan wol power magic packet sleep".into(),
        base_boost: 72,
    });
    out.push(PaletteCandidate {
        id: "action:sync_now".into(),
        title: tr!("CommandPalette", "Sync now"),
        subtitle: tr!("CommandPalette", "Reconnect paired phones and refresh notifications and media"),
        category: "Actions".into(),
        icon: "refresh".into(),
        badge: String::new(),
        shortcut: String::new(),
        keywords: "sync now reconnect refresh devices status".into(),
        base_boost: 70,
    });
    out.push(PaletteCandidate {
        id: "action:doctor".into(),
        title: tr!("CommandPalette", "Connection Doctor"),
        subtitle: tr!("CommandPalette", "Diagnose and fix firewall, discovery, or network issues"),
        category: "Actions".into(),
        icon: "bolt".into(),
        badge: String::new(),
        shortcut: String::new(),
        keywords: "connection doctor diagnose troubleshoot firewall network fix repair".into(),
        base_boost: 68,
    });
    out.push(PaletteCandidate {
        id: "action:pair".into(),
        title: tr!("CommandPalette", "Pair a new phone"),
        subtitle: tr!("CommandPalette", "Show QR code and pairing code to link another phone"),
        category: "Actions".into(),
        icon: "plus".into(),
        badge: String::new(),
        shortcut: String::new(),
        keywords: "pair new phone add device qr code link connect".into(),
        base_boost: 64,
    });
    out.push(PaletteCandidate {
        id: "action:features_guide".into(),
        title: tr!("CommandPalette", "Features guide"),
        subtitle: tr!(
            "CommandPalette",
            "Browse all 28 features, live capability status, and where to find them"
        ),
        category: "Actions".into(),
        icon: "book".into(),
        badge: "Guide".into(),
        shortcut: String::new(),
        keywords: "features guide help documentation handbook how to capabilities show me".into(),
        base_boost: 67,
    });
    out.push(PaletteCandidate {
        id: "action:setup_walkthrough".into(),
        title: tr!("CommandPalette", "Setup walkthrough"),
        subtitle: tr!("CommandPalette", "Re-open the step-by-step setup walkthrough"),
        category: "Actions".into(),
        icon: "compass".into(),
        badge: "Setup".into(),
        shortcut: String::new(),
        keywords: "setup walkthrough onboarding welcome guide tour start first run".into(),
        base_boost: 63,
    });

    // 2. Quick Toggles for the primary phone
    if let Some((_, dev_id, ref dev_name, _)) = primary {
        let cur = toggles_map.get(&dev_id);
        let dnd_badge = cur.map(|t| if t.dnd { "On" } else { "Off" }).unwrap_or("");
        let flash_badge =
            cur.and_then(|t| t.flashlight).map(|on| if on { "On" } else { "Off" }).unwrap_or("");
        let wifi_badge = cur.map(|t| if t.wifi { "On" } else { "Off" }).unwrap_or("");
        let bt_badge = cur.map(|t| if t.bluetooth { "On" } else { "Off" }).unwrap_or("");

        out.push(PaletteCandidate {
            id: format!("toggle:{dev_id}:dnd"),
            title: tr!("CommandPalette", "Toggle Do Not Disturb"),
            subtitle: tr!("CommandPalette", "Switch Do Not Disturb on %1", dev_name),
            category: tr!("CommandPalette", "Quick Toggles"),
            icon: "moon".into(),
            badge: dnd_badge.into(),
            shortcut: String::new(),
            keywords: format!("toggle dnd do not disturb quiet silence {dev_name}"),
            base_boost: 62,
        });
        out.push(PaletteCandidate {
            id: format!("toggle:{dev_id}:flashlight"),
            title: tr!("CommandPalette", "Toggle Flashlight"),
            subtitle: tr!("CommandPalette", "Switch torch / flashlight on %1", dev_name),
            category: tr!("CommandPalette", "Quick Toggles"),
            icon: "flashlight".into(),
            badge: flash_badge.into(),
            shortcut: String::new(),
            keywords: format!("toggle flashlight torch light lamp {dev_name}"),
            base_boost: 61,
        });
        out.push(PaletteCandidate {
            id: format!("toggle:{dev_id}:ringer:normal"),
            title: tr!("CommandPalette", "Ringer: Sound"),
            subtitle: tr!("CommandPalette", "Set %1's ringer mode to normal sound", dev_name),
            category: tr!("CommandPalette", "Quick Toggles"),
            icon: "speaker".into(),
            badge: dev_name.clone(),
            shortcut: String::new(),
            keywords: format!("ringer sound normal unmute ringtone {dev_name}"),
            base_boost: 56,
        });
        out.push(PaletteCandidate {
            id: format!("toggle:{dev_id}:ringer:vibrate"),
            title: tr!("CommandPalette", "Ringer: Vibrate"),
            subtitle: tr!("CommandPalette", "Set %1's ringer mode to vibrate", dev_name),
            category: tr!("CommandPalette", "Quick Toggles"),
            icon: "ring".into(),
            badge: dev_name.clone(),
            shortcut: String::new(),
            keywords: format!("ringer vibrate haptic {dev_name}"),
            base_boost: 55,
        });
        out.push(PaletteCandidate {
            id: format!("toggle:{dev_id}:ringer:silent"),
            title: tr!("CommandPalette", "Ringer: Silent"),
            subtitle: tr!("CommandPalette", "Mute %1's ringer", dev_name),
            category: tr!("CommandPalette", "Quick Toggles"),
            icon: "soundOff".into(),
            badge: dev_name.clone(),
            shortcut: String::new(),
            keywords: format!("ringer silent mute quiet {dev_name}"),
            base_boost: 55,
        });
        out.push(PaletteCandidate {
            id: format!("toggle:{dev_id}:wifi"),
            title: tr!("CommandPalette", "Toggle Wi-Fi"),
            subtitle: tr!("CommandPalette", "Switch Wi-Fi on %1", dev_name),
            category: tr!("CommandPalette", "Quick Toggles"),
            icon: "wifi".into(),
            badge: wifi_badge.into(),
            shortcut: String::new(),
            keywords: format!("toggle wifi wireless network {dev_name}"),
            base_boost: 54,
        });
        out.push(PaletteCandidate {
            id: format!("toggle:{dev_id}:bluetooth"),
            title: tr!("CommandPalette", "Toggle Bluetooth"),
            subtitle: tr!("CommandPalette", "Switch Bluetooth on %1", dev_name),
            category: tr!("CommandPalette", "Quick Toggles"),
            icon: "bluetooth".into(),
            badge: bt_badge.into(),
            shortcut: String::new(),
            keywords: format!("toggle bluetooth bt {dev_name}"),
            base_boost: 54,
        });
    }

    // 3. Contacts & Conversations ("Text <contact>", "Call <contact>") + "Mirror <app>"
    for (_, dev_id, dev_name, _) in &devices {
        let mut seen_text = HashSet::new();
        for (title, sub, thread_id) in crate::messages::palette_recipients(*dev_id) {
            let clean = title.trim();
            if clean.is_empty() {
                continue;
            }
            // A sender name ("M-PESA") can't be texted.
            if !thread_id.starts_with("chat:") && sms_reply_kind(&sub) == SmsReplyKind::NoReply {
                continue;
            }
            let key = clean.to_ascii_lowercase();
            if !seen_text.insert(key) {
                continue;
            }
            let sub_text = if sub.trim().is_empty() || sub.trim() == clean {
                tr!("CommandPalette", "Open conversation on %1", dev_name)
            } else {
                format!("{sub} · {dev_name}")
            };
            out.push(PaletteCandidate {
                id: format!("text_thread:{dev_id}:{thread_id}"),
                title: tr!("CommandPalette", "Text %1", clean),
                subtitle: sub_text,
                category: "Messages".into(),
                icon: "messages".into(),
                badge: dev_name.clone(),
                shortcut: String::new(),
                keywords: format!("text message sms chat reply {clean} {sub} {dev_name}"),
                base_boost: 60,
            });
        }

        let mut seen_call = HashSet::new();
        for (name, number) in crate::calls::palette_contacts(*dev_id) {
            let clean_name = name.trim();
            let clean_num = number.trim();
            if clean_name.is_empty() || clean_num.is_empty() {
                continue;
            }
            let text_key = clean_name.to_ascii_lowercase();
            if seen_text.insert(text_key) {
                out.push(PaletteCandidate {
                    id: format!("text_contact:{dev_id}:{clean_num}\t{clean_name}"),
                    title: tr!("CommandPalette", "Text %1", clean_name),
                    subtitle: format!("{clean_num} · {dev_name}"),
                    category: "Messages".into(),
                    icon: "messages".into(),
                    badge: dev_name.clone(),
                    shortcut: String::new(),
                    keywords: format!("text message sms chat {clean_name} {clean_num} {dev_name}"),
                    base_boost: 52,
                });
            }
            let call_key = format!("{}|{}", clean_name.to_ascii_lowercase(), clean_num);
            if seen_call.insert(call_key) {
                let subtitle = if clean_name == clean_num {
                    tr!("CommandPalette", "Place call on %1", dev_name)
                } else {
                    format!("{clean_num} · {dev_name}")
                };
                out.push(PaletteCandidate {
                    id: format!("call_contact:{dev_id}:{clean_num}"),
                    title: tr!("CommandPalette", "Call %1", clean_name),
                    subtitle,
                    category: "Calls".into(),
                    icon: "call".into(),
                    badge: dev_name.clone(),
                    shortcut: String::new(),
                    keywords: format!("call dial phone ring {clean_name} {clean_num} {dev_name}"),
                    base_boost: 58,
                });
            }
        }

        for (idx, (pkg, label)) in crate::mirror::palette_apps(*dev_id).into_iter().enumerate() {
            let boost = if idx < 5 { 57 } else { 48 };
            out.push(PaletteCandidate {
                id: format!("mirror_app:{dev_id}:{pkg}\t{label}"),
                title: tr!("CommandPalette", "Mirror %1", label),
                subtitle: tr!("CommandPalette", "Open %1 in a window from %2", label, dev_name),
                category: tr!("CommandPalette", "Mirror Apps"),
                icon: "mirror".into(),
                badge: dev_name.clone(),
                shortcut: String::new(),
                keywords: format!("mirror app open launch window {label} {pkg} {dev_name}"),
                base_boost: boost,
            });
        }
    }

    // 4. Navigation pages
    let nav_pages = [
        ("home", "Go to Home", "Device status, quick toggles, transfers, and notifications", "home"),
        ("agents", "Go to Agents", "Claude and Codex threads, and sessions started on this PC", "terminal"),
        ("messages", "Go to Messages", "SMS, MMS, RCS, and chat conversations", "messages"),
        ("calls", "Go to Calls", "Call history, contacts, and dialpad", "call"),
        ("photos", "Go to Photos", "Recent photos, screenshots, and videos from your phone", "photo"),
        ("apps", "Go to Apps & Mirroring", "Mirror your phone screen or open individual apps", "apps"),
        ("deck", "Go to Media & Deck", "Now Playing controls and audio output switcher", "deck"),
        ("timeline", "Go to Timeline", "Unified history of files, photos, clips, and calls", "history"),
        (
            "guide",
            "Go to Features guide",
            "Searchable guide to every feature, status badge, and shortcut",
            "book",
        ),
        (
            "settings",
            "Go to Settings",
            "Appearance, hotkeys, webcam, recordings, and permissions",
            "settings",
        ),
    ];
    for (page, title, subtitle, icon) in nav_pages {
        out.push(PaletteCandidate {
            id: format!("nav:{page}"),
            title: title.into(),
            subtitle: subtitle.into(),
            category: "Navigation".into(),
            icon: icon.into(),
            badge: "Page".into(),
            shortcut: String::new(),
            keywords: format!("navigate go to open page {page} {title}"),
            base_boost: 50,
        });
    }
    if multi {
        for (idx, _, dev_name, online) in &devices {
            out.push(PaletteCandidate {
                id: format!("nav_device:{idx}"),
                title: tr!("CommandPalette", "Switch to %1", dev_name),
                subtitle: if *online { "Connected".into() } else { "Offline".into() },
                category: "Navigation".into(),
                icon: "phone".into(),
                badge: "Device".into(),
                shortcut: String::new(),
                keywords: format!("switch device phone {dev_name}"),
                base_boost: 49,
            });
        }
    }

    // 5. Recent clipboard items & timeline files from local SQLite
    if let Some(node) = core_host::node() {
        for entry in node.clipboard_history(None).into_iter().take(10) {
            let preview: String = match entry.kind {
                ClipboardItemKind::Text => {
                    let single_line: String = entry
                        .text
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let mut chars = single_line.chars();
                    let head: String = chars.by_ref().take(60).collect();
                    if chars.next().is_some() { format!("{head}…") } else { head }
                }
                ClipboardItemKind::Image => tr!("CommandPalette", "Copied image"),
            };
            if preview.is_empty() {
                continue;
            }
            out.push(PaletteCandidate {
                id: format!("clip_copy:{}", entry.id),
                title: tr!("CommandPalette", "Copy: %1", preview),
                subtitle: tr!("CommandPalette", "From %1", entry.device_name),
                category: "Clipboard".into(),
                icon: "copy".into(),
                badge: if entry.pinned { "Pinned".into() } else { String::new() },
                shortcut: String::new(),
                keywords: format!("clipboard history copy paste {preview} {}", entry.device_name),
                base_boost: if entry.pinned { 46 } else { 40 },
            });
        }

        let timeline_entries = node
            .timeline_page(&g7link_core::TimelineQuery { limit: 20, ..g7link_core::TimelineQuery::default() })
            .map(|p| p.entries)
            .unwrap_or_default();
        for item in timeline_entries.into_iter().take(12) {
            let target = item.target.lines().next().unwrap_or("").trim();
            if target.is_empty() {
                continue;
            }
            let icon = match item.kind {
                TimelineKind::Photo => "photo",
                TimelineKind::Recording => "mic",
                TimelineKind::File => "folder",
                _ => continue,
            };
            let p = PathBuf::from(target);
            if !p.exists() {
                continue;
            }
            out.push(PaletteCandidate {
                id: format!("timeline_open:{target}"),
                title: tr!("CommandPalette", "Open %1", item.title),
                subtitle: if item.detail.trim().is_empty() {
                    item.device_name.clone()
                } else {
                    format!("{} · {}", item.detail, item.device_name)
                },
                category: tr!("CommandPalette", "Recent Activity"),
                icon: icon.into(),
                badge: item.kind.as_str().into(),
                shortcut: String::new(),
                keywords: format!("open recent file timeline {} {}", item.title, item.device_name),
                base_boost: 42,
            });
        }
    }

    let clip = match crate::sys::clipboard::read() {
        crate::sys::clipboard::Clip::Text { text, .. } => text,
        _ => String::new(),
    };
    let from_clipboard = clipboard_number_candidates(&out, &clip);
    out.extend(from_clipboard);
    out
}

/// "Call" and "Text" for a phone number on the clipboard, at the top of the
/// list: copy a number anywhere, open the palette with its shortcut, press
/// Enter (#83). Nothing when the clipboard holds no number or no phone is paired.
pub(super) fn clipboard_number_candidates(
    candidates: &[PaletteCandidate],
    clip: &str,
) -> Vec<PaletteCandidate> {
    let Some(number) = g7link_core::classify_clip(clip)
        .filter(|s| s.kind == g7link_core::ClipKind::PhoneNumber)
        .map(|s| s.target)
    else {
        return Vec::new();
    };
    let Some(dev_id) = candidates.iter().find_map(|c| {
        c.id.strip_prefix("action:send_clipboard:")
            .or_else(|| c.id.strip_prefix("action:ring:"))
            .map(str::to_owned)
    }) else {
        return Vec::new();
    };
    vec![
        PaletteCandidate {
            id: format!("call_contact:{dev_id}:{number}"),
            title: tr!("CommandPalette", "Call %1", number),
            subtitle: tr!("CommandPalette", "Copied number"),
            category: "Calls".into(),
            icon: "call".into(),
            badge: "Dial".into(),
            shortcut: String::new(),
            keywords: "clipboard copied".into(),
            base_boost: CLIPBOARD_BOOST,
        },
        PaletteCandidate {
            id: format!("text_contact:{dev_id}:{number}\t{number}"),
            title: tr!("CommandPalette", "Text %1", number),
            subtitle: tr!("CommandPalette", "Copied number"),
            category: "Messages".into(),
            icon: "messages".into(),
            badge: "New".into(),
            shortcut: String::new(),
            keywords: "clipboard copied".into(),
            base_boost: CLIPBOARD_BOOST - 1,
        },
    ]
}

/// Above every other item (the highest otherwise is 100).
const CLIPBOARD_BOOST: i64 = 150;
