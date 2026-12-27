// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads a screen or a window that the desktop portal shares, straight from
//! PipeWire: no other program in between, no copy, and with what comes beside
//! the picture, such as which part of it is the window.
//!
//! PipeWire's own thread only passes buffers along. Whoever calls
//! [`PictureStream::next`] looks at the newest, on a thread of its own.

use std::{
    cell::UnsafeCell,
    ffi::{CStr, c_char, c_int, c_void},
    os::fd::{IntoRawFd, OwnedFd},
    ptr,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::Duration,
};

mod api;
mod pod;

use api::{Api, PwBuffer, SpaBuffer};
use pod::Value;

use super::picture::{Area, Order, Picture};

/// The largest side a picture may have.
const MAX_SIDE: u32 = 16_384;
/// The desktop's time of a picture counts if it's at most this old.
const OLDEST_US: u64 = 1_000_000;

/// The formats a picture may come in: four bytes a pixel, the usual one first.
const FORMATS: [(u32, Order); 8] = [
    (8, Order::Bgrx),
    (7, Order::Rgbx),
    (12, Order::Bgrx),
    (11, Order::Rgbx),
    (9, Order::Xrgb),
    (10, Order::Xbgr),
    (13, Order::Xrgb),
    (14, Order::Xbgr),
];
/// Those of them whose fourth byte says how solid a pixel is.
const WITH_ALPHA: [u32; 4] = [12, 11, 13, 14];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Next {
    /// A picture was looked at.
    Picture,
    Nothing,
    /// The stream ended, and nothing more comes.
    Ended(String),
}

#[derive(Debug, Clone, Copy)]
struct Shape {
    order: Order,
    /// Which byte of a pixel says how solid it is.
    alpha: Option<usize>,
    width: u32,
    height: u32,
}

/// A buffer the stream gave out. It's only touched while `Held` has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Buffer(*mut PwBuffer);

// SAFETY: the buffer belongs to whoever `Held` says has it, on any thread.
unsafe impl Send for Buffer {}

/// Who has which buffer.
#[derive(Debug, Default)]
struct Held {
    shape: Option<Shape>,
    /// The newest one nobody looked at yet, and when it came.
    waiting: Option<(Buffer, Shape, u64)>,
    /// Being looked at: it must not be taken away now.
    reading: Option<Buffer>,
    /// Looked at, and to be given back.
    done: Option<Buffer>,
    ended: Option<String>,
}

/// What PipeWire's thread needs. It stays where it is as long as the stream.
struct Shared {
    api: &'static Api,
    stream: *mut api::Stream,
    /// The library's alone.
    hook: UnsafeCell<api::Hook>,
    held: Mutex<Held>,
    changed: Condvar,
}

// SAFETY: the stream is only called with its loop locked or on its thread, the
// hook is the library's, and the rest is behind the lock.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

/// A buffer is being looked at, until this goes: also when that goes wrong,
/// or PipeWire would wait for it forever.
struct Reading<'a>(&'a Shared);

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        let mut held = self.0.lock();
        held.done = held.reading.take();
        drop(held);
        self.0.changed.notify_all();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn end(&self, why: String) {
        self.lock().ended.get_or_insert(why);
        self.changed.notify_all();
    }
}

/// What was made in the library, to be put away in the reverse order.
struct Made {
    api: &'static Api,
    thread: *mut api::ThreadLoop,
    context: *mut api::Context,
    core: *mut api::Core,
    stream: *mut api::Stream,
}

impl Drop for Made {
    fn drop(&mut self) {
        let api = self.api;
        // SAFETY: stopped, the loop's thread is gone, and this is the only one
        // left. What wasn't made is null.
        unsafe {
            (api.thread_loop_stop)(self.thread);
            if !self.stream.is_null() {
                (api.stream_destroy)(self.stream);
            }
            if !self.core.is_null() {
                (api.core_disconnect)(self.core);
            }
            if !self.context.is_null() {
                (api.context_destroy)(self.context);
            }
            (api.thread_loop_destroy)(self.thread);
        }
    }
}

pub(crate) struct PictureStream {
    /// Goes first: until then PipeWire may call with `shared`.
    made: Made,
    shared: Arc<Shared>,
    window: bool,
}

// SAFETY: every call into the library is made with its loop locked or stopped,
// and what the two threads share is behind `Shared::held`.
unsafe impl Send for PictureStream {}

/// Whether PipeWire can be read in this process.
pub(crate) fn available() -> bool {
    api::api().is_some()
}

/// Pods want to begin at a multiple of eight.
struct Pods(Vec<Vec<u64>>);

impl Pods {
    fn new(pods: impl IntoIterator<Item = Vec<u8>>) -> Self {
        let aligned = |pod: Vec<u8>| pod.as_chunks::<8>().0.iter().map(|b| u64::from_ne_bytes(*b)).collect();
        Self(pods.into_iter().map(aligned).collect())
    }

    fn pointers(&self) -> Vec<*const c_void> {
        self.0.iter().map(|pod| pod.as_ptr().cast()).collect()
    }
}

/// What this can read: pictures in plain memory. One more offer without the
/// limit, for desktops that don't know it. A window is best had with what
/// says where it ends.
fn offers(most_fps: u32, window: bool) -> Pods {
    let formats = FORMATS.map(|(id, _)| id);
    let offer = |formats: &[u32], limited: bool| {
        let mut keys = vec![
            (pod::MEDIA_TYPE, Value::Id(2)),
            (pod::MEDIA_SUBTYPE, Value::Id(1)),
            (pod::VIDEO_FORMAT, Value::Ids(formats)),
            (pod::VIDEO_SIZE, Value::Rectangles([(1920, 1080), (1, 1), (MAX_SIDE, MAX_SIDE)])),
            (pod::VIDEO_FRAMERATE, Value::Fractions([(most_fps, 1), (0, 1), (1000, 1)])),
        ];
        if limited {
            let most = Value::Fractions([(most_fps, 1), (1, 1), (most_fps, 1)]);
            keys.push((pod::VIDEO_MAX_FRAMERATE, most));
        }
        pod::object(pod::FORMAT_OBJECT, pod::ENUM_FORMAT, &keys)
    };
    let all = [offer(&formats, true), offer(&formats, false)];
    if window {
        Pods::new([offer(&WITH_ALPHA, true), offer(&WITH_ALPHA, false)].into_iter().chain(all))
    } else {
        Pods::new(all)
    }
}

/// The buffers this wants, once the format is known.
fn wishes() -> Pods {
    let meta = |kind: u32, size: usize| {
        pod::object(pod::META_OBJECT, pod::META, &[(1, Value::Id(kind)), (2, Value::Int(size as i32))])
    };
    Pods::new([
        pod::object(
            pod::BUFFERS_OBJECT,
            pod::BUFFERS,
            &[(1, Value::Ints([4, 2, 8])), (6, Value::Bits(api::MEMORY))],
        ),
        meta(api::META_HEADER, size_of::<api::MetaHeader>()),
        meta(api::META_CROP, size_of::<api::MetaRegion>()),
    ])
}

fn shape(format: &[u8]) -> Option<Shape> {
    let id = pod::id(format, pod::VIDEO_FORMAT)?;
    let (_, order) = FORMATS.into_iter().find(|(known, _)| *known == id)?;
    let (width, height) = pod::rectangle(format, pod::VIDEO_SIZE)?;
    let fits = |side: u32| (1..=MAX_SIDE).contains(&side);
    let alpha = WITH_ALPHA.contains(&id).then(|| 6 - order.places().iter().sum::<usize>());
    (fits(width) && fits(height)).then_some(Shape { order, alpha, width, height })
}

// ---- What PipeWire's thread calls ----

unsafe extern "C" fn state_changed(data: *mut c_void, _: c_int, state: c_int, error: *const c_char) {
    // SAFETY: `data` is the stream's `Shared`, and `error` is text or null.
    let (shared, error) = unsafe {
        let error = (!error.is_null()).then(|| CStr::from_ptr(error).to_string_lossy().into_owned());
        (&*data.cast::<Shared>(), error)
    };
    match state {
        api::STATE_ERROR | api::STATE_UNCONNECTED => {
            shared.end(error.unwrap_or_else(|| "the stream was disconnected".to_owned()));
        }
        _ => {}
    }
}

unsafe extern "C" fn param_changed(data: *mut c_void, id: u32, param: *const c_void) {
    if id != pod::FORMAT || param.is_null() {
        return;
    }
    // SAFETY: `data` is the stream's `Shared`. A pod says how long it is in
    // its first four bytes, and eight bytes come before its contents.
    let (shared, format) = unsafe {
        let length = 8 + param.cast::<u32>().read_unaligned() as usize;
        (&*data.cast::<Shared>(), std::slice::from_raw_parts(param.cast::<u8>(), length))
    };
    let Some(shape) = shape(format) else {
        return shared.end("a format nobody asked for".to_owned());
    };
    shared.lock().shape = Some(shape);
    let wishes = wishes();
    let mut pointers = wishes.pointers();
    // SAFETY: called by the stream on its own thread, with pods that live
    // until it returns.
    unsafe {
        (shared.api.stream_update_params)(shared.stream, pointers.as_mut_ptr(), pointers.len() as u32);
    }
}

unsafe extern "C" fn remove_buffer(data: *mut c_void, buffer: *mut PwBuffer) {
    // SAFETY: `data` is the stream's `Shared`.
    let shared = unsafe { &*data.cast::<Shared>() };
    let gone = Buffer(buffer);
    let mut held = shared.lock();
    held.waiting = held.waiting.filter(|(waiting, ..)| *waiting != gone);
    // Its memory goes when this returns.
    let mut held =
        shared.changed.wait_while(held, |h| h.reading == Some(gone)).unwrap_or_else(|e| e.into_inner());
    held.done = held.done.filter(|done| *done != gone);
}

unsafe extern "C" fn process(data: *mut c_void) {
    // SAFETY: `data` is the stream's `Shared`, and this is the stream's own
    // thread, where buffers may be taken and given back.
    unsafe {
        let shared = &*data.cast::<Shared>();
        let (api, stream) = (shared.api, shared.stream);
        let mut newest: *mut PwBuffer = ptr::null_mut();
        loop {
            let next = (api.stream_dequeue_buffer)(stream);
            if next.is_null() {
                break;
            }
            // Some only say that the pointer moved.
            let (keep, back) = if has_picture(next) { (next, newest) } else { (newest, next) };
            newest = keep;
            if !back.is_null() {
                (api.stream_queue_buffer)(stream, back);
            }
        }
        if newest.is_null() {
            return;
        }
        let late = {
            let mut held = shared.lock();
            let Some(shape) = held.shape else {
                (api.stream_queue_buffer)(stream, newest);
                return;
            };
            held.waiting.replace((Buffer(newest), shape, crate::pc_mirror::monotonic_us()))
        };
        if let Some((Buffer(late), ..)) = late {
            (api.stream_queue_buffer)(stream, late);
        }
        shared.changed.notify_all();
    }
}

/// # Safety
/// `buffer` must have come from the stream, and not have gone back.
unsafe fn has_picture(buffer: *mut PwBuffer) -> bool {
    // SAFETY: PipeWire fills these in for as long as the buffer is out.
    unsafe {
        let buffer = &*(*buffer).buffer;
        if buffer.n_datas == 0 || buffer.datas.is_null() {
            return false;
        }
        let data = &*buffer.datas;
        !data.data.is_null()
            && is_all_there(data)
            && data.chunk.as_ref().is_some_and(|c| c.size > 0 && c.flags & api::CHUNK_CORRUPTED == 0)
            && meta::<api::MetaHeader>(buffer, api::META_HEADER)
                .is_none_or(|h| h.flags & api::HEADER_CORRUPTED == 0)
    }
}

/// Whether the file behind a buffer is as large as the buffer says. Reading
/// past its end would end the app.
fn is_all_there(data: &api::SpaData) -> bool {
    if data.kind != api::MEM_FD {
        return true;
    }
    let Ok(fd) = c_int::try_from(data.fd) else { return false };
    // SAFETY: plain numbers, filled in if it says so.
    let size = unsafe {
        let mut about: libc::stat = std::mem::zeroed();
        (libc::fstat(fd, &raw mut about) == 0).then_some(about.st_size)
    };
    let end = u64::from(data.mapoffset) + u64::from(data.maxsize);
    size.and_then(|size| u64::try_from(size).ok()).is_some_and(|size| end <= size)
}

/// # Safety
/// `T` must be what PipeWire keeps in a `kind` of metadata.
unsafe fn meta<T: Copy>(buffer: &SpaBuffer, kind: u32) -> Option<T> {
    if buffer.metas.is_null() {
        return None;
    }
    // SAFETY: there are `n_metas` of them, each with `size` bytes of data.
    unsafe {
        std::slice::from_raw_parts(buffer.metas, buffer.n_metas as usize)
            .iter()
            .find(|m| m.kind == kind && m.size as usize >= size_of::<T>() && !m.data.is_null())
            .map(|m| m.data.cast::<T>().read_unaligned())
    }
}

/// The part of a `width` x `height` picture that was shared.
fn shown(crop: Option<api::MetaRegion>, width: u32, height: u32) -> Area {
    let whole = Area::whole(width, height);
    let Some(crop) = crop.filter(|c| c.width > 0 && c.height > 0) else { return whole };
    let (x, y) = (crop.x.max(0) as u32, crop.y.max(0) as u32);
    Area { x, y, width: crop.width, height: crop.height }.within(whole).unwrap_or(whole)
}

/// The part of `area` a window is in. Some desktops send it together with its
/// shadow and what's left empty around it.
fn solid(picture: &Picture<'_>, alpha: usize) -> Area {
    let area = picture.shown;
    if !picture.holds(area) {
        return area;
    }
    let (width, height) = (area.width as usize, area.height as usize);
    let is_solid = |x: usize, y: usize| {
        let at = (area.y as usize + y) * picture.stride + (area.x as usize + x) * 4;
        picture.bytes[at + alpha] >= 128
    };
    // How far in it begins, on three lines: one may cross the pointer, or
    // nothing of the window.
    let margin = |across: usize, along: usize, is_solid: &dyn Fn(usize, usize) -> bool| {
        let lines = [1, 2, 3].map(|n| across * n / 4);
        let mut found: Vec<usize> =
            lines.iter().filter_map(|&line| (0..along / 2).find(|&at| is_solid(at, line))).collect();
        found.sort_unstable();
        found.get(found.len() / 2).copied().unwrap_or(0)
    };
    let left = margin(height, width, &|at, line| is_solid(at, line));
    let right = margin(height, width, &|at, line| is_solid(width - 1 - at, line));
    let top = margin(width, height, &|at, line| is_solid(line, at));
    let bottom = margin(width, height, &|at, line| is_solid(line, height - 1 - at));
    area.part(Area {
        x: left as u32,
        y: top as u32,
        width: (width - left - right) as u32,
        height: (height - top - bottom) as u32,
    })
}

/// Where the picture's bytes begin, and how long a row is, if all of it is
/// inside its `maxsize` bytes of memory.
fn placed(chunk: api::SpaChunk, maxsize: u32, shape: Shape) -> Option<(usize, usize)> {
    let row = shape.width as usize * 4;
    let stride = usize::try_from(chunk.stride).ok()?;
    let stride = if stride == 0 { row } else { stride };
    let offset = chunk.offset as usize;
    let end = offset + stride * (shape.height as usize - 1) + row;
    (stride >= row && end <= maxsize as usize).then_some((offset, stride))
}

impl Buffer {
    /// # Safety
    /// Nobody else may use the buffer, or take it away, while the picture is
    /// looked at.
    unsafe fn picture(&self, shape: Shape, came_us: u64) -> Option<Picture<'_>> {
        // SAFETY: checked by `has_picture` when it came, and it's ours now.
        unsafe {
            let buffer = &*(*self.0).buffer;
            let data = &*buffer.datas;
            let (offset, stride) = placed(data.chunk.read(), data.maxsize, shape)?;
            let bytes = std::slice::from_raw_parts(data.data.cast::<u8>(), data.maxsize as usize);
            let drawn = meta::<api::MetaHeader>(buffer, api::META_HEADER).map(|h| h.pts);
            let crop = meta::<api::MetaRegion>(buffer, api::META_CROP);
            Some(Picture {
                bytes: &bytes[offset..],
                stride,
                order: shape.order,
                shown: shown(crop, shape.width, shape.height),
                at_us: drawn_at(drawn, came_us),
            })
        }
    }
}

/// When a picture was drawn, which the desktop may say in nanoseconds.
fn drawn_at(pts: Option<i64>, came_us: u64) -> u64 {
    pts.and_then(|ns| u64::try_from(ns / 1000).ok())
        .filter(|us| (came_us.saturating_sub(OLDEST_US)..=came_us).contains(us))
        .unwrap_or(came_us)
}

static EVENTS: api::StreamEvents = api::StreamEvents {
    version: 2,
    destroy: None,
    state_changed: Some(state_changed),
    control_info: None,
    io_changed: None,
    param_changed: Some(param_changed),
    add_buffer: None,
    remove_buffer: Some(remove_buffer),
    process: Some(process),
    drained: None,
    command: None,
    trigger_done: None,
};

impl PictureStream {
    /// Reads stream `node` through `remote`, a connection the desktop portal
    /// opened, with at most `most_fps` pictures a second. Of a `window` there's
    /// no more to see than the window.
    pub(crate) fn open(remote: OwnedFd, node: u32, most_fps: u32, window: bool) -> Result<Self, String> {
        let api = api::api().ok_or("PipeWire's library isn't there")?;
        let failed = |what: &str| format!("PipeWire: {what}: {}", std::io::Error::last_os_error());
        // SAFETY: the order PipeWire wants: a loop, a context on it, the
        // connection, and the stream. Until the loop runs nothing calls back.
        unsafe {
            let thread = (api.thread_loop_new)(c"g7link-pictures".as_ptr(), ptr::null());
            if thread.is_null() {
                return Err(failed("no loop"));
            }
            let mut made = Made {
                api,
                thread,
                context: ptr::null_mut(),
                core: ptr::null_mut(),
                stream: ptr::null_mut(),
            };
            made.context = (api.context_new)((api.thread_loop_get_loop)(thread), ptr::null_mut(), 0);
            if made.context.is_null() {
                return Err(failed("no context"));
            }
            // The connection is PipeWire's to close from here on.
            made.core = (api.context_connect_fd)(made.context, remote.into_raw_fd(), ptr::null_mut(), 0);
            if made.core.is_null() {
                return Err(failed("no connection"));
            }
            let about = c"media.type=Video media.category=Capture media.role=Screen";
            let about = (api.properties_new_string)(about.as_ptr());
            made.stream = (api.stream_new)(made.core, c"G7 Link screen recorder".as_ptr(), about);
            if made.stream.is_null() {
                return Err(failed("no stream"));
            }
            let shared = Arc::new(Shared {
                api,
                stream: made.stream,
                hook: UnsafeCell::new(api::Hook::EMPTY),
                held: Mutex::default(),
                changed: Condvar::new(),
            });
            let this = Self { made, shared, window };
            let data = Arc::as_ptr(&this.shared).cast_mut().cast();
            (api.stream_add_listener)(this.made.stream, this.shared.hook.get(), &raw const EVENTS, data);
            let offers = offers(most_fps, window);
            let mut pointers = offers.pointers();
            let connected = (api.stream_connect)(
                this.made.stream,
                api::DIRECTION_INPUT,
                node,
                api::CONNECT_FLAGS,
                pointers.as_mut_ptr(),
                pointers.len() as u32,
            );
            if connected < 0 || (api.thread_loop_start)(thread) < 0 {
                return Err(failed("can't connect"));
            }
            Ok(this)
        }
    }

    /// Waits up to `wait` for a picture and lets `see` look at the newest.
    pub(crate) fn next(&mut self, wait: Duration, see: impl FnOnce(Picture<'_>)) -> Next {
        let shared = &*self.shared;
        let (buffer, shape, came_us) = {
            let (mut held, _) = shared
                .changed
                .wait_timeout_while(shared.lock(), wait, |h| h.waiting.is_none() && h.ended.is_none())
                .unwrap_or_else(|e| e.into_inner());
            let Some((buffer, shape, came_us)) = held.waiting.take() else {
                return held.ended.clone().map_or(Next::Nothing, Next::Ended);
            };
            held.reading = Some(buffer);
            (buffer, shape, came_us)
        };
        let seen = {
            let _reading = Reading(shared);
            // SAFETY: `reading` has it, so it isn't taken away meanwhile.
            let picture = unsafe { buffer.picture(shape, came_us) };
            let alpha = shape.alpha.filter(|_| self.window);
            let shown = |p| alpha.map_or(p, |alpha| Picture { shown: solid(&p, alpha), ..p });
            picture.map(shown).map(see).is_some()
        };
        // SAFETY: with the loop locked its thread isn't running, and a buffer
        // that went away meanwhile is no longer `done`.
        unsafe {
            (shared.api.thread_loop_lock)(self.made.thread);
            let done = shared.lock().done.take();
            if let Some(Buffer(done)) = done {
                (shared.api.stream_queue_buffer)(shared.stream, done);
            }
            (shared.api.thread_loop_unlock)(self.made.thread);
        }
        if seen { Next::Picture } else { Next::Nothing }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_becomes_a_shape() {
        let format = |id: u32, size: (u32, u32)| {
            let keys = [(pod::VIDEO_FORMAT, Value::Id(id)), (pod::VIDEO_SIZE, Value::Rectangles([size; 3]))];
            shape(&pod::object(pod::FORMAT_OBJECT, pod::FORMAT, &keys))
        };
        let bgrx = format(8, (2560, 1440)).expect("the usual one");
        assert_eq!((bgrx.order, bgrx.width, bgrx.height), (Order::Bgrx, 2560, 1440));
        assert_eq!(bgrx.alpha, None);
        let solid = |id: u32| format(id, (8, 8)).map(|s| (s.order, s.alpha));
        assert_eq!(solid(11), Some((Order::Rgbx, Some(3))));
        assert_eq!(solid(12), Some((Order::Bgrx, Some(3))));
        assert_eq!(solid(13), Some((Order::Xrgb, Some(0))));
        assert_eq!(solid(14), Some((Order::Xbgr, Some(0))));
        assert!(format(23, (8, 8)).is_none(), "never offered");
        assert!(format(8, (0, 8)).is_none() && format(8, (8, 40_000)).is_none());
    }

    #[test]
    fn a_picture_must_lie_inside_its_memory() {
        let shape = Shape { order: Order::Bgrx, alpha: None, width: 10, height: 4 };
        let chunk = |offset, stride| api::SpaChunk { offset, size: 1, stride, flags: 0 };
        assert_eq!(placed(chunk(0, 48), 48 * 3 + 40, shape), Some((0, 48)), "the last row needs no padding");
        assert_eq!(placed(chunk(16, 48), 48 * 3 + 40, shape), None);
        assert_eq!(placed(chunk(0, 0), 160, shape), Some((0, 40)));
        assert_eq!(placed(chunk(0, 39), 4096, shape), None, "rows would overlap");
        assert_eq!(placed(chunk(0, -48), 4096, shape), None);
        assert_eq!(placed(chunk(u32::MAX, i32::MAX), u32::MAX, shape), None);
    }

    #[test]
    fn only_the_window_is_shown() {
        let crop = |x, y, width, height| Some(api::MetaRegion { x, y, width, height });
        let area = |x, y, width, height| Area { x, y, width, height };
        assert_eq!(shown(None, 100, 80), area(0, 0, 100, 80));
        assert_eq!(shown(crop(0, 0, 0, 0), 100, 80), area(0, 0, 100, 80));
        assert_eq!(shown(crop(5, 6, 50, 40), 100, 80), area(5, 6, 50, 40));
        assert_eq!(shown(crop(90, 6, 50, 400), 100, 80), area(90, 6, 10, 74), "never past the picture");
        assert_eq!(shown(crop(-3, i32::MIN, 50, 40), 100, 80), area(0, 0, 50, 40));
        assert_eq!(shown(crop(100, 0, 5, 5), 100, 80), area(0, 0, 100, 80));
    }

    #[test]
    fn a_window_is_shown_without_its_shadow() {
        const WIDTH: usize = 60;
        const HEIGHT: usize = 40;
        // A shadow of 6 pixels, 10 below, that gets darker towards the window.
        let window = |x: usize, y: usize| (6..WIDTH - 6).contains(&x) && (6..HEIGHT - 10).contains(&y);
        let mut bytes = vec![0u8; WIDTH * HEIGHT * 4];
        for (n, pixel) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel[3] = if window(n % WIDTH, n / WIDTH) { 255 } else { (n % WIDTH * 10).min(90) as u8 };
        }
        let look = |bytes: &[u8], shown| {
            let picture = Picture { bytes, stride: WIDTH * 4, order: Order::Bgrx, shown, at_us: 0 };
            solid(&picture, 3)
        };
        let whole = Area::whole(WIDTH as u32, HEIGHT as u32);
        let found = Area { x: 6, y: 6, width: 48, height: 24 };
        assert_eq!(look(&bytes, whole), found);
        assert_eq!(look(&bytes, found), found, "nothing around it");
        assert_eq!(look(&bytes, Area { height: 400, ..whole }).height, 400, "more than there is");

        // The pointer lies over the shadow beside it.
        for y in HEIGHT / 2 - 3..HEIGHT / 2 + 3 {
            bytes[(y * WIDTH + 2) * 4 + 3] = 255;
        }
        assert_eq!(look(&bytes, whole), found);
        let clear = vec![40; WIDTH * HEIGHT * 4];
        assert_eq!(look(&clear, whole), whole, "a window one sees through is all there is");
    }

    #[test]
    fn the_desktops_time_counts_if_it_makes_sense() {
        let now = 50_000_000;
        assert_eq!(drawn_at(Some(49_990_000_000), now), 49_990_000);
        assert_eq!(drawn_at(None, now), now);
        assert_eq!(drawn_at(Some(-1), now), now);
        assert_eq!(drawn_at(Some(1_000), now), now, "another clock");
        assert_eq!(drawn_at(Some(51_000_000_000), now), now, "not in the future");
    }
}
