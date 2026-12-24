// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared-memory frame transport between the app and the virtual camera
//! output, plus placeholder frame rendering and RGB32/NV12 conversion.

use std::sync::{
    Mutex,
    atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering},
};

mod frames;
mod placeholder;
#[cfg(test)]
mod tests;

use frames::scale_or_mirror_bgrx;
pub use frames::{bgrx_to_nv12, fit_bgrx_aspect, fit_nv12_aspect};
pub use placeholder::render_placeholder_bgrx;

/// The mapping the camera output and the app share.
pub const DEFAULT_MAPPING_NAME: &str = "vcam_frame_v2";
/// A second mapping, used when the default one can't be created.
pub const LOCAL_MAPPING_NAME: &str = "vcam_frame_local_v2";
pub const MAX_WIDTH: u32 = 3840;
pub const MAX_HEIGHT: u32 = 2160;
pub const MAX_FRAME_BYTES: usize = (MAX_WIDTH as usize) * (MAX_HEIGHT as usize) * 4;
pub const HEADER_BYTES: usize = std::mem::size_of::<SharedHeader>();
pub const TOTAL_MAPPING_BYTES: usize = HEADER_BYTES + MAX_FRAME_BYTES;

const MAGIC: u32 = 0x4E4C_5643; // "NLVC"
const VERSION: u32 = 1;

#[repr(C, align(64))]
#[derive(Debug)]
pub struct SharedHeader {
    pub magic: AtomicU32,
    pub version: AtomicU32,
    /// Even when consistent, odd while a writer is updating the buffer.
    pub seq: AtomicU64,
    /// `1` while a live camera stream is active, `0` when idle.
    pub active: AtomicU32,
    pub width: AtomicU32,
    pub height: AtomicU32,
    pub stride: AtomicU32,
    pub _pad: AtomicU32,
    pub timestamp_us: AtomicU64,
    pub phone_name: [AtomicU8; 24],
}

/// Reader-local storage; never part of the shared-memory layout.
struct CachedLiveFrame {
    width: u32,
    height: u32,
    timestamp_us: u64,
    bgrx: Vec<u8>,
}

/// Shared-memory mapping file descriptor and mapped view on Unix (`/dev/shm`).
pub struct SharedFrameMapping {
    fd: std::os::fd::OwnedFd,
    view: *mut std::ffi::c_void,
    last_read: Mutex<Option<CachedLiveFrame>>,
}

#[allow(unsafe_code)]
// SAFETY: the underlying OS file mapping handle and mapped view address are
// process-wide and synchronized via atomic operations in `SharedHeader`.
unsafe impl Send for SharedFrameMapping {}
#[allow(unsafe_code)]
unsafe impl Sync for SharedFrameMapping {}

impl std::fmt::Debug for SharedFrameMapping {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedFrameMapping").field("view", &self.view).finish()
    }
}

#[allow(unsafe_code)]
fn unix_shm_path(name: &str) -> std::path::PathBuf {
    use std::os::unix::fs::MetadataExt;
    let sanitized: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    // SAFETY: `geteuid` has no preconditions and is always safe to call on POSIX.
    let uid = unsafe { libc::geteuid() };
    let file_name = format!("g7link_shm_{uid}_{sanitized}");
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from)
        && let Ok(meta) = std::fs::symlink_metadata(&runtime_dir)
        && meta.is_dir()
        && meta.uid() == uid
        && (meta.mode() & 0o077) == 0
    {
        return runtime_dir.join(file_name);
    }
    let base = if std::path::Path::new("/dev/shm").is_dir() {
        std::path::PathBuf::from("/dev/shm")
    } else {
        std::env::temp_dir()
    };
    base.join(file_name)
}

impl SharedFrameMapping {
    /// Opens or creates the shared-memory frame mapping with `name` in
    /// `$XDG_RUNTIME_DIR` or `/dev/shm` with `0600` owner-only permissions.
    #[allow(unsafe_code)]
    pub fn open_or_create(name: &str) -> std::io::Result<Self> {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
        let path = unix_shm_path(name);
        // SAFETY: `geteuid` has no preconditions.
        let uid = unsafe { libc::geteuid() };
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.uid() != uid {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "shared frame mapping is not a regular file owned by current user",
            ));
        }
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        file.set_len(TOTAL_MAPPING_BYTES as u64)?;
        Self::map(std::os::fd::OwnedFd::from(file))
    }

    /// For the camera's media source: the global mapping, or the caller's
    /// session's when it may not create global objects (in-process tests).
    pub fn for_camera(name: &str) -> std::io::Result<Self> {
        if name == DEFAULT_MAPPING_NAME {
            Self::open_or_create(DEFAULT_MAPPING_NAME).or_else(|_| Self::open_or_create(LOCAL_MAPPING_NAME))
        } else {
            Self::open_or_create(name)
        }
    }

    /// Opens an existing mapping without creating it.
    #[allow(unsafe_code)]
    pub fn open_existing(name: &str) -> std::io::Result<Self> {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        let path = unix_shm_path(name);
        // SAFETY: `geteuid` has no preconditions.
        let uid = unsafe { libc::geteuid() };
        let file =
            std::fs::OpenOptions::new().read(true).write(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.uid() != uid {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "shared frame mapping is not a regular file owned by current user",
            ));
        }
        let len = meta.len();
        if (len as usize) < TOTAL_MAPPING_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "shared frame mapping smaller than expected",
            ));
        }
        Self::map(std::os::fd::OwnedFd::from(file))
    }

    #[allow(unsafe_code)]
    fn map(fd: std::os::fd::OwnedFd) -> std::io::Result<Self> {
        use std::os::fd::AsRawFd;
        // SAFETY: `mmap` maps `TOTAL_MAPPING_BYTES` from a valid open file descriptor.
        unsafe {
            let view = libc::mmap(
                std::ptr::null_mut(),
                TOTAL_MAPPING_BYTES,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            );
            if view == libc::MAP_FAILED || view.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let mapping = Self { fd, view, last_read: Mutex::new(None) };
            mapping.ensure_initialized();
            Ok(mapping)
        }
    }

    #[allow(unsafe_code)]
    fn header(&self) -> &SharedHeader {
        // SAFETY: `self.view` points to a valid page-aligned mapping of `TOTAL_MAPPING_BYTES`.
        unsafe { &*(self.view as *const SharedHeader) }
    }

    #[allow(unsafe_code)]
    fn payload_ptr(&self) -> *mut u8 {
        // SAFETY: `HEADER_BYTES` is within `TOTAL_MAPPING_BYTES`.
        unsafe { (self.view as *mut u8).add(HEADER_BYTES) }
    }
}

impl SharedFrameMapping {
    fn ensure_initialized(&self) {
        let h = self.header();
        if h.magic.load(Ordering::Acquire) != MAGIC {
            h.version.store(VERSION, Ordering::Relaxed);
            h.magic.store(MAGIC, Ordering::Release);
        }
    }

    fn store_phone_name(&self, name: &str) {
        let h = self.header();
        let bytes = name.as_bytes();
        let mut len = bytes.len().min(h.phone_name.len());
        while len > 0 && !name.is_char_boundary(len) {
            len -= 1;
        }
        for (i, slot) in h.phone_name.iter().enumerate() {
            let b = if i < len { bytes[i] } else { 0 };
            slot.store(b, Ordering::Relaxed);
        }
    }

    pub fn load_phone_name(&self) -> String {
        let h = self.header();
        let mut bytes = Vec::with_capacity(h.phone_name.len());
        for slot in &h.phone_name {
            let b = slot.load(Ordering::Relaxed);
            if b == 0 {
                break;
            }
            bytes.push(b);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Marks the webcam stream as idle (placeholder shown) and updates the
    /// phone name displayed on the placeholder card.
    pub fn set_idle(&self, phone_name: &str) {
        let h = self.header();
        let seq = h.seq.load(Ordering::Relaxed);
        let odd = if seq & 1 == 0 { seq.wrapping_add(1) } else { seq };
        h.seq.store(odd, Ordering::Release);
        self.store_phone_name(phone_name);
        h.active.store(0, Ordering::Release);
        h.seq.store(odd.wrapping_add(1), Ordering::Release);
    }

    /// Writes a decoded top-down BGRX frame into the shared mapping.
    /// If `width > MAX_WIDTH` or `height > MAX_HEIGHT`, scales down to fit
    /// `3840x2160`. Optionally mirrors horizontally when `mirror` is true.
    #[allow(unsafe_code)]
    pub fn write_frame(
        &self,
        phone_name: &str,
        width: u32,
        height: u32,
        timestamp_us: u64,
        bgrx: &[u8],
        mirror: bool,
    ) {
        if width == 0 || height == 0 || bgrx.len() < (width as usize) * (height as usize) * 4 {
            return;
        }
        let dst_w = width.min(MAX_WIDTH);
        let dst_h = height.min(MAX_HEIGHT);
        let dst_stride = dst_w * 4;
        let dst_len = (dst_stride as usize) * (dst_h as usize);

        let h = self.header();
        let seq = h.seq.load(Ordering::Relaxed);
        let odd = if seq & 1 == 0 { seq.wrapping_add(1) } else { seq };
        h.seq.store(odd, Ordering::Release);
        std::sync::atomic::fence(Ordering::AcqRel);

        self.store_phone_name(phone_name);
        h.width.store(dst_w, Ordering::Relaxed);
        h.height.store(dst_h, Ordering::Relaxed);
        h.stride.store(dst_stride, Ordering::Relaxed);
        h.timestamp_us.store(timestamp_us, Ordering::Relaxed);

        // SAFETY: writer holds the seqlock (`seq` is odd) and writes at most
        // `MAX_FRAME_BYTES` into the payload region.
        let dst = unsafe { std::slice::from_raw_parts_mut(self.payload_ptr(), dst_len) };
        if dst_w == width && dst_h == height && !mirror {
            dst.copy_from_slice(&bgrx[..dst_len]);
        } else {
            scale_or_mirror_bgrx(bgrx, width, height, dst, dst_w, dst_h, mirror);
        }

        h.active.store(1, Ordering::Release);
        h.seq.store(odd.wrapping_add(1), Ordering::Release);
    }

    /// The live frame's timestamp, read from the header alone without touching
    /// its pixels, so a reader can tell a frame it already has before copying
    /// it; `None` while idle or while the writer is busy.
    pub fn live_timestamp(&self) -> Option<u64> {
        let h = self.header();
        if h.magic.load(Ordering::Acquire) != MAGIC {
            return None;
        }
        let seq1 = h.seq.load(Ordering::Acquire);
        if seq1 == 0 || (seq1 & 1) != 0 || h.active.load(Ordering::Acquire) != 1 {
            return None;
        }
        let ts = h.timestamp_us.load(Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Acquire);
        (h.seq.load(Ordering::Acquire) == seq1).then_some(ts)
    }

    /// Reads the latest frame into `out_bgrx` (`out_width * out_height * 4` bytes).
    /// Returns `(true, timestamp_us)` when a live frame was read, or
    /// `(false, 0)` when idle (in which case `out_bgrx` is filled with the
    /// placeholder frame). While the writer is busy, repeats the last complete
    /// live frame at the same output dimensions instead of flashing the idle card.
    #[allow(unsafe_code)]
    pub fn read_bgrx(&self, out_width: u32, out_height: u32, out_bgrx: &mut [u8]) -> (bool, u64) {
        let needed = (out_width as usize) * (out_height as usize) * 4;
        if out_bgrx.len() < needed || out_width == 0 || out_height == 0 {
            return (false, 0);
        }
        let mut last_read = self.last_read.lock().unwrap_or_else(|e| e.into_inner());
        let h = self.header();
        if h.magic.load(Ordering::Acquire) == MAGIC {
            let mut contended = false;
            for _ in 0..3 {
                let seq1 = h.seq.load(Ordering::Acquire);
                if seq1 == 0 || (seq1 & 1) != 0 {
                    contended = true;
                    std::hint::spin_loop();
                    continue;
                }
                if h.active.load(Ordering::Acquire) != 1 {
                    break;
                }
                let src_w = h.width.load(Ordering::Relaxed);
                let src_h = h.height.load(Ordering::Relaxed);
                let ts = h.timestamp_us.load(Ordering::Relaxed);
                let src_len = (src_w as usize).saturating_mul(src_h as usize).saturating_mul(4);
                if src_w > 0 && src_h > 0 && src_len <= MAX_FRAME_BYTES {
                    // SAFETY: `src_len <= MAX_FRAME_BYTES`; seqlock verifies consistency.
                    let src = unsafe { std::slice::from_raw_parts(self.payload_ptr(), src_len) };
                    if src_w == out_width && src_h == out_height {
                        out_bgrx[..needed].copy_from_slice(src);
                    } else {
                        fit_bgrx_aspect(src, src_w, src_h, &mut out_bgrx[..needed], out_width, out_height);
                    }
                    std::sync::atomic::fence(Ordering::Acquire);
                    let seq2 = h.seq.load(Ordering::Acquire);
                    if seq1 == seq2 {
                        let cached = last_read.get_or_insert_with(|| CachedLiveFrame {
                            width: out_width,
                            height: out_height,
                            timestamp_us: ts,
                            bgrx: Vec::new(),
                        });
                        cached.width = out_width;
                        cached.height = out_height;
                        cached.timestamp_us = ts;
                        cached.bgrx.resize(needed, 0);
                        cached.bgrx.copy_from_slice(&out_bgrx[..needed]);
                        return (true, ts);
                    }
                    contended = true;
                }
            }
            if contended
                && h.active.load(Ordering::Acquire) == 1
                && let Some(cached) = last_read.as_ref()
                && cached.width == out_width
                && cached.height == out_height
            {
                out_bgrx[..needed].copy_from_slice(&cached.bgrx);
                return (true, cached.timestamp_us);
            }
        }
        *last_read = None;
        let phone = self.load_phone_name();
        render_placeholder_bgrx(&mut out_bgrx[..needed], out_width, out_height, &phone);
        (false, 0)
    }
}

impl Drop for SharedFrameMapping {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: paired with `libc::mmap(TOTAL_MAPPING_BYTES)`. `self.fd` is closed by `OwnedFd::drop`.
        unsafe {
            let _ = libc::munmap(self.view, TOTAL_MAPPING_BYTES);
            let _ = &self.fd;
        }
    }
}
