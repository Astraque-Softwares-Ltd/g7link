// SPDX-License-Identifier: GPL-3.0-or-later
//! What a node asks of its device, done in the terminal or from the samples.

use std::{sync::Arc, time::Duration};

use crate::events::clock;
use crate::files::write_new_temp;
use crate::mirror::{RECORDING, WATCH_OFFERS};
use crate::pictures::{
    GALLERY_ALBUMS, GALLERY_ITEMS, PHONE_STORAGE, PHOTO, PHOTO_ID, SAMPLE_APPS, sample_icon, sample_jpeg,
};
use crate::sample_phone::MEDIA_COMMANDS;
use crate::samples::{
    CALL, CALL_CONTROLS, CALL_LOG, CALL_NODE, CHAT_NOTES, CONTACTS, TEXTS, TEXTS_NODE, TOGGLES, TOGGLES_NODE,
    contact_name_for, sample_toggles,
};
use crate::share::{MIC_ASKS, SCREEN_APPS, SCREEN_ASKS, SCREEN_SESSIONS, WEBCAM_ASKS, WEBCAM_SESSIONS};
use anyhow::Result;
use g7link_core::{
    DeviceId, MediaAction, MediaError, NotificationChatMessage, NotificationError, Platform, PowerAction,
    SmsAttachment, TaskNotify,
};

/// Rings by printing to the terminal (the CLI has no speaker access).
#[derive(Debug)]
pub(super) struct TerminalPlatform;

impl Platform for TerminalPlatform {
    fn mic_requested(&self, peer: &DeviceId) -> std::result::Result<(), String> {
        let asks = MIC_ASKS.get().ok_or("not lending the microphone (run `mic`)")?;
        println!("{} asks for the microphone.", peer.short());
        asks.send(*peer).map_err(|e| e.to_string())
    }
    fn mic_stop_requested(&self, peer: &DeviceId) {
        println!("{} stopped listening.", peer.short());
    }
    fn watch_offered(
        &self,
        from: &DeviceId,
        player: &str,
        title: Option<&str>,
        file: Option<&g7link_core::WatchFile>,
    ) -> std::result::Result<(), String> {
        let offers = WATCH_OFFERS.get().ok_or("not watching (run `watch`)")?;
        match file {
            Some(f) => println!(
                "{} offers {} ({} bytes, at {} ms) from {player}: {}",
                from.short(),
                f.name,
                f.size,
                f.position,
                title.unwrap_or("(untitled)")
            ),
            None => println!("{} offers to stream {player}: {}", from.short(), title.unwrap_or("(untitled)")),
        }
        offers
            .send((*from, player.to_owned(), title.map(str::to_owned), file.cloned()))
            .map_err(|e| e.to_string())
    }
    fn mirror_sink(
        &self,
        _peer: &DeviceId,
        _session: u32,
    ) -> Option<std::sync::Arc<dyn g7link_core::MirrorSink>> {
        RECORDING.get().map(|r| r.clone() as std::sync::Arc<dyn g7link_core::MirrorSink>)
    }
    fn mirror_requested(
        &self,
        peer: &DeviceId,
        options: &g7link_core::MirrorStart,
    ) -> std::result::Result<(), String> {
        let asks = SCREEN_ASKS.get().ok_or("not sharing a screen (run `screen`)")?;
        match &options.app {
            Some(app) if SAMPLE_APPS.iter().any(|(pkg, _)| pkg == app) => {
                println!("A PC opened {app} in a window (session {}).", options.session);
            }
            Some(_) => return Err("no such app".into()),
            None => {
                if options.audio {
                    println!("It wants the sound too.");
                }
                println!(
                    "A PC asked for the screen ({}px, {} fps); sharing it.",
                    options.max_size, options.fps
                );
            }
        }
        asks.send((*peer, options.audio, options.session)).map_err(|e| e.to_string())
    }
    fn mirror_stop_requested(&self, _peer: &DeviceId, session: u32) {
        println!("The PC stopped watching (session {session}).");
        let mut sessions = SCREEN_SESSIONS.lock().unwrap();
        sessions.retain(|(s, _, stream)| {
            if *s == session {
                stream.close();
                false
            } else {
                true
            }
        });
    }
    fn mirror_resize_requested(&self, _peer: &DeviceId, session: u32, width: u32, height: u32) {
        let (w, h) = ((width & !1).max(64), (height & !1).max(64));
        println!("The PC resized session {session} to {w}x{h}.");
        for (s, pending, _) in SCREEN_SESSIONS.lock().unwrap().iter() {
            if *s == session {
                *pending.lock().unwrap() = Some((w, h));
            }
        }
    }
    fn mirror_input(&self, _peer: &DeviceId, session: u32, input: g7link_core::MirrorInput) {
        println!("Input on session {session}: {input:?}");
        if session != 0 && matches!(&input, g7link_core::MirrorInput::Key { key } if key == "home") {
            let mut sessions = SCREEN_SESSIONS.lock().unwrap();
            sessions.retain(|(s, _, stream)| {
                if *s == session {
                    stream.close();
                    false
                } else {
                    true
                }
            });
        }
    }
    fn phone_apps(&self) -> std::result::Result<Vec<g7link_core::PhoneApp>, String> {
        if !SCREEN_APPS.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("not offering apps (run `screen --apps`)".into());
        }
        Ok(SAMPLE_APPS
            .iter()
            .enumerate()
            .map(|(i, (pkg, label))| g7link_core::PhoneApp {
                pkg: (*pkg).into(),
                label: (*label).into(),
                icon: Some(sample_icon(i)),
            })
            .collect())
    }
    fn mirror_keyframe_requested(&self, _peer: &DeviceId, _session: u32) {
        println!("The PC asked for a keyframe.");
    }
    fn webcam_requested(
        &self,
        peer: &DeviceId,
        options: &g7link_core::WebcamStart,
    ) -> std::result::Result<(), String> {
        let asks = WEBCAM_ASKS.get().ok_or("not sharing a webcam (run `webcam`)")?;
        println!(
            "A PC asked for the {} camera ({}x{} @ {} fps); sharing it.",
            options.camera, options.width, options.height, options.fps
        );
        asks.send((*peer, options.camera.clone())).map_err(|e| e.to_string())
    }
    fn webcam_stop_requested(&self, peer: &DeviceId) {
        println!("The PC stopped the webcam.");
        let mut sessions = WEBCAM_SESSIONS.lock().unwrap();
        sessions.retain(|(p, stream)| {
            if p == peer {
                stream.close();
                false
            } else {
                true
            }
        });
    }
    fn webcam_keyframe_requested(&self, _peer: &DeviceId) {
        println!("The PC asked for a webcam keyframe.");
    }
    fn sms_threads(&self, limit: u32) -> std::result::Result<Vec<g7link_core::SmsThread>, String> {
        let texts = TEXTS.lock().unwrap();
        let mut threads: Vec<g7link_core::SmsThread> = Vec::new();
        for (thread, number, name, incoming, body, date) in texts.iter() {
            match threads.iter_mut().find(|t| t.id == thread.to_string()) {
                Some(t) => {
                    t.unread += u32::from(*incoming);
                    if *date > t.date {
                        t.date = *date;
                        t.snippet = body.clone();
                    }
                }
                None => threads.push(g7link_core::SmsThread {
                    id: thread.to_string(),
                    addresses: vec![number.clone()],
                    names: vec![name.clone()],
                    snippet: body.clone(),
                    date: *date,
                    unread: u32::from(*incoming),
                    photo: None,
                }),
            }
        }
        threads.sort_by_key(|t| std::cmp::Reverse(t.date));
        threads.truncate(limit as usize);
        Ok(threads)
    }
    fn sms_messages(
        &self,
        thread: &str,
        before: Option<i64>,
        limit: u32,
    ) -> std::result::Result<Vec<g7link_core::SmsMessage>, String> {
        let texts = TEXTS.lock().unwrap();
        let mut messages: Vec<g7link_core::SmsMessage> = texts
            .iter()
            .enumerate()
            .filter(|(_, (t, .., date))| t.to_string() == thread && before.is_none_or(|b| *date < b))
            .map(|(i, (t, number, _, incoming, body, date))| g7link_core::SmsMessage {
                id: format!("sms:{i}"),
                thread: t.to_string(),
                address: number.clone(),
                body: body.clone(),
                date: *date,
                outgoing: !incoming,
                status: (!incoming).then(|| "sent".into()),
                parts: Vec::new(),
            })
            .collect();
        messages.sort_by_key(|m| std::cmp::Reverse(m.date));
        messages.truncate(limit as usize);
        Ok(messages)
    }
    fn sms_send(&self, to: &[String], body: &str) -> std::result::Result<(), String> {
        println!("A PC sent a text to {}: {body}", to.join(", "));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let name = contact_name_for(&to[0]).unwrap_or_default();
        let mut texts = TEXTS.lock().unwrap();
        let thread = texts.iter().find(|(_, n, ..)| *n == to[0]).map(|(t, ..)| *t);
        let thread = thread.unwrap_or_else(|| texts.iter().map(|(t, ..)| *t).max().unwrap_or(0) + 1);
        texts.push((thread, to[0].clone(), name, false, body.to_owned(), now));
        if let Some(node) = TEXTS_NODE.get().cloned() {
            tokio::runtime::Handle::current().spawn(async move { node.sms_changed(None).await });
        }
        Ok(())
    }
    fn send_sms_with_attachments(
        &self,
        to: &[String],
        body: &str,
        attachments: &[SmsAttachment],
    ) -> std::result::Result<(), String> {
        if attachments.is_empty() {
            return self.sms_send(to, body);
        }
        println!("A PC sent a message to {} ({} attachment(s)): {body}", to.join(", "), attachments.len());
        let summary = if body.is_empty() {
            format!("[{} image attachment(s)]", attachments.len())
        } else {
            format!("{body} [{} image attachment(s)]", attachments.len())
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let name = contact_name_for(&to[0]).unwrap_or_default();
        let mut texts = TEXTS.lock().unwrap();
        let thread = texts.iter().find(|(_, n, ..)| *n == to[0]).map(|(t, ..)| *t);
        let thread = thread.unwrap_or_else(|| texts.iter().map(|(t, ..)| *t).max().unwrap_or(0) + 1);
        texts.push((thread, to[0].clone(), name, false, summary, now));
        if let Some(node) = TEXTS_NODE.get().cloned() {
            tokio::runtime::Handle::current().spawn(async move { node.sms_changed(None).await });
        }
        Ok(())
    }
    fn call_command(&self, id: &str, command: g7link_core::CallCommand) -> std::result::Result<(), String> {
        use g7link_core::CallCommand as C;
        let mut current = CALL.lock().unwrap();
        let call = current.as_mut().filter(|c| c.id == id).ok_or("no such call")?;
        let controls = call.controls.get_or_insert_default();
        match command {
            C::Answer => {
                controls.can_hold = true;
                call.state = "active".into();
                call.photo = None;
                call.since = Some(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis() as i64),
                );
            }
            C::Decline => call.state = "ended".into(),
            C::Silence => println!("Silenced."),
            C::Mute(on) => controls.muted = on,
            C::Speaker(on) => controls.speaker = on,
            C::Hold(on) => controls.held = on,
            C::Dtmf(digit) => println!("Key {digit}."),
            C::Volume(up) => println!("Volume {}.", if up { "up" } else { "down" }),
        }
        println!("A PC asked: {command:?}.");
        // Only an answered call has controls, and only on a phone that offers them.
        if call.state != "active" || !CALL_CONTROLS.load(std::sync::atomic::Ordering::Relaxed) {
            call.controls = None;
        }
        let call = call.clone();
        if call.state == "ended" {
            *current = None;
        }
        if let Some(node) = CALL_NODE.get().cloned() {
            tokio::runtime::Handle::current().spawn(async move {
                if let Err(e) = node.call_changed(call).await {
                    println!("Couldn't tell PCs: {e}");
                }
            });
        }
        Ok(())
    }
    fn call_log(
        &self,
        before: Option<i64>,
        limit: u32,
    ) -> std::result::Result<Vec<g7link_core::CallLogEntry>, String> {
        let mut entries: Vec<g7link_core::CallLogEntry> =
            CALL_LOG.lock().unwrap().iter().filter(|e| before.is_none_or(|b| e.date < b)).cloned().collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.date));
        entries.truncate(limit as usize);
        Ok(entries)
    }
    /// Two pretend SIMs and no default, like a dual-SIM phone set to ask each
    /// time (offer `call.sims` to use them).
    fn call_sims(&self) -> std::result::Result<g7link_core::CallSims, String> {
        Ok(g7link_core::CallSims {
            sims: vec![
                g7link_core::CallSim { id: "sim-1".into(), label: "SIM 1 · Test Mobile".into() },
                g7link_core::CallSim { id: "sim-2".into(), label: "SIM 2 · Demo Net".into() },
            ],
            default: None,
        })
    }
    fn call_dial_on(&self, number: &str, sim: &str) -> std::result::Result<(), String> {
        println!("A PC asked for this call on {sim}.");
        self.call_dial(number)
    }
    fn call_dial(&self, number: &str) -> std::result::Result<(), String> {
        println!("A PC started a call to {number}.");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let name = contact_name_for(number);
        let call = g7link_core::CallState {
            id: now.to_string(),
            state: "active".into(),
            incoming: false,
            number: Some(number.into()),
            name: name.clone(),
            photo: None,
            missed: false,
            since: Some(now),
            controls: CALL_CONTROLS
                .load(std::sync::atomic::Ordering::Relaxed)
                .then(|| g7link_core::CallControls { can_hold: true, ..Default::default() }),
        };
        *CALL.lock().unwrap() = Some(call.clone());
        CALL_LOG.lock().unwrap().push(g7link_core::CallLogEntry {
            id: format!("call:{now}"),
            number: number.into(),
            name,
            direction: "outgoing".into(),
            date: now,
            duration: 0,
            photo: None,
        });
        if let Some(node) = CALL_NODE.get().cloned() {
            tokio::runtime::Handle::current().spawn(async move {
                let _ = node.call_changed(call).await;
                node.call_log_changed().await;
            });
        }
        Ok(())
    }
    fn contacts(
        &self,
        query: Option<&str>,
        offset: u32,
        limit: u32,
    ) -> std::result::Result<Vec<g7link_core::Contact>, String> {
        let q = query.map(str::trim).filter(|q| !q.is_empty()).map(str::to_lowercase);
        let q_digits: String =
            q.as_deref().map(|s| s.chars().filter(char::is_ascii_digit).collect()).unwrap_or_default();
        let mut items: Vec<g7link_core::Contact> = CONTACTS
            .lock()
            .unwrap()
            .iter()
            .filter(|c| match &q {
                None => true,
                Some(q) => {
                    c.name.to_lowercase().contains(q)
                        || c.numbers.iter().any(|n| {
                            n.number.to_lowercase().contains(q)
                                || (!q_digits.is_empty()
                                    && n.number
                                        .chars()
                                        .filter(char::is_ascii_digit)
                                        .collect::<String>()
                                        .contains(&q_digits))
                        })
                }
            })
            .cloned()
            .collect();
        items.sort_by_key(|a| (!a.starred, a.name.to_lowercase()));
        Ok(items.into_iter().skip(offset as usize).take(limit as usize).collect())
    }
    fn photo_albums(&self) -> std::result::Result<Vec<g7link_core::PhotoAlbum>, String> {
        Ok(GALLERY_ALBUMS.lock().unwrap().clone())
    }
    fn photo_list(
        &self,
        album: Option<&str>,
        before: Option<(i64, &str)>,
        limit: u32,
    ) -> std::result::Result<Vec<g7link_core::PhotoItem>, String> {
        let mut items: Vec<g7link_core::PhotoItem> = GALLERY_ITEMS
            .lock()
            .unwrap()
            .iter()
            .filter(|entry| {
                album.is_none_or(|a| entry.item.album.as_deref() == Some(a))
                    && before.is_none_or(|(date, id)| (entry.item.date, entry.item.id.as_str()) < (date, id))
            })
            .map(|entry| entry.item.clone())
            .collect();
        items.sort_by(|a, b| (b.date, &b.id).cmp(&(a.date, &a.id)));
        items.truncate(limit as usize);
        Ok(items)
    }
    fn photo_thumbs(&self, ids: &[String]) -> std::result::Result<Vec<g7link_core::PhotoThumb>, String> {
        let items = GALLERY_ITEMS.lock().unwrap();
        Ok(ids
            .iter()
            .filter_map(|id| {
                let entry = items.iter().find(|e| e.item.id == *id)?;
                Some(g7link_core::PhotoThumb { id: id.clone(), data: entry.thumb_jpeg.clone() })
            })
            .collect())
    }
    fn open_photo(&self, id: &str) -> std::result::Result<g7link_core::OutgoingFile, String> {
        if id == PHOTO_ID
            && let Some(path) = PHOTO.get()
        {
            println!("A PC asked for the photo; sending it.");
            return Ok(g7link_core::OutgoingFile {
                name: g7link_core::safe_file_name(&path.to_string_lossy()),
                folder: None,
                source: g7link_core::FileSource::Path(path.clone()),
            });
        }
        let items = GALLERY_ITEMS.lock().unwrap();
        let entry = items.iter().find(|e| e.item.id == id).ok_or("no such photo")?;
        println!("A PC asked for gallery item {id}; sending it.");
        Ok(g7link_core::OutgoingFile {
            name: entry.item.name.clone(),
            folder: None,
            source: g7link_core::FileSource::Path(entry.full_path.clone()),
        })
    }
    fn start_ringing(&self) {
        println!("\x07🔔 Ringing! (stop it from the other device)");
    }
    fn stop_ringing(&self) {
        println!("🔕 Stopped ringing.");
    }
    fn set_clipboard(&self, text: &str) -> Result<(), String> {
        println!("Clipboard from a paired device: {text}");
        Ok(())
    }
    fn set_clipboard_image(&self, mime: &str, bytes: &[u8]) -> Result<(), String> {
        let extension = if mime == "image/jpeg" { "jpg" } else { "png" };
        let path = write_new_temp("g7link-clipboard", extension, bytes).map_err(|e| e.to_string())?;
        println!("Clipboard image from a paired device ({} bytes): {}", bytes.len(), path.display());
        Ok(())
    }
    fn media_command(
        &self,
        player: &str,
        action: MediaAction,
        position: Option<u64>,
        _value: Option<&str>,
    ) -> Result<(), MediaError> {
        // The test player has neither shuffle nor loop.
        if matches!(action, MediaAction::Shuffle | MediaAction::Loop) {
            return Err(MediaError::Unsupported);
        }
        println!(
            "A paired device asked {player} to {}{}",
            action.as_str(),
            match position {
                Some(ms) => format!(" to {}", clock(ms)),
                None => String::new(),
            }
        );
        let sender = MEDIA_COMMANDS.get().ok_or(MediaError::NotFound)?;
        sender.send((action, position)).map_err(|_| MediaError::NotFound)
    }
    fn open_link(&self, _from: &DeviceId, url: &str, _user_shared: bool) -> Result<(), String> {
        println!("A paired device sent a link: {url}");
        Ok(())
    }
    fn power(&self, action: PowerAction) -> Result<(), String> {
        println!("A paired device asked this computer to {} (not done: this is the CLI)", action.as_str());
        Ok(())
    }
    fn dismiss_notification(&self, key: &str) -> Result<(), NotificationError> {
        println!("The PC dismissed {key}");
        Ok(())
    }
    fn run_notification_action(
        &self,
        key: &str,
        action: &str,
        reply: Option<&str>,
    ) -> Result<(), NotificationError> {
        match reply {
            Some(text) => {
                println!("The PC replied to {key}: {text}");
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as i64);
                let mut updated = None;
                {
                    let mut notes = CHAT_NOTES.lock().unwrap();
                    if let Some(n) = notes.iter_mut().find(|n| n.key == key) {
                        n.text = Some(text.to_owned());
                        n.when = now;
                        if let Some(conv) = n.conversation.as_mut() {
                            conv.messages.push(NotificationChatMessage {
                                sender: None,
                                text: text.to_owned(),
                                time: now,
                                self_sent: true,
                                avatar: None,
                            });
                        }
                        updated = Some(n.clone());
                    }
                }
                if let (Some(node), Some(note)) = (TEXTS_NODE.get().cloned(), updated) {
                    tokio::runtime::Handle::current().spawn(async move {
                        node.notification_posted(note).await;
                    });
                }
            }
            None => println!("The PC ran action {action} of {key}"),
        }
        Ok(())
    }
    fn remote_input(&self, _peer: &DeviceId, input: g7link_core::RemoteInput) -> Result<(), String> {
        println!("Remote input: {input:?}");
        Ok(())
    }
    fn set_phone_toggle(
        &self,
        id: &str,
        value: &g7link_core::PhoneToggleValue,
    ) -> std::result::Result<(), String> {
        use g7link_core::PhoneToggleValue as V;
        let mut t = sample_toggles();
        match (id, value) {
            ("dnd", V::Bool(on)) => {
                t.dnd = *on;
                println!("Phone DND is now {}.", if *on { "on" } else { "off" });
            }
            ("ringer", V::Mode(mode)) => {
                t.ringer = mode.clone();
                println!("Phone ringer is now {mode}.");
            }
            ("flashlight", V::Bool(on)) => {
                t.flashlight = Some(*on);
                println!("Phone flashlight is now {}.", if *on { "on" } else { "off" });
            }
            ("volume", V::Level(level)) => {
                t.volume = *level;
                println!("Phone volume is now {level}%.");
            }
            ("brightness", V::Level(level)) => {
                t.brightness = *level;
                println!("Phone brightness is now {level}%.");
            }
            ("wifi", V::Bool(on)) => {
                t.wifi = *on;
                println!("Phone Wi-Fi is now {}.", if *on { "on" } else { "off" });
            }
            ("bluetooth", V::Bool(on)) => {
                t.bluetooth = *on;
                println!("Phone Bluetooth is now {}.", if *on { "on" } else { "off" });
            }
            _ => return Err("invalid toggle".into()),
        }
        *TOGGLES.lock().unwrap() = Some(t.clone());
        if let Some(node) = TOGGLES_NODE.get().cloned() {
            tokio::runtime::Handle::current().spawn(async move {
                let _ = node.toggles_changed(t).await;
            });
        }
        Ok(())
    }
    fn deck_press(&self, _peer: &DeviceId, tile: &str) -> Result<(), String> {
        println!("A paired device pressed deck tile {tile}");
        Ok(())
    }
    fn set_pc_audio(&self, _peer: &DeviceId, volume: Option<u8>, muted: Option<bool>) -> Result<(), String> {
        println!("A paired device set PC audio: volume={volume:?} muted={muted:?}");
        Ok(())
    }
    fn storage_list(
        &self,
        path: &str,
    ) -> std::result::Result<Vec<g7link_core::StorageEntry>, g7link_core::StorageError> {
        let s = PHONE_STORAGE.get().ok_or(g7link_core::StorageError::Unsupported)?;
        s.list(path)
    }
    fn storage_open_read(
        &self,
        path: &str,
    ) -> std::result::Result<g7link_core::StorageReadFile, g7link_core::StorageError> {
        let s = PHONE_STORAGE.get().ok_or(g7link_core::StorageError::Unsupported)?;
        s.open_read(path)
    }
    fn storage_write(
        &self,
        path: &str,
        staged: &std::path::Path,
        modified: Option<i64>,
    ) -> std::result::Result<g7link_core::StorageWriteDone, g7link_core::StorageError> {
        let s = PHONE_STORAGE.get().ok_or(g7link_core::StorageError::Unsupported)?;
        let done = s.write(path, staged, modified)?;
        println!("Saved {path} ({} bytes) to phone storage.", done.size);
        Ok(done)
    }
    fn storage_mkdir(&self, path: &str) -> std::result::Result<(), g7link_core::StorageError> {
        let s = PHONE_STORAGE.get().ok_or(g7link_core::StorageError::Unsupported)?;
        s.mkdir(path)?;
        println!("Created folder {path} in phone storage.");
        Ok(())
    }
    fn storage_rename(&self, from: &str, to: &str) -> std::result::Result<(), g7link_core::StorageError> {
        let s = PHONE_STORAGE.get().ok_or(g7link_core::StorageError::Unsupported)?;
        s.rename(from, to)?;
        println!("Renamed {from} -> {to} in phone storage.");
        Ok(())
    }
    fn storage_delete(
        &self,
        path: &str,
        confirmed: bool,
    ) -> std::result::Result<(), g7link_core::StorageError> {
        let s = PHONE_STORAGE.get().ok_or(g7link_core::StorageError::Unsupported)?;
        s.delete(path, confirmed)?;
        println!("Deleted {path} from phone storage.");
        Ok(())
    }
    fn webcam_sink(&self, peer: &DeviceId) -> Option<Arc<dyn g7link_core::WebcamSink>> {
        Some(Arc::new(CliWebcamSink { peer: *peer, frames: std::sync::atomic::AtomicU64::new(0) }))
    }
    fn task_notify(&self, _peer: &DeviceId, task: &TaskNotify) -> Result<(), String> {
        if task.active {
            println!("PC task running [{}]: {}", task.id, task.title);
        } else if let Some(code) = task.exit_code {
            let took = TaskNotify::format_took(task.elapsed_ms);
            if code == 0 {
                println!("PC task finished [{}]: {} ({took})", task.id, task.title);
            } else {
                println!("PC task failed [{}]: {} (exit {code}, {took})", task.id, task.title);
            }
        } else {
            println!("PC task dismissed [{}]", task.id);
        }
        Ok(())
    }
    fn camera_capture_requested(
        &self,
        peer: &DeviceId,
        request: &g7link_core::CameraCaptureRequest,
    ) -> Result<(), String> {
        let node = TOGGLES_NODE.get().cloned().ok_or("camera capture is only available with --as-phone")?;
        let peer_id = *peer;
        let req_id = request.request_id.clone();
        let mode = request.mode;
        println!("A PC asked for Continuity Camera ({}, request {}).", mode.as_str(), req_id);
        let delay_ms = std::env::var("G7LINK_CLI_CAMERA_DELAY_MS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(1200);
        tokio::runtime::Handle::current().spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            let (file_name, jpeg) = match mode {
                g7link_core::CameraCaptureMode::Photo => (
                    "IMG_continuity.jpg".to_owned(),
                    sample_jpeg(800, 600, (255, 140, 82), (180, 62, 92), (255, 232, 160)),
                ),
                g7link_core::CameraCaptureMode::Scan => (
                    "Scan_continuity.jpg".to_owned(),
                    sample_jpeg(800, 600, (246, 244, 238), (232, 228, 220), (52, 108, 176)),
                ),
            };
            let meta = g7link_core::CameraCaptureResultMeta {
                request_id: req_id,
                mode,
                mime: "image/jpeg".into(),
                file_name,
                size: jpeg.len() as u64,
                width: 800,
                height: 600,
            };
            let _ = node.send_camera_capture_result(peer_id, meta, jpeg).await;
        });
        Ok(())
    }
    fn camera_capture_cancelled(&self, _peer: &DeviceId, request_id: &str) {
        println!("Continuity Camera request {request_id} cancelled.");
    }
}

struct CliWebcamSink {
    peer: DeviceId,
    frames: std::sync::atomic::AtomicU64,
}

impl g7link_core::WebcamSink for CliWebcamSink {
    fn config(&self, config: g7link_core::WebcamConfig) {
        println!(
            "Webcam stream from {}: {}x{} @ {} fps ({}, {})",
            self.peer.short(),
            config.width,
            config.height,
            config.fps,
            config.camera,
            config.codec
        );
    }
    fn packet(&self, keyframe: bool, time_us: u64, data: Vec<u8>) {
        let n = self.frames.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if keyframe || n <= 5 || n.is_multiple_of(30) {
            println!(
                "Webcam frame #{n} from {}: {} ({} B, pts {} us)",
                self.peer.short(),
                if keyframe { "keyframe" } else { "frame" },
                data.len(),
                time_us
            );
        }
    }
    fn ended(&self) {
        let total = self.frames.load(std::sync::atomic::Ordering::Relaxed);
        println!("Webcam stream from {} ended ({total} frames received).", self.peer.short());
    }
}
