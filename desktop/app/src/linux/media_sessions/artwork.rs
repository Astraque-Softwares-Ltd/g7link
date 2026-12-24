// SPDX-License-Identifier: GPL-3.0-or-later
//! Players' artwork as a phone takes it: read or fetched within limits, and kept by key.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use g7link_core::ArtFormat;

use super::lock;
use crate::sys::image::Bitmap;

/// Maximum inline artwork payload (256 KiB); larger covers are scaled and JPEG-encoded.
pub(super) const ART_BYTES: usize = 256 * 1024;
/// The small picture's longest side, stepping down until it fits.
const ART_SIDES: [u32; 4] = [360, 280, 220, 160];
/// The large picture (`art_full`): at most 2 MiB (`media_limits::ART_FULL_BYTES`)
/// and 1200 px on its longer side, stepping down until it fits.
pub(super) const ART_FULL_BYTES: usize = 2 * 1024 * 1024;
const ART_FULL_SIDES: [u32; 3] = [1200, 1000, 800];
/// Large pictures kept for phones to fetch.
pub(super) const KEPT_FULL_ART: usize = 4;
/// The largest art file read from disk.
const ART_FILE_BYTES: u64 = 16 * 1024 * 1024;
/// The largest picture loaded from an `https://` art URL, and how long that may take.
pub(super) const HTTPS_ART_BYTES: usize = 4 * 1024 * 1024;
const HTTPS_ART_TIMEOUT: Duration = Duration::from_secs(5);
const HTTPS_ART_REDIRECTS: u32 = 3;
pub(super) const MAX_ART_URL_BYTES: usize = 4096;
/// The largest picture from the network decoded (64 MiB of pixels).
const MAX_FETCHED_PIXELS: u64 = 4096 * 4096;
/// Artwork that couldn't be loaded is tried again after this.
pub(super) const ART_RETRY: Duration = Duration::from_secs(10 * 60);
/// Artwork URLs remembered at most.
const MAX_ART_URLS: usize = 64;
/// Large pictures by key, for `media.art`.
pub(super) static FULL_ART: Mutex<FullArt> = Mutex::new(FullArt::new());

pub(super) fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

pub(super) fn art_key(bytes: &[u8]) -> String {
    format!("{:016x}", fnv(bytes))
}

pub(super) const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// A JPEG's or PNG's format and size from its header, without decoding it.
/// Whether a picture's bytes run to its format's own end: a JPEG's end-of-image marker, or a PNG's
/// IEND chunk (with its CRC).
fn complete(format: ArtFormat, bytes: &[u8]) -> bool {
    match format {
        ArtFormat::Jpeg => bytes.ends_with(&[0xFF, 0xD9]),
        ArtFormat::Png => bytes.len() >= 12 && &bytes[bytes.len() - 8..bytes.len() - 4] == b"IEND",
    }
}

pub(super) fn picture_header(bytes: &[u8]) -> Option<(ArtFormat, u32, u32)> {
    if bytes.starts_with(PNG_SIGNATURE) {
        if bytes.get(12..16)? != b"IHDR" {
            return None;
        }
        let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
        let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
        return (width > 0 && height > 0).then_some((ArtFormat::Png, width, height));
    }
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    while at + 1 < bytes.len() {
        if bytes[at] != 0xFF {
            return None;
        }
        let marker = bytes[at + 1];
        at += if marker == 0xFF { 1 } else { 2 };
        match marker {
            0xFF | 0x01 | 0xD0..=0xD8 => continue,
            0xD9 | 0xDA => return None,
            _ => {}
        }
        let length = usize::from(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
        if length < 2 {
            return None;
        }
        if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
            let frame = bytes.get(at + 2..at + length)?;
            let height = u32::from(u16::from_be_bytes(frame.get(1..3)?.try_into().ok()?));
            let width = u32::from(u16::from_be_bytes(frame.get(3..5)?.try_into().ok()?));
            return (width > 0 && height > 0).then_some((ArtFormat::Jpeg, width, height));
        }
        at += length;
    }
    None
}

/// A picture as it's sent: its key is the FNV-1a hash of its bytes.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Art {
    pub(super) key: String,
    pub(super) bytes: Vec<u8>,
    pub(super) kind: ArtFormat,
    /// Its longer side, when known.
    longest: Option<u32>,
}

impl Art {
    fn new(bytes: Vec<u8>, kind: ArtFormat, longest: Option<u32>) -> Art {
        Art { key: art_key(&bytes), bytes, kind, longest }
    }
}

/// A player's artwork: the small picture sent inline and, when the cover
/// is bigger than that, the large one.
#[derive(Default)]
pub(super) struct Pictures {
    pub(super) small: Option<Art>,
    pub(super) full: Option<Art>,
}

impl Pictures {
    /// Artwork from a file a player named: passed on as it is where it fits.
    pub(super) fn from_file(bytes: &[u8]) -> Pictures {
        let header = picture_header(bytes);
        let mut decoded = Decoded { bytes, bitmap: None };
        let is_png = bytes.starts_with(b"\x89PNG");
        let small = if (is_png || bytes.starts_with(b"\xFF\xD8\xFF")) && bytes.len() <= ART_BYTES {
            let kind = if is_png { ArtFormat::Png } else { ArtFormat::Jpeg };
            Some(Art::new(bytes.to_vec(), kind, header.map(|(_, w, h)| w.max(h))))
        } else {
            decoded.get().and_then(|bitmap| reencode(bitmap, &ART_SIDES, 85, ART_BYTES))
        };
        let full = match header {
            Some((kind, w, h)) if w.max(h) <= ART_FULL_SIDES[0] && bytes.len() <= ART_FULL_BYTES => {
                Some(Art::new(bytes.to_vec(), kind, Some(w.max(h))))
            }
            _ => decoded.get().and_then(|bitmap| reencode(bitmap, &ART_FULL_SIDES, 88, ART_FULL_BYTES)),
        };
        Pictures::new(small, full)
    }

    /// Artwork from the network: only a JPEG or PNG of a sane size, decoded
    /// and encoded again, never passed on as it came.
    pub(super) fn from_network(bytes: &[u8]) -> Pictures {
        let fits = |w: u32, h: u32| u64::from(w) * u64::from(h) <= MAX_FETCHED_PIXELS;
        let Some((format, width, height)) = picture_header(bytes).filter(|&(_, w, h)| fits(w, h)) else {
            return Pictures::default();
        };
        // A download cut short decodes with a grey band where the rest should be.
        if !complete(format, bytes) {
            return Pictures::default();
        }
        let Ok(bitmap) = super::super::image::decode(bytes) else { return Pictures::default() };
        let whole = bitmap.width > 0
            && bitmap.height > 0
            && fits(bitmap.width, bitmap.height)
            && bitmap.width.max(bitmap.height) == width.max(height);
        if !whole {
            return Pictures::default();
        }
        let small = reencode(&bitmap, &ART_SIDES, 85, ART_BYTES);
        let full = reencode(&bitmap, &ART_FULL_SIDES, 88, ART_FULL_BYTES);
        Pictures::new(small, full)
    }

    /// Keeps the large picture only when it's bigger than the small one.
    fn new(small: Option<Art>, full: Option<Art>) -> Pictures {
        let bigger = |full: &Art| match &small {
            None => true,
            Some(small) => {
                full.key != small.key && matches!((full.longest, small.longest), (Some(f), Some(s)) if f > s)
            }
        };
        let full = full.filter(bigger);
        Pictures { small, full }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.small.is_none() && self.full.is_none()
    }
}

/// A picture decoded at most once, when it's first needed.
struct Decoded<'a> {
    bytes: &'a [u8],
    bitmap: Option<Option<Bitmap>>,
}

impl Decoded<'_> {
    fn get(&mut self) -> Option<&Bitmap> {
        let bytes = self.bytes;
        self.bitmap.get_or_insert_with(|| super::super::image::decode(bytes).ok()).as_ref()
    }
}

/// `bitmap` as a JPEG of at most `limit` bytes, at the first of `sides` that fits.
fn reencode(bitmap: &Bitmap, sides: &[u32], quality: u8, limit: usize) -> Option<Art> {
    sides.iter().find_map(|&side| {
        let scaled = super::super::image::scale_to(bitmap, side);
        let jpeg =
            super::super::image::encode_jpeg(&scaled, quality).ok().filter(|jpeg| jpeg.len() <= limit)?;
        Some(Art::new(jpeg, ArtFormat::Jpeg, Some(scaled.width.max(scaled.height))))
    })
}

/// An art file's bytes: a regular file of at most [`ART_FILE_BYTES`].
/// Opened without blocking, so a FIFO in its place can't hang the thread.
pub(super) fn read_art_file(path: &Path) -> Option<Vec<u8>> {
    let file: File =
        OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY).open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > ART_FILE_BYTES {
        return None;
    }
    let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).ok()?);
    file.take(ART_FILE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    (!bytes.is_empty() && bytes.len() as u64 <= ART_FILE_BYTES).then_some(bytes)
}

/// `url` when it's an `https://` URL fit to fetch: nothing that isn't
/// printable, and no user name or password.
pub(super) fn https_art_url(url: &str) -> Option<&str> {
    let url = url.trim();
    if url.len() > MAX_ART_URL_BYTES || url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let rest = url.get(8..).filter(|_| url.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://")))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    (!authority.is_empty() && !authority.contains('@')).then_some(url)
}

/// `curl` for one picture: no config file (`-q` first), https only even
/// after a redirect, a few redirects, 5 s in all, a size cap, no URL
/// globbing, and no cookies or credentials (none are given).
pub(super) fn curl_art_args(url: &str) -> Vec<String> {
    let secs = HTTPS_ART_TIMEOUT.as_secs().to_string();
    [
        "-q",
        "--silent",
        "--fail",
        "--globoff",
        "--location",
        "--max-redirs",
        &HTTPS_ART_REDIRECTS.to_string(),
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        &secs,
        "--max-time",
        &secs,
        "--max-filesize",
        &HTTPS_ART_BYTES.to_string(),
        "-H",
        "Accept: image/jpeg, image/png",
        "-A",
        &format!("G7Link/{} (Linux)", env!("CARGO_PKG_VERSION")),
        "--",
        url,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

/// Fetches an `https://` art URL: at most [`HTTPS_ART_BYTES`], in at most
/// [`HTTPS_ART_TIMEOUT`] (curl stops itself; this stops curl a second later
/// if it hasn't). Errors never name the URL.
pub(super) fn fetch_https_art(url: &str) -> Result<Vec<u8>, &'static str> {
    let url = https_art_url(url).ok_or("not an https URL")?;
    let mut child = Command::new("curl")
        .args(curl_art_args(url))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "curl isn't available")?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("no output");
    };
    let (sent, received) = mpsc::channel();
    let reader = std::thread::Builder::new().name("art-fetch".into()).spawn(move || {
        let mut body = Vec::new();
        let read = stdout.take(HTTPS_ART_BYTES as u64 + 1).read_to_end(&mut body);
        let _ = sent.send(read.map(|_| body));
    });
    let body = match reader {
        Ok(_) => match received.recv_timeout(HTTPS_ART_TIMEOUT + Duration::from_secs(1)) {
            Ok(Ok(body)) if body.len() <= HTTPS_ART_BYTES => Ok(body),
            Ok(Ok(_)) => Err("too large"),
            Ok(Err(_)) => Err("read failed"),
            Err(_) => Err("timed out"),
        },
        Err(_) => Err("can't read"),
    };
    if body.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| "curl failed")?;
    let body = body?;
    if !status.success() {
        return Err(if status.code() == Some(63) { "too large" } else { "fetch failed" });
    }
    Ok(body)
}

type Fetch = fn(&str) -> Result<Vec<u8>, &'static str>;

/// What a URL's artwork came to, kept so polls don't load it again. The
/// large picture's bytes are in [`FullArt`].
#[derive(Clone)]
enum Cached {
    Loaded { small: Option<(String, Vec<u8>)>, full: Option<String> },
    Failed(Instant),
}

/// A player's artwork for one state: the small picture and the large one's key.
#[derive(Default)]
pub(super) struct Resolved {
    pub(super) small: Option<(String, Vec<u8>)>,
    pub(super) full: Option<String>,
}

/// Caches resolved artwork by URL so repeated polls do not load it again.
pub(super) struct ArtCache {
    by_url: HashMap<String, Cached>,
    /// URLs in the last state, and in the one being made.
    shown: HashSet<String>,
    showing: HashSet<String>,
    full: &'static Mutex<FullArt>,
    fetch: Fetch,
}

impl ArtCache {
    pub(super) fn new(full: &'static Mutex<FullArt>, fetch: Fetch) -> ArtCache {
        ArtCache { by_url: HashMap::new(), shown: HashSet::new(), showing: HashSet::new(), full, fetch }
    }

    pub(super) fn resolve(&mut self, art_url: Option<&str>, now: Instant) -> Resolved {
        let Some(url) = art_url.map(str::trim).filter(|url| !url.is_empty()) else {
            return Resolved::default();
        };
        self.showing.insert(url.to_owned());
        match self.by_url.get(url) {
            Some(Cached::Failed(at)) if now.saturating_duration_since(*at) < ART_RETRY => {
                return Resolved::default();
            }
            Some(Cached::Loaded { small, full }) => {
                let held = full.as_ref().is_some_and(|key| lock(self.full).touch(key));
                // A large picture that went while its player was showing stays
                // gone (more players than pictures kept); one that comes back
                // is loaded again.
                if held || full.is_none() || self.shown.contains(url) {
                    return Resolved { small: small.clone(), full: full.clone().filter(|_| held) };
                }
            }
            _ => {}
        }
        if self.by_url.len() >= MAX_ART_URLS {
            self.by_url.retain(|url, _| self.shown.contains(url));
            if self.by_url.len() >= MAX_ART_URLS {
                self.by_url.clear();
            }
        }
        let cached = match self.load(url) {
            Some(pictures) if !pictures.is_empty() => {
                let full = pictures.full.map(|art| {
                    lock(self.full).insert(art.key.clone(), art.bytes, art.kind);
                    art.key
                });
                Cached::Loaded { small: pictures.small.map(|art| (art.key, art.bytes)), full }
            }
            _ => Cached::Failed(now),
        };
        self.by_url.insert(url.to_owned(), cached.clone());
        match cached {
            Cached::Loaded { small, full } => Resolved { small, full },
            Cached::Failed(_) => Resolved::default(),
        }
    }

    fn load(&self, url: &str) -> Option<Pictures> {
        if let Some(path) = resolve_art_file_url(url) {
            return Some(Pictures::from_file(&read_art_file(&path)?));
        }
        let bytes = (self.fetch)(https_art_url(url)?)
            .inspect_err(|error| tracing::debug!(error, "can't load a player's artwork"))
            .ok()?;
        Some(Pictures::from_network(&bytes))
    }

    /// Ends a state: its URLs are the ones shown.
    pub(super) fn end_state(&mut self) {
        self.shown = std::mem::take(&mut self.showing);
    }
}

/// The large pictures phones may fetch, the most recently shown last.
pub(super) struct FullArt {
    pub(super) pictures: VecDeque<(String, Arc<Vec<u8>>, ArtFormat)>,
}

impl FullArt {
    pub(super) const fn new() -> FullArt {
        FullArt { pictures: VecDeque::new() }
    }

    fn insert(&mut self, key: String, bytes: Vec<u8>, kind: ArtFormat) {
        self.pictures.retain(|(held, _, _)| *held != key);
        self.pictures.push_back((key, Arc::new(bytes), kind));
        while self.pictures.len() > KEPT_FULL_ART {
            self.pictures.pop_front();
        }
    }

    /// Whether `key` is held; it's now the most recently shown.
    fn touch(&mut self, key: &str) -> bool {
        let Some(at) = self.pictures.iter().position(|(held, _, _)| held == key) else { return false };
        if let Some(picture) = self.pictures.remove(at) {
            self.pictures.push_back(picture);
        }
        true
    }

    pub(super) fn get(&self, key: &str) -> Option<(Arc<Vec<u8>>, ArtFormat)> {
        self.pictures
            .iter()
            .find(|(held, _, _)| held == key)
            .map(|(_, bytes, kind)| (Arc::clone(bytes), *kind))
    }
}

/// The large picture a player's `art_full` names, for a phone's `media.art`
/// (through `media::local_art`).
pub fn full_art(key: &str) -> Option<(Vec<u8>, ArtFormat)> {
    let (bytes, kind) = lock(&FULL_ART).get(key)?;
    Some((bytes.to_vec(), kind))
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) =
                ((bytes[i + 1] as char).to_digit(16), (bytes[i + 2] as char).to_digit(16))
        {
            out.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Resolves a `file://` MPRIS `artUrl` (with percent-encoding) to a local filesystem path.
pub(crate) fn resolve_art_file_url(art_url: &str) -> Option<PathBuf> {
    let trimmed = art_url.trim().trim_matches('\'').trim_matches('"').trim();
    let rest = trimmed.strip_prefix("file://")?;
    let decoded = percent_decode(rest);
    if decoded.trim().is_empty() { None } else { Some(PathBuf::from(decoded)) }
}
