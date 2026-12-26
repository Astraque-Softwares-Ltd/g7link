// SPDX-License-Identifier: GPL-3.0-or-later
//! The part of `libpipewire-0.3` that's used here, found when it's needed. The
//! library keeps these names and layouts stable, and is there wherever the
//! desktop can share a screen.

use std::{
    ffi::{CStr, c_char, c_int, c_void},
    ptr,
    sync::OnceLock,
};

/// Things of the library that are only passed around.
pub(super) enum ThreadLoop {}
pub(super) enum Loop {}
pub(super) enum Context {}
pub(super) enum Core {}
pub(super) enum Stream {}
pub(super) enum Properties {}

#[repr(C)]
pub(super) struct PwBuffer {
    pub(super) buffer: *mut SpaBuffer,
    pub(super) user_data: *mut c_void,
    pub(super) size: u64,
}

#[repr(C)]
pub(super) struct SpaBuffer {
    pub(super) n_metas: u32,
    pub(super) n_datas: u32,
    pub(super) metas: *mut SpaMeta,
    pub(super) datas: *mut SpaData,
}

#[repr(C)]
pub(super) struct SpaMeta {
    pub(super) kind: u32,
    pub(super) size: u32,
    pub(super) data: *mut c_void,
}

#[repr(C)]
pub(super) struct SpaData {
    pub(super) kind: u32,
    pub(super) flags: u32,
    pub(super) fd: i64,
    pub(super) mapoffset: u32,
    pub(super) maxsize: u32,
    pub(super) data: *mut c_void,
    pub(super) chunk: *mut SpaChunk,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SpaChunk {
    pub(super) offset: u32,
    pub(super) size: u32,
    pub(super) stride: i32,
    pub(super) flags: i32,
}

/// `spa_chunk.flags`: nothing useful is in it.
pub(super) const CHUNK_CORRUPTED: i32 = 1;

pub(super) const META_HEADER: u32 = 1;
pub(super) const META_CROP: u32 = 2;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct MetaHeader {
    pub(super) flags: u32,
    pub(super) offset: u32,
    pub(super) pts: i64,
    pub(super) dts_offset: i64,
    pub(super) seq: u64,
}

/// `spa_meta_header.flags`: the picture isn't whole.
pub(super) const HEADER_CORRUPTED: u32 = 2;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(super) struct MetaRegion {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// Kinds of memory, as bits: ours, and shared with whoever fills it.
pub(super) const MEMORY: i32 = (1 << 1) | (1 << MEM_FD);
/// The memory is a file's.
pub(super) const MEM_FD: u32 = 2;

/// `spa_hook`: the library links it into its list of listeners.
#[repr(C)]
pub(super) struct Hook([*mut c_void; 6]);

impl Hook {
    pub(super) const EMPTY: Self = Self([ptr::null_mut(); 6]);
}

pub(super) const STATE_ERROR: c_int = -1;
pub(super) const STATE_UNCONNECTED: c_int = 0;

type Unused = Option<unsafe extern "C" fn()>;

#[repr(C)]
pub(super) struct StreamEvents {
    pub(super) version: u32,
    pub(super) destroy: Unused,
    pub(super) state_changed: Option<unsafe extern "C" fn(*mut c_void, c_int, c_int, *const c_char)>,
    pub(super) control_info: Unused,
    pub(super) io_changed: Unused,
    pub(super) param_changed: Option<unsafe extern "C" fn(*mut c_void, u32, *const c_void)>,
    pub(super) add_buffer: Unused,
    pub(super) remove_buffer: Option<unsafe extern "C" fn(*mut c_void, *mut PwBuffer)>,
    pub(super) process: Option<unsafe extern "C" fn(*mut c_void)>,
    pub(super) drained: Unused,
    pub(super) command: Unused,
    pub(super) trigger_done: Unused,
}

pub(super) const DIRECTION_INPUT: c_int = 0;
/// `PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS`
pub(super) const CONNECT_FLAGS: c_int = (1 << 0) | (1 << 2);

macro_rules! library {
    ($($name:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        pub(super) struct Api { $(pub(super) $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* }

        impl Api {
            fn find() -> Option<Self> {
                // SAFETY: opening a library by name and looking its symbols
                // up; each has the type PipeWire's headers give it.
                unsafe {
                    let library = libc::dlopen(c"libpipewire-0.3.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
                    if library.is_null() {
                        return None;
                    }
                    Some(Self { $($name: symbol(library, $symbol)?,)* })
                }
            }
        }
    };
}

/// # Safety
/// `T` must be a pointer to a function of the type `name` has.
unsafe fn symbol<T: Copy>(library: *mut c_void, name: &CStr) -> Option<T> {
    const { assert!(size_of::<T>() == size_of::<*mut c_void>()) };
    // SAFETY: the library stays open, and `T` is as large as a pointer.
    unsafe {
        let found = libc::dlsym(library, name.as_ptr());
        (!found.is_null()).then(|| std::mem::transmute_copy(&found))
    }
}

library! {
    init = c"pw_init": fn(*mut c_int, *mut *mut *mut c_char);
    thread_loop_new = c"pw_thread_loop_new": fn(*const c_char, *const c_void) -> *mut ThreadLoop;
    thread_loop_get_loop = c"pw_thread_loop_get_loop": fn(*mut ThreadLoop) -> *mut Loop;
    thread_loop_start = c"pw_thread_loop_start": fn(*mut ThreadLoop) -> c_int;
    thread_loop_stop = c"pw_thread_loop_stop": fn(*mut ThreadLoop);
    thread_loop_lock = c"pw_thread_loop_lock": fn(*mut ThreadLoop);
    thread_loop_unlock = c"pw_thread_loop_unlock": fn(*mut ThreadLoop);
    thread_loop_destroy = c"pw_thread_loop_destroy": fn(*mut ThreadLoop);
    context_new = c"pw_context_new": fn(*mut Loop, *mut Properties, usize) -> *mut Context;
    context_connect_fd = c"pw_context_connect_fd": fn(*mut Context, c_int, *mut Properties, usize) -> *mut Core;
    context_destroy = c"pw_context_destroy": fn(*mut Context);
    core_disconnect = c"pw_core_disconnect": fn(*mut Core) -> c_int;
    properties_new_string = c"pw_properties_new_string": fn(*const c_char) -> *mut Properties;
    stream_new = c"pw_stream_new": fn(*mut Core, *const c_char, *mut Properties) -> *mut Stream;
    stream_add_listener = c"pw_stream_add_listener": fn(*mut Stream, *mut Hook, *const StreamEvents, *mut c_void);
    stream_connect = c"pw_stream_connect": fn(*mut Stream, c_int, u32, c_int, *mut *const c_void, u32) -> c_int;
    stream_update_params = c"pw_stream_update_params": fn(*mut Stream, *mut *const c_void, u32) -> c_int;
    stream_dequeue_buffer = c"pw_stream_dequeue_buffer": fn(*mut Stream) -> *mut PwBuffer;
    stream_queue_buffer = c"pw_stream_queue_buffer": fn(*mut Stream, *mut PwBuffer) -> c_int;
    stream_destroy = c"pw_stream_destroy": fn(*mut Stream);
}

pub(super) fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        let api = Api::find()?;
        // SAFETY: no arguments to look at; it's made ready once and stays so.
        unsafe { (api.init)(ptr::null_mut(), ptr::null_mut()) };
        Some(api)
    })
    .as_ref()
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::*;

    /// What a 64-bit PipeWire has.
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn the_layouts_are_pipewires() {
        assert_eq!((size_of::<SpaBuffer>(), offset_of!(SpaBuffer, datas)), (24, 16));
        assert_eq!((size_of::<SpaMeta>(), offset_of!(SpaMeta, data)), (16, 8));
        assert_eq!(
            (size_of::<SpaData>(), offset_of!(SpaData, data), offset_of!(SpaData, chunk)),
            (40, 24, 32)
        );
        assert_eq!((size_of::<SpaChunk>(), size_of::<MetaHeader>(), size_of::<MetaRegion>()), (16, 32, 16));
        assert_eq!((size_of::<Hook>(), size_of::<StreamEvents>()), (48, 96));
        assert_eq!((offset_of!(StreamEvents, param_changed), offset_of!(StreamEvents, process)), (40, 64));
    }
}
