// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's FUSE messages: their numbers, their layouts, and reading and packing them.

pub(super) const FUSE_KERNEL_VERSION: u32 = 7;
pub(super) const FUSE_KERNEL_MINOR_VERSION: u32 = 27;
pub(super) const FUSE_ROOT_ID: u64 = 1;

pub(super) const FUSE_ASYNC_READ: u32 = 1 << 0;
pub(super) const FUSE_ATOMIC_O_TRUNC: u32 = 1 << 3;
pub(super) const FUSE_BIG_WRITES: u32 = 1 << 5;

pub(super) const FATTR_SIZE: u32 = 1 << 3;

pub(super) const FUSE_LOOKUP: u32 = 1;
pub(super) const FUSE_FORGET: u32 = 2;
pub(super) const FUSE_GETATTR: u32 = 3;
pub(super) const FUSE_SETATTR: u32 = 4;
pub(super) const FUSE_MKNOD: u32 = 8;
pub(super) const FUSE_MKDIR: u32 = 9;
pub(super) const FUSE_UNLINK: u32 = 10;
pub(super) const FUSE_RMDIR: u32 = 11;
pub(super) const FUSE_RENAME: u32 = 12;
pub(super) const FUSE_OPEN: u32 = 14;
pub(super) const FUSE_READ: u32 = 15;
pub(super) const FUSE_WRITE: u32 = 16;
pub(super) const FUSE_STATFS: u32 = 17;
pub(super) const FUSE_RELEASE: u32 = 18;
pub(super) const FUSE_FSYNC: u32 = 20;
pub(super) const FUSE_FLUSH: u32 = 25;
pub(super) const FUSE_INIT: u32 = 26;
pub(super) const FUSE_OPENDIR: u32 = 27;
pub(super) const FUSE_READDIR: u32 = 28;
pub(super) const FUSE_RELEASEDIR: u32 = 29;
pub(super) const FUSE_FSYNCDIR: u32 = 30;
pub(super) const FUSE_ACCESS: u32 = 34;
pub(super) const FUSE_CREATE: u32 = 35;
pub(super) const FUSE_DESTROY: u32 = 38;
pub(super) const FUSE_BATCH_FORGET: u32 = 42;
pub(super) const FUSE_RENAME2: u32 = 45;

pub(super) const DT_DIR: u32 = 4;
pub(super) const DT_REG: u32 = 8;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FuseInHeader {
    pub len: u32,
    pub opcode: u32,
    pub unique: u64,
    pub nodeid: u64,
    pub uid: u32,
    pub gid: u32,
    pub pid: u32,
    pub padding: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct FuseOutHeader {
    pub len: u32,
    pub error: i32,
    pub unique: u64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct FuseAttr {
    pub ino: u64,
    pub size: u64,
    pub blocks: u64,
    pub atime: u64,
    pub mtime: u64,
    pub ctime: u64,
    pub atimensec: u32,
    pub mtimensec: u32,
    pub ctimensec: u32,
    pub mode: u32,
    pub nlink: u32,
    pub uid: u32,
    pub gid: u32,
    pub rdev: u32,
    pub blksize: u32,
    pub padding: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct FuseEntryOut {
    pub nodeid: u64,
    pub generation: u64,
    pub entry_valid: u64,
    pub attr_valid: u64,
    pub entry_valid_nsec: u32,
    pub attr_valid_nsec: u32,
    pub attr: FuseAttr,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct FuseAttrOut {
    pub attr_valid: u64,
    pub attr_valid_nsec: u32,
    pub dummy: u32,
    pub attr: FuseAttr,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseInitIn {
    major: u32,
    pub(super) minor: u32,
    pub(super) max_readahead: u32,
    pub(super) flags: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseInitOut {
    pub(super) major: u32,
    pub(super) minor: u32,
    pub(super) max_readahead: u32,
    pub(super) flags: u32,
    pub(super) max_background: u16,
    pub(super) congestion_threshold: u16,
    pub(super) max_write: u32,
    pub(super) time_gran: u32,
    pub(super) unused: [u32; 9],
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseOpenIn {
    pub(super) flags: u32,
    unused: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct FuseOpenOut {
    pub(super) fh: u64,
    pub(super) open_flags: u32,
    pub(super) padding: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseReadIn {
    pub(super) fh: u64,
    pub(super) offset: u64,
    pub(super) size: u32,
    read_flags: u32,
    lock_owner: u64,
    flags: u32,
    padding: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseWriteIn {
    pub(super) fh: u64,
    pub(super) offset: u64,
    pub(super) size: u32,
    write_flags: u32,
    lock_owner: u64,
    flags: u32,
    padding: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseWriteOut {
    pub(super) size: u32,
    pub(super) padding: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseCreateIn {
    flags: u32,
    mode: u32,
    umask: u32,
    padding: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseMknodIn {
    mode: u32,
    rdev: u32,
    umask: u32,
    padding: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseMkdirIn {
    mode: u32,
    umask: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseRenameIn {
    pub(super) newdir: u64,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseRename2In {
    pub(super) newdir: u64,
    flags: u32,
    padding: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseSetAttrIn {
    pub(super) valid: u32,
    padding: u32,
    fh: u64,
    pub(super) size: u64,
    lock_owner: u64,
    atime: u64,
    mtime: u64,
    ctime: u64,
    atimensec: u32,
    mtimensec: u32,
    ctimensec: u32,
    mode: u32,
    unused4: u32,
    uid: u32,
    gid: u32,
    unused5: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseReleaseIn {
    pub(super) fh: u64,
    flags: u32,
    release_flags: u32,
    lock_owner: u64,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseFlushIn {
    pub(super) fh: u64,
    unused: u32,
    padding: u32,
    lock_owner: u64,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseFsyncIn {
    pub(super) fh: u64,
    fsync_flags: u32,
    padding: u32,
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct FuseKStatfs {
    pub(super) blocks: u64,
    pub(super) bfree: u64,
    pub(super) bavail: u64,
    pub(super) files: u64,
    pub(super) ffree: u64,
    pub(super) bsize: u32,
    pub(super) namelen: u32,
    pub(super) frsize: u32,
    pub(super) padding: u32,
    pub(super) spare: [u32; 6],
}

#[repr(C)]
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
struct FuseDirentHeader {
    ino: u64,
    off: u64,
    namelen: u32,
    typ: u32,
}

pub(super) fn as_bytes<T: Copy>(val: &T) -> &[u8] {
    // SAFETY: `T` is a plain `#[repr(C)]` Copy struct with no uninitialized padding read hazard here.
    unsafe { std::slice::from_raw_parts((val as *const T).cast::<u8>(), std::mem::size_of::<T>()) }
}

pub(super) fn read_struct<T: Copy>(bytes: &[u8]) -> Option<T> {
    if bytes.len() < std::mem::size_of::<T>() {
        return None;
    }
    // SAFETY: `bytes` has at least `size_of::<T>()` bytes and `read_unaligned` handles arbitrary alignment.
    Some(unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

pub(super) fn parse_cstr(bytes: &[u8]) -> Option<&str> {
    let nul_pos = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let s = std::str::from_utf8(&bytes[..nul_pos]).ok()?;
    if s.is_empty() || s == "." || s == ".." || s.contains('/') || s.contains('\\') {
        return None;
    }
    Some(s)
}

pub(super) fn parse_two_cstrs(bytes: &[u8]) -> Option<(&str, &str)> {
    let first_nul = bytes.iter().position(|&b| b == 0)?;
    let first = parse_cstr(&bytes[..first_nul])?;
    let rest = &bytes[first_nul + 1..];
    let second = parse_cstr(rest)?;
    Some((first, second))
}

/// Packs `(ino, file_type, name)` entries into 8-byte-aligned `fuse_dirent` records,
/// starting from `offset` (0-based entry index) and fitting within `max_bytes`.
pub fn pack_fuse_dirents(entries: &[(u64, u32, String)], offset: u64, max_bytes: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let header_size = std::mem::size_of::<FuseDirentHeader>();

    for (idx, (ino, typ, name)) in entries.iter().enumerate().skip(offset as usize) {
        let name_bytes = name.as_bytes();
        let rec_len = (header_size + name_bytes.len() + 7) & !7;
        if out.len() + rec_len > max_bytes {
            break;
        }
        let hdr = FuseDirentHeader {
            ino: *ino,
            off: (idx + 1) as u64,
            namelen: name_bytes.len() as u32,
            typ: *typ,
        };
        out.extend_from_slice(as_bytes(&hdr));
        out.extend_from_slice(name_bytes);
        let pad = rec_len - (header_size + name_bytes.len());
        if pad > 0 {
            out.resize(out.len() + pad, 0);
        }
    }
    out
}
