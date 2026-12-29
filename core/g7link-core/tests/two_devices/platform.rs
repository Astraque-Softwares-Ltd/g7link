// SPDX-License-Identifier: MPL-2.0
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use g7link_core::{
    FileSource, MediaAction, MediaError, NotificationError, OutgoingFile, PcCaptureError, Platform,
    PowerAction,
};

use crate::agent_control::{AGENT_IMAGE, BIG_IMAGE, SENT_QUEUED};
use crate::agent_sessions::{OPEN_SESSION, agent_text_at, big_export};
use crate::agents::{AGENT_THREAD, BUSY_THREAD, THINKING_THREAD, agent_text, agent_thread, thinking_turn};
use crate::harness::{ScreenSink, TestMicSink, TestWebcamSink};
use crate::media::jpeg;

type MmsRecord = (Vec<String>, String, Vec<g7link_core::SmsAttachment>);
type RichClipboardRecord = (String, Option<String>, Option<String>);

/// Holds platform calls until opened, counting the ones it holds.
#[derive(Debug, Default)]
pub(crate) struct Gate {
    open: Mutex<bool>,
    opened: std::sync::Condvar,
    held: std::sync::atomic::AtomicUsize,
}

impl Gate {
    pub(crate) fn pass(&self) {
        self.held.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.opened.wait(open).unwrap();
        }
    }

    pub(crate) fn held(&self) -> usize {
        self.held.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(crate) fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.opened.notify_all();
    }
}

#[derive(Debug, Default)]
pub(crate) struct RecordingPlatform {
    pub(crate) rings: Mutex<Vec<bool>>,
    pub(crate) dismissed: Mutex<Vec<String>>,
    pub(crate) actions: Mutex<Vec<(String, String, Option<String>)>>,
    pub(crate) clipboard: Mutex<Vec<String>>,
    pub(crate) clipboard_private: Mutex<Vec<String>>,
    pub(crate) clipboard_cleared: Mutex<Vec<String>>,
    pub(crate) clipboard_rich: Mutex<Vec<RichClipboardRecord>>,
    pub(crate) images: Mutex<Vec<(String, Vec<u8>)>>,
    pub(crate) media: Mutex<Vec<(String, MediaAction, Option<u64>)>>,
    pub(crate) power: Mutex<Vec<PowerAction>>,
    pub(crate) links: Mutex<Vec<String>>,
    /// Whether each link in `links` came as shared from the sender's share sheet.
    pub(crate) links_shared: Mutex<Vec<bool>>,
    pub(crate) calls: Mutex<Vec<(String, g7link_core::CallCommand)>>,
    pub(crate) dialed: Mutex<Vec<String>>,
    pub(crate) texts: Mutex<Vec<(Vec<String>, String)>>,
    pub(crate) mms_sent: Mutex<Vec<MmsRecord>>,
    pub(crate) mirror_asks: Mutex<Vec<String>>,
    pub(crate) mirror_reject: std::sync::atomic::AtomicBool,
    /// The phone's lock screen is up.
    pub(crate) phone_locked: std::sync::atomic::AtomicBool,
    pub(crate) watch_offers: Mutex<Vec<String>>,
    pub(crate) mic_asks: Mutex<Vec<String>>,
    pub(crate) mic: Arc<TestMicSink>,
    /// What a PC got of a phone's screen.
    pub(crate) screen: Arc<ScreenSink>,
    pub(crate) webcam_asks: Mutex<Vec<String>>,
    pub(crate) webcam: Arc<TestWebcamSink>,
    pub(crate) camera_asks: Mutex<Vec<String>>,
    /// Photos `open_photo` finds, by ID.
    pub(crate) photos: Mutex<std::collections::HashMap<String, std::path::PathBuf>>,
    /// Optional barrier `open_photo` waits on to simulate a slow platform call.
    pub(crate) photo_barrier: Mutex<Option<Arc<std::sync::Barrier>>>,
    /// While set, `contacts` waits for it to open.
    pub(crate) contacts_gate: Mutex<Option<Arc<Gate>>>,
    /// While set, `dismiss_notification` waits for it to open (after recording the key).
    pub(crate) dismiss_gate: Mutex<Option<Arc<Gate>>>,
    pub(crate) remote_inputs: Mutex<Vec<g7link_core::RemoteInput>>,
    pub(crate) phone_toggles: Mutex<Vec<(String, g7link_core::PhoneToggleValue)>>,
    pub(crate) deck_presses: Mutex<Vec<String>>,
    pub(crate) pc_audio_changes: Mutex<Vec<(Option<u8>, Option<bool>)>>,
    pub(crate) pc_audio_outputs: Mutex<Vec<String>>,
    pub(crate) tasks: Mutex<Vec<g7link_core::TaskNotify>>,
    pub(crate) storage: Mutex<Option<g7link_core::FolderStorage>>,
    /// Whether something in `storage` can't be read.
    pub(crate) storage_incomplete: std::sync::atomic::AtomicBool,
    /// What a phone asked of this PC's screen: `shot`, `record`, `stop`.
    pub(crate) capture_asks: Mutex<Vec<String>>,
    /// The file a screenshot or a stopped recording is saved to; without one
    /// the PC answers that it's locked.
    pub(crate) capture_file: Mutex<Option<std::path::PathBuf>>,
    /// Whether taking one shows the screen-sharing dialog first.
    pub(crate) capture_prompts: std::sync::atomic::AtomicBool,
    /// What phones asked of this PC's agents, and by whom.
    pub(crate) agent_requests: Mutex<Vec<(g7link_core::DeviceId, g7link_core::AgentRequest)>>,
    /// Ask tokens already answered.
    pub(crate) agent_answered: Mutex<std::collections::HashSet<String>>,
    /// The sessions this PC lists (`agent.sessions`).
    pub(crate) agent_sessions: Mutex<Vec<g7link_core::AgentSession>>,
    /// Drafts this PC keeps (`agent.draft.*`), by key.
    pub(crate) agent_drafts: Mutex<std::collections::HashMap<String, g7link_core::AgentDraft>>,
    /// While set, an image a phone sent waits for it to open.
    pub(crate) agent_image_gate: Mutex<Option<Arc<Gate>>>,
    /// Values sent with media commands (shuffle, loop).
    pub(crate) media_values: Mutex<Vec<(String, MediaAction, String)>>,
    /// The large picture `media_art` serves, and how often it was asked.
    pub(crate) media_art: Mutex<Option<(Vec<u8>, g7link_core::ArtFormat)>>,
    pub(crate) media_art_asks: AtomicUsize,
    /// The icon `media_icon` serves.
    pub(crate) media_icon: Mutex<Option<Vec<u8>>>,
    /// How long a platform call takes, by hook name: a slow platform, held
    /// with `std::thread::sleep` inside the call.
    pub(crate) delays: Mutex<std::collections::HashMap<&'static str, Duration>>,
    /// When set, what `contacts` lists instead of its fixed few.
    pub(crate) contacts_list: Mutex<Option<Vec<g7link_core::Contact>>>,
}

impl RecordingPlatform {
    /// Takes as long as `hook` was told to.
    pub(crate) fn slow(&self, hook: &'static str) {
        let delay = self.delays.lock().unwrap().get(hook).copied();
        if let Some(delay) = delay {
            std::thread::sleep(delay);
        }
    }

    pub(crate) fn set_delay(&self, hook: &'static str, delay: Duration) {
        self.delays.lock().unwrap().insert(hook, delay);
    }
}

/// 300 steps a page leaves out, one of them of a file whose path never
/// leaves the PC.
fn left_out(from: u64, to: u64) -> g7link_core::AgentLeftOut {
    let file = |path: &str| g7link_core::AgentLeftFile { path: path.into(), adds: 2, dels: 1 };
    g7link_core::AgentLeftOut {
        from,
        to,
        steps: 300,
        files: vec![file("/home/me/.ssh/config"), file("src/login.rs")],
        ..Default::default()
    }
}

impl Platform for RecordingPlatform {
    fn start_ringing(&self) {
        self.rings.lock().unwrap().push(true);
    }
    fn stop_ringing(&self) {
        self.rings.lock().unwrap().push(false);
    }
    fn dismiss_notification(&self, key: &str) -> Result<(), NotificationError> {
        self.dismissed.lock().unwrap().push(key.to_owned());
        let gate = self.dismiss_gate.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.pass();
        }
        Ok(())
    }
    fn run_notification_action(
        &self,
        key: &str,
        action: &str,
        reply: Option<&str>,
    ) -> Result<(), NotificationError> {
        if key == "gone" {
            return Err(NotificationError::NotFound);
        }
        self.actions.lock().unwrap().push((key.to_owned(), action.to_owned(), reply.map(str::to_owned)));
        Ok(())
    }
    fn set_clipboard(&self, text: &str) -> Result<(), String> {
        self.clipboard.lock().unwrap().push(text.to_owned());
        Ok(())
    }
    fn set_clipboard_rich(&self, text: &str, html: Option<&str>, rtf: Option<&str>) -> Result<(), String> {
        self.slow("set_clipboard");
        self.clipboard.lock().unwrap().push(text.to_owned());
        self.clipboard_rich.lock().unwrap().push((
            text.to_owned(),
            html.map(str::to_owned),
            rtf.map(str::to_owned),
        ));
        Ok(())
    }
    fn set_clipboard_private(&self, text: &str) -> Result<(), String> {
        self.clipboard_private.lock().unwrap().push(text.to_owned());
        Ok(())
    }
    fn clear_clipboard_private(&self, text: &str) {
        self.clipboard_cleared.lock().unwrap().push(text.to_owned());
    }
    fn set_clipboard_image(&self, mime: &str, bytes: &[u8]) -> Result<(), String> {
        self.images.lock().unwrap().push((mime.to_owned(), bytes.to_vec()));
        Ok(())
    }
    fn power(&self, action: PowerAction) -> Result<(), String> {
        self.power.lock().unwrap().push(action);
        Ok(())
    }
    fn open_link(&self, _from: &g7link_core::DeviceId, url: &str, user_shared: bool) -> Result<(), String> {
        self.links.lock().unwrap().push(url.to_owned());
        self.links_shared.lock().unwrap().push(user_shared);
        Ok(())
    }
    fn task_notify(
        &self,
        _from: &g7link_core::DeviceId,
        task: &g7link_core::TaskNotify,
    ) -> Result<(), String> {
        self.tasks.lock().unwrap().push(task.clone());
        Ok(())
    }
    fn mirror_sink(
        &self,
        _peer: &g7link_core::DeviceId,
        session: u32,
    ) -> Option<Arc<dyn g7link_core::MirrorSink>> {
        self.mirror_asks.lock().unwrap().push(format!("sink {session}"));
        Some(self.screen.clone())
    }
    fn phone_locked(&self) -> bool {
        self.phone_locked.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn mirror_requested(
        &self,
        _peer: &g7link_core::DeviceId,
        options: &g7link_core::MirrorStart,
    ) -> Result<(), String> {
        if self.mirror_reject.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("consent declined".into());
        }
        let sound = if options.audio { " with sound" } else { "" };
        let app = options.app.as_deref().map(|a| format!(" {a} as {}", options.session)).unwrap_or_default();
        let watch = options.watch.as_deref().map(|p| format!(" watching {p}")).unwrap_or_default();
        let only = match (options.sound_only, options.apps_only) {
            (true, true) => ", the app windows' sound only",
            (true, false) => ", sound only",
            _ => "",
        };
        self.mirror_asks.lock().unwrap().push(format!("start {}{sound}{only}{app}{watch}", options.max_size));
        Ok(())
    }
    fn watch_offered(
        &self,
        _from: &g7link_core::DeviceId,
        player: &str,
        title: Option<&str>,
        file: Option<&g7link_core::WatchFile>,
    ) -> Result<(), String> {
        let file = file.map(|f| format!(" [{} {} at {}]", f.name, f.size, f.position)).unwrap_or_default();
        self.watch_offers.lock().unwrap().push(format!("{player}: {}{file}", title.unwrap_or("")));
        Ok(())
    }
    fn mirror_stop_requested(&self, _peer: &g7link_core::DeviceId, session: u32) {
        self.mirror_asks.lock().unwrap().push(format!("stop {session}"));
    }
    fn mirror_keyframe_requested(&self, _peer: &g7link_core::DeviceId, session: u32) {
        self.mirror_asks.lock().unwrap().push(format!("keyframe {session}"));
    }
    fn mirror_resize_requested(&self, _peer: &g7link_core::DeviceId, session: u32, width: u32, height: u32) {
        self.mirror_asks.lock().unwrap().push(format!("resize {session} {width}x{height}"));
    }
    fn mirror_sound_requested(&self, _peer: &g7link_core::DeviceId, on: bool) {
        self.mirror_asks.lock().unwrap().push(format!("sound on={on}"));
    }
    fn mirror_power_requested(&self, _peer: &g7link_core::DeviceId, stay_awake: bool, screen_off: bool) {
        self.mirror_asks.lock().unwrap().push(format!("power awake={stay_awake} off={screen_off}"));
    }
    fn mirror_input(&self, _peer: &g7link_core::DeviceId, session: u32, input: g7link_core::MirrorInput) {
        self.mirror_asks.lock().unwrap().push(format!("{input:?} on {session}"));
    }
    fn mic_sink(&self, _peer: &g7link_core::DeviceId) -> Option<Arc<dyn g7link_core::MicSink>> {
        Some(self.mic.clone())
    }
    fn mic_requested(&self, _peer: &g7link_core::DeviceId) -> Result<(), String> {
        self.mic_asks.lock().unwrap().push("start".into());
        Ok(())
    }
    fn mic_stop_requested(&self, _peer: &g7link_core::DeviceId) {
        self.mic_asks.lock().unwrap().push("stop".into());
    }
    fn webcam_sink(&self, _peer: &g7link_core::DeviceId) -> Option<Arc<dyn g7link_core::WebcamSink>> {
        self.webcam_asks.lock().unwrap().push("sink".into());
        Some(self.webcam.clone())
    }
    fn webcam_requested(
        &self,
        _peer: &g7link_core::DeviceId,
        options: &g7link_core::WebcamStart,
    ) -> Result<(), String> {
        self.webcam_asks
            .lock()
            .unwrap()
            .push(format!("start {} {}x{} @ {}", options.camera, options.width, options.height, options.fps));
        Ok(())
    }
    fn webcam_stop_requested(&self, _peer: &g7link_core::DeviceId) {
        self.webcam_asks.lock().unwrap().push("stop".into());
    }
    fn webcam_keyframe_requested(&self, _peer: &g7link_core::DeviceId) {
        self.webcam_asks.lock().unwrap().push("keyframe".into());
    }
    fn camera_capture_requested(
        &self,
        _peer: &g7link_core::DeviceId,
        request: &g7link_core::CameraCaptureRequest,
    ) -> Result<(), String> {
        self.camera_asks.lock().unwrap().push(format!("request {} {:?}", request.request_id, request.mode));
        Ok(())
    }
    fn camera_capture_cancelled(&self, _peer: &g7link_core::DeviceId, request_id: &str) {
        self.camera_asks.lock().unwrap().push(format!("cancel {request_id}"));
    }
    fn phone_apps(&self) -> Result<Vec<g7link_core::PhoneApp>, String> {
        let app = |pkg: &str, label: &str, icon: usize| g7link_core::PhoneApp {
            pkg: pkg.into(),
            label: label.into(),
            icon: Some(vec![1; icon]),
        };
        Ok(vec![
            app("com.example.notes", "notes", 100),
            app("com.example.chat", "Chat", 100),
            // Not a package name: never offered.
            app("not a package", "Bad", 10),
            // Too big an icon: shown without.
            app("com.example.maps", "Maps", 9 * 1024),
        ])
    }
    fn app_act(
        &self,
        _peer: &g7link_core::DeviceId,
        session: u32,
        act: g7link_core::AppAct,
    ) -> g7link_core::MirrorActed {
        use g7link_core::{AppAct, AppActError, MirrorActed, PhoneApp};
        self.mirror_asks.lock().unwrap().push(format!("act {act:?} on {session}"));
        match act {
            AppAct::Find { app } if app == "habits" => MirrorActed {
                app: Some(PhoneApp { pkg: "com.example.habits".into(), label: "Habits".into(), icon: None }),
                ..Default::default()
            },
            AppAct::Log { app } => MirrorActed {
                log: Some(format!("{}{app} crashed", "é".repeat(64 * 1024))),
                ..Default::default()
            },
            AppAct::Find { .. } => {
                MirrorActed { apps: vec!["Habits".into()], ..MirrorActed::failed(AppActError::NoApp) }
            }
            // Too big for the link: never sent.
            AppAct::Back => MirrorActed { picture: Some(vec![1; 2 << 20]), ..Default::default() },
            // As much as there can be, in letters of four bytes.
            _ => MirrorActed {
                picture: Some(vec![7; 900 * 1024]),
                elements: vec![
                    g7link_core::AppElement {
                        role: "𝔹".repeat(40),
                        text: "𝔹".repeat(400),
                        state: "𝔹".repeat(400),
                        x: f32::NAN,
                        y: 7.0,
                        ..Default::default()
                    };
                    400
                ],
                ..Default::default()
            },
        }
    }
    fn sms_threads(&self, limit: u32) -> Result<Vec<g7link_core::SmsThread>, String> {
        let thread = |i: u32| g7link_core::SmsThread {
            id: i.to_string(),
            addresses: vec![format!("+1555010{i}")],
            names: vec![],
            snippet: format!("text {i}"),
            date: 1_790_000_000_000 - i64::from(i),
            unread: i % 2,
            photo: None,
        };
        Ok((0..5).map(thread).take(limit as usize).collect())
    }
    fn sms_app(&self) -> Option<String> {
        Some("com.example.messaging".into())
    }
    fn sms_messages(
        &self,
        thread: &str,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<g7link_core::SmsMessage>, String> {
        let message = |date: i64| g7link_core::SmsMessage {
            id: date.to_string(),
            thread: thread.to_owned(),
            address: "+15550100".into(),
            body: format!("at {date}"),
            date,
            outgoing: date % 2 == 0,
            status: None,
            parts: vec![g7link_core::SmsPart { id: "p1".into(), mime: "image/jpeg".into(), size: 3 }],
        };
        let newest = before.unwrap_or(100);
        Ok((0..newest).rev().take(limit as usize).map(message).collect())
    }
    fn sms_send(&self, to: &[String], body: &str) -> Result<(), String> {
        self.texts.lock().unwrap().push((to.to_vec(), body.to_owned()));
        Ok(())
    }
    fn send_sms_with_attachments(
        &self,
        to: &[String],
        body: &str,
        attachments: &[g7link_core::SmsAttachment],
    ) -> Result<(), String> {
        if attachments.is_empty() {
            return self.sms_send(to, body);
        }
        self.mms_sent.lock().unwrap().push((to.to_vec(), body.to_owned(), attachments.to_vec()));
        Ok(())
    }
    fn sms_part(&self, id: &str) -> Result<(String, Vec<u8>), String> {
        self.slow("sms_part");
        if id == "big" {
            return Ok(("image/jpeg".into(), vec![7; 900 * 1024]));
        }
        if id == "p1" { Ok(("image/jpeg".into(), vec![1, 2, 3])) } else { Err("gone".into()) }
    }
    fn call_command(&self, id: &str, command: g7link_core::CallCommand) -> Result<(), String> {
        self.slow("call_command");
        self.calls.lock().unwrap().push((id.to_owned(), command));
        Ok(())
    }
    fn call_log(&self, before: Option<i64>, limit: u32) -> Result<Vec<g7link_core::CallLogEntry>, String> {
        let entry = |date: i64| g7link_core::CallLogEntry {
            id: format!("log:{date}"),
            number: format!("+1555010{date}"),
            name: (date % 2 == 0).then(|| format!("Caller {date}")),
            direction: match date % 4 {
                0 => "incoming",
                1 => "outgoing",
                2 => "missed",
                _ => "rejected",
            }
            .into(),
            date,
            duration: if date % 2 == 0 { 42 } else { 0 },
            // Entry 3 has an oversized photo that the core should drop.
            photo: match date {
                4 => Some(vec![0xff, 0xd8]),
                3 => Some(vec![0; 20 * 1024]),
                _ => None,
            },
        };
        let newest = before.unwrap_or(5);
        Ok((0..newest).rev().take(limit as usize).map(entry).collect())
    }
    fn call_dial(&self, number: &str) -> Result<(), String> {
        self.dialed.lock().unwrap().push(number.to_owned());
        Ok(())
    }
    fn call_sims(&self) -> Result<g7link_core::CallSims, String> {
        Ok(g7link_core::CallSims {
            sims: vec![
                g7link_core::CallSim { id: "1".into(), label: "SIM 1 · Airtel".into() },
                g7link_core::CallSim { id: "2".into(), label: "SIM 2 · Jio".into() },
            ],
            default: None,
        })
    }
    fn call_dial_on(&self, number: &str, sim: &str) -> Result<(), String> {
        self.dialed.lock().unwrap().push(format!("{number} on {sim}"));
        Ok(())
    }
    fn contacts(
        &self,
        query: Option<&str>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<g7link_core::Contact>, String> {
        use g7link_core::{Contact, ContactNumber};
        let gate = self.contacts_gate.lock().unwrap().clone();
        if let Some(gate) = gate {
            gate.pass();
        }
        self.slow("contacts");
        if let Some(list) = self.contacts_list.lock().unwrap().clone() {
            return Ok(list);
        }
        let all = vec![
            Contact {
                id: "c1".into(),
                name: "Sam Rivera".into(),
                numbers: vec![ContactNumber { number: "+15550100".into(), label: Some("Mobile".into()) }],
                starred: true,
                photo: Some(vec![0xff, 0xd8]),
            },
            Contact {
                id: "c2".into(),
                name: "Alex Chen".into(),
                numbers: vec![ContactNumber { number: "+15550188".into(), label: Some("Mobile".into()) }],
                starred: true,
                // Oversized photo: should be dropped by core rather than dropping the contact.
                photo: Some(vec![0; 20 * 1024]),
            },
            Contact {
                id: "c3".into(),
                name: "Jordan Patel".into(),
                numbers: vec![ContactNumber { number: "+15550155".into(), label: Some("Work".into()) }],
                starred: false,
                photo: None,
            },
            Contact {
                id: "c4".into(),
                name: "Priya Nair".into(),
                numbers: vec![ContactNumber { number: "+15550172".into(), label: None }],
                starred: false,
                photo: None,
            },
        ];
        let q = query.map(str::to_lowercase);
        Ok(all
            .into_iter()
            .filter(|c| match &q {
                None => true,
                Some(q) => {
                    c.name.to_lowercase().contains(q)
                        || c.numbers.iter().any(|n| n.number.to_lowercase().contains(q))
                }
            })
            .skip(offset as usize)
            .take(limit as usize)
            .collect())
    }
    fn open_photo(&self, id: &str) -> Result<OutgoingFile, String> {
        let barrier = self.photo_barrier.lock().unwrap().clone();
        if let Some(barrier) = barrier {
            barrier.wait();
            barrier.wait();
        }
        let path = self.photos.lock().unwrap().get(id).cloned().ok_or("gone")?;
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        Ok(OutgoingFile { name, folder: None, source: FileSource::Path(path) })
    }
    fn photo_albums(&self) -> Result<Vec<g7link_core::PhotoAlbum>, String> {
        use g7link_core::PhotoAlbum;
        Ok(vec![
            PhotoAlbum { id: "cam".into(), name: "Camera".into(), count: 3, cover: Some("media:4".into()) },
            PhotoAlbum {
                id: "shots".into(),
                name: "Screenshots".into(),
                count: 2,
                cover: Some("media:3".into()),
            },
        ])
    }
    fn photo_list(
        &self,
        album: Option<&str>,
        before: Option<(i64, &str)>,
        limit: u32,
    ) -> Result<Vec<g7link_core::PhotoItem>, String> {
        use g7link_core::PhotoItem;
        let all = vec![
            PhotoItem {
                id: "media:4".into(),
                name: "IMG_4.jpg".into(),
                date: 4_000,
                size: 100,
                width: 1920,
                height: 1080,
                duration: None,
                album: Some("cam".into()),
            },
            PhotoItem {
                id: "media:3".into(),
                name: "Screenshot_3.png".into(),
                date: 3_000,
                size: 80,
                width: 1080,
                height: 2400,
                duration: None,
                album: Some("shots".into()),
            },
            PhotoItem {
                id: "media:2".into(),
                name: "VID_2.mp4".into(),
                // Taken the same millisecond as media:3, across a page break.
                date: 3_000,
                size: 5_000,
                width: 1920,
                height: 1080,
                duration: Some(14),
                album: Some("cam".into()),
            },
            PhotoItem {
                id: "media:1".into(),
                name: "IMG_1.jpg".into(),
                date: 1_000,
                size: 90,
                width: 1920,
                height: 1080,
                duration: None,
                album: Some("cam".into()),
            },
            PhotoItem {
                id: "media:0".into(),
                name: "Screenshot_0.png".into(),
                date: 500,
                size: 70,
                width: 1080,
                height: 2400,
                duration: None,
                album: Some("shots".into()),
            },
        ];
        Ok(all
            .into_iter()
            .filter(|i| album.is_none_or(|a| i.album.as_deref() == Some(a)))
            .filter(|i| before.is_none_or(|(date, id)| i.date < date || (i.date == date && *i.id < *id)))
            .take(limit as usize)
            .collect())
    }
    fn photo_delete(&self, ids: &[String]) -> Result<u32, String> {
        Ok(ids.iter().filter(|id| id.as_str() != "gone").count() as u32)
    }
    fn photo_thumbs(&self, ids: &[String]) -> Result<Vec<g7link_core::PhotoThumb>, String> {
        self.slow("photo_thumbs");
        use g7link_core::PhotoThumb;
        Ok(ids
            .iter()
            .filter_map(|id| match id.as_str() {
                "media:4" | "media:3" | "media:2" | "media:1" | "media:0" => Some(PhotoThumb {
                    id: id.clone(),
                    data: vec![0xff, 0xd8, id.as_bytes().last().copied().unwrap()],
                }),
                "oversized" => {
                    Some(PhotoThumb { id: id.clone(), data: vec![0; g7link_core::PHOTO_MAX_THUMB_BYTES + 1] })
                }
                _ => None,
            })
            .collect())
    }
    fn media_command(
        &self,
        player: &str,
        action: MediaAction,
        position: Option<u64>,
        value: Option<&str>,
    ) -> Result<(), MediaError> {
        if player == "gone" {
            return Err(MediaError::NotFound);
        }
        self.slow("media_command");
        self.media.lock().unwrap().push((player.to_owned(), action, position));
        if let Some(value) = value {
            self.media_values.lock().unwrap().push((player.to_owned(), action, value.to_owned()));
        }
        Ok(())
    }
    fn media_art(&self, _key: &str) -> Option<(Vec<u8>, g7link_core::ArtFormat)> {
        self.media_art_asks.fetch_add(1, Ordering::SeqCst);
        self.media_art.lock().unwrap().clone()
    }
    fn media_icon(&self, _key: &str) -> Option<Vec<u8>> {
        self.media_icon.lock().unwrap().clone()
    }
    fn remote_input(
        &self,
        _peer: &g7link_core::DeviceId,
        input: g7link_core::RemoteInput,
    ) -> Result<(), String> {
        self.slow("remote_input");
        self.remote_inputs.lock().unwrap().push(input);
        Ok(())
    }
    fn set_phone_toggle(&self, id: &str, value: &g7link_core::PhoneToggleValue) -> Result<(), String> {
        self.phone_toggles.lock().unwrap().push((id.to_owned(), value.clone()));
        Ok(())
    }
    fn deck_press(&self, _from: &g7link_core::DeviceId, tile: &str) -> Result<(), String> {
        self.deck_presses.lock().unwrap().push(tile.to_owned());
        Ok(())
    }
    fn agent_request(
        &self,
        from: &g7link_core::DeviceId,
        request: g7link_core::AgentRequest,
    ) -> Result<g7link_core::AgentReply, g7link_core::AgentFailure> {
        use g7link_core::{AgentFailure, AgentReply, AgentRequest};
        self.agent_requests.lock().unwrap().push((*from, request.clone()));
        match request {
            AgentRequest::SessionRead { .. } | AgentRequest::Read { .. } => self.slow("agent_read"),
            _ => self.slow("agent_request"),
        }
        match request {
            AgentRequest::Threads => {
                Ok(AgentReply::Threads(vec![agent_thread(AGENT_THREAD, "working", true)]))
            }
            AgentRequest::Start { .. } => Ok(AgentReply::Thread(agent_thread(AGENT_THREAD, "working", true))),
            AgentRequest::Send { thread, .. } if thread == BUSY_THREAD => Err(AgentFailure::Busy),
            AgentRequest::Send { .. } | AgentRequest::Cancel { .. } => Ok(AgentReply::Ok),
            AgentRequest::Read { thread, .. } if thread == THINKING_THREAD => {
                Ok(AgentReply::Items(g7link_core::AgentItems {
                    thread: agent_thread(&thread, "working", false),
                    items: thinking_turn(),
                    ..Default::default()
                }))
            }
            AgentRequest::Read { thread, .. } => Ok(AgentReply::Items(g7link_core::AgentItems {
                thread: agent_thread(&thread, "done", false),
                items: vec![agent_text(1, "Hello")],
                ..Default::default()
            })),
            AgentRequest::Answer { token, .. } => {
                if self.agent_answered.lock().unwrap().insert(token) {
                    Ok(AgentReply::Ok)
                } else {
                    Err(AgentFailure::NotFound)
                }
            }
            AgentRequest::Sessions => Ok(AgentReply::Sessions(self.agent_sessions.lock().unwrap().clone())),
            AgentRequest::SessionRead { session, whole, .. } => {
                let found = self.agent_sessions.lock().unwrap().iter().find(|s| s.id == session).cloned();
                let session = found.ok_or(AgentFailure::NotFound)?;
                Ok(AgentReply::SessionItems(g7link_core::AgentSessionItems {
                    session,
                    items: vec![agent_text_at(0, "Hello"), agent_text_at(5 << 6, "Working on it.")],
                    more_before: false,
                    left_out: whole.then(|| left_out(1 << 6, 4 << 6)).into_iter().collect(),
                }))
            }
            AgentRequest::SessionWatch { .. } => Ok(AgentReply::Ok),
            AgentRequest::SessionContinue { session } if session == OPEN_SESSION => Err(AgentFailure::Busy),
            AgentRequest::SessionContinue { .. } => {
                Ok(AgentReply::Thread(agent_thread(AGENT_THREAD, "done", true)))
            }
            AgentRequest::Export { thread: Some(thread), session: None } if thread == AGENT_THREAD => {
                Ok(AgentReply::Export(g7link_core::AgentExport {
                    text: big_export("List the files here."),
                    truncated: false,
                    file_name: "claude-list-the-files-here-2026-11-19.md".into(),
                }))
            }
            AgentRequest::Export { thread: Some(thread), session: None } if thread == BUSY_THREAD => {
                // Over the limit, with controls and a path for a name: the PC cuts and cleans it.
                Ok(AgentReply::Export(g7link_core::AgentExport {
                    text: format!("# Big\u{1b}\n{}", "y".repeat(g7link_core::agent::MAX_EXPORT_BYTES)),
                    truncated: false,
                    file_name: "/home/me/big.md".into(),
                }))
            }
            AgentRequest::Export { thread: None, session: Some(session) } => {
                let found = self.agent_sessions.lock().unwrap().iter().find(|s| s.id == session).cloned();
                let session = found.ok_or(AgentFailure::NotFound)?;
                Ok(AgentReply::Export(g7link_core::AgentExport {
                    text: big_export(&session.title),
                    truncated: false,
                    file_name: "claude-fix-the-login-test-2026-11-19.md".into(),
                }))
            }
            AgentRequest::Export { .. } => Err(AgentFailure::NotFound),
            AgentRequest::Configure { thread, model, effort, mode, .. } => {
                let mut configured = agent_thread(&thread, "done", false);
                configured.mode = mode.unwrap_or(configured.mode);
                configured.model = model.filter(|m| !m.is_empty());
                configured.effort = effort.filter(|e| !e.is_empty());
                Ok(AgentReply::Thread(configured))
            }
            AgentRequest::Queue { id, .. } if id == SENT_QUEUED => Err(AgentFailure::NotFound),
            AgentRequest::Queue { .. } | AgentRequest::Implement { .. } => Ok(AgentReply::Ok),
            AgentRequest::QuestionAnswer { token, .. } | AgentRequest::QuestionDismiss { token } => {
                if self.agent_answered.lock().unwrap().insert(token) {
                    Ok(AgentReply::Ok)
                } else {
                    Err(AgentFailure::NotFound)
                }
            }
            AgentRequest::Files { .. } => {
                let hit = |path: &str, dir: bool| g7link_core::AgentFileHit { path: path.into(), dir };
                Ok(AgentReply::Files(g7link_core::AgentFiles {
                    files: vec![
                        hit("src/main.rs", false),
                        hit("/home/me/.ssh/id_ed25519", false),
                        hit("../../etc/passwd", false),
                        hit("src/", true),
                    ],
                    more: false,
                }))
            }
            AgentRequest::Commands { .. } => {
                let command = |name: &str, kind: &str| g7link_core::AgentCommand {
                    name: name.into(),
                    note: Some("Does a thing".into()),
                    hint: None,
                    kind: kind.into(),
                };
                Ok(AgentReply::Commands(vec![
                    command("/review", "command"),
                    command("two words", "command"),
                    command("pdf", "skill"),
                ]))
            }
            AgentRequest::DraftGet { key } => {
                Ok(AgentReply::Draft(self.agent_drafts.lock().unwrap().get(&key).cloned()))
            }
            AgentRequest::DraftSet { key, text, images, rev } => {
                let mut drafts = self.agent_drafts.lock().unwrap();
                let stored = drafts.get(&key).cloned();
                let current = stored.as_ref().map_or(0, |d| d.rev);
                if rev != current {
                    return Ok(AgentReply::DraftSaved(g7link_core::AgentDraftSaved {
                        rev: current,
                        conflict: stored,
                    }));
                }
                let images = images
                    .into_iter()
                    .map(|id| g7link_core::AgentImage { id, ..Default::default() })
                    .collect();
                let draft = g7link_core::AgentDraft {
                    key: key.clone(),
                    text,
                    images,
                    rev: current + 1,
                    by_name: Some("Pixel".into()),
                };
                drafts.insert(key, draft);
                Ok(AgentReply::DraftSaved(g7link_core::AgentDraftSaved { rev: current + 1, conflict: None }))
            }
            AgentRequest::ImageAdd { name, bytes } => {
                let gate = self.agent_image_gate.lock().unwrap().clone();
                if let Some(gate) = gate {
                    gate.pass();
                }
                Ok(AgentReply::Image(g7link_core::AgentImage {
                    id: format!("{:032x}", bytes.len()),
                    name,
                    bytes: bytes.len() as u32,
                    w: 640,
                    h: 480,
                }))
            }
            AgentRequest::ImageThumb { id, .. } if id == AGENT_IMAGE => Ok(AgentReply::Thumb(jpeg(9_000))),
            AgentRequest::ImageThumb { id, .. } if id == BIG_IMAGE => Ok(AgentReply::Thumb(jpeg(200 * 1024))),
            AgentRequest::ImageThumb { .. } => Err(AgentFailure::NotFound),
            // History and undo (§6): tests/agent_history.rs has its own host.
            _ => Err(AgentFailure::Unsupported),
        }
    }
    fn set_pc_audio(
        &self,
        _from: &g7link_core::DeviceId,
        volume: Option<u8>,
        muted: Option<bool>,
    ) -> Result<(), String> {
        self.pc_audio_changes.lock().unwrap().push((volume, muted));
        Ok(())
    }
    fn set_pc_audio_output(&self, _from: &g7link_core::DeviceId, id: &str) -> Result<(), String> {
        self.pc_audio_outputs.lock().unwrap().push(id.to_owned());
        Ok(())
    }
    fn storage_list(&self, path: &str) -> Result<Vec<g7link_core::StorageEntry>, g7link_core::StorageError> {
        let guard = self.storage.lock().unwrap();
        let storage = guard.as_ref().ok_or(g7link_core::StorageError::Unsupported)?;
        storage.list(path)
    }
    fn storage_listing(&self, path: &str) -> Result<g7link_core::StorageListing, g7link_core::StorageError> {
        let incomplete = self.storage_incomplete.load(std::sync::atomic::Ordering::SeqCst);
        Ok(g7link_core::StorageListing { entries: self.storage_list(path)?, incomplete })
    }
    fn storage_open_read(
        &self,
        path: &str,
    ) -> Result<g7link_core::StorageReadFile, g7link_core::StorageError> {
        let guard = self.storage.lock().unwrap();
        let storage = guard.as_ref().ok_or(g7link_core::StorageError::Unsupported)?;
        storage.open_read(path)
    }
    fn storage_write(
        &self,
        path: &str,
        staged: &std::path::Path,
        modified: Option<i64>,
    ) -> Result<g7link_core::StorageWriteDone, g7link_core::StorageError> {
        let guard = self.storage.lock().unwrap();
        let storage = guard.as_ref().ok_or(g7link_core::StorageError::Unsupported)?;
        storage.write(path, staged, modified)
    }
    fn storage_mkdir(&self, path: &str) -> Result<(), g7link_core::StorageError> {
        let guard = self.storage.lock().unwrap();
        let storage = guard.as_ref().ok_or(g7link_core::StorageError::Unsupported)?;
        storage.mkdir(path)
    }
    fn storage_rename(&self, from: &str, to: &str) -> Result<(), g7link_core::StorageError> {
        let guard = self.storage.lock().unwrap();
        let storage = guard.as_ref().ok_or(g7link_core::StorageError::Unsupported)?;
        storage.rename(from, to)
    }
    fn storage_delete(&self, path: &str, confirmed: bool) -> Result<(), g7link_core::StorageError> {
        let guard = self.storage.lock().unwrap();
        let storage = guard.as_ref().ok_or(g7link_core::StorageError::Unsupported)?;
        storage.delete(path, confirmed)
    }
    fn pc_capture_shot(
        &self,
        _peer: &g7link_core::DeviceId,
        prompt: g7link_core::CapturePrompt,
    ) -> Result<std::path::PathBuf, PcCaptureError> {
        self.capture_asks.lock().unwrap().push("shot".into());
        if self.capture_prompts.load(std::sync::atomic::Ordering::SeqCst) {
            prompt();
            // The person takes a moment; a phone that has its answer drops the prompt.
            std::thread::sleep(Duration::from_millis(200));
        }
        self.capture_file.lock().unwrap().clone().ok_or(PcCaptureError::Locked)
    }
    fn pc_capture_record_start(
        &self,
        _peer: &g7link_core::DeviceId,
        _prompt: g7link_core::CapturePrompt,
    ) -> Result<(), PcCaptureError> {
        let mut asks = self.capture_asks.lock().unwrap();
        if asks.last().is_some_and(|a| a == "record") {
            return Err(PcCaptureError::Busy);
        }
        asks.push("record".into());
        Ok(())
    }
    fn pc_capture_record_stop(
        &self,
        _peer: &g7link_core::DeviceId,
    ) -> Result<std::path::PathBuf, PcCaptureError> {
        let mut asks = self.capture_asks.lock().unwrap();
        if asks.last().is_none_or(|a| a != "record") {
            return Err(PcCaptureError::NotRecording);
        }
        asks.push("stop".into());
        self.capture_file.lock().unwrap().clone().ok_or_else(|| PcCaptureError::Failed("no file".into()))
    }
}
