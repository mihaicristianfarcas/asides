//! Recording the screen on a Wayland desktop, for clips (`capture::watch`). Only the compositor sees
//! the screen there: it shows it to an app as a video stream (PipeWire) once the user has chosen, in
//! its ScreenCast portal's dialog, what to share. The dialog shows the first time; the desktop's
//! answer is kept (`TOKEN`) for the next clips, until the user takes it back. While a clip records,
//! the desktop shows that the screen is shared.
//!
//! libpipewire is loaded when a clip first needs it, not linked: asides runs without it (with no
//! clips on Wayland). Its C interface is used as its headers lay it out (`spa/`, `pipewire/`); the
//! formats a stream is asked for are built as SPA's pods are.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::os::fd::{IntoRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use asides_core::display::Monitor;
use asides_core::measure::Frame;
use asides_core::portal;
use zbus::zvariant::{ObjectPath, Value};

const SCREEN_CAST: &str = "org.freedesktop.portal.ScreenCast";
/// How long the user may take to choose what to share.
const CHOOSING: Duration = Duration::from_secs(120);
/// Where the desktop's answer is kept (a restore token): the next clip doesn't ask again.
const TOKEN: &str = "screen-sharing";

fn token_path() -> PathBuf {
    asides_core::paths::support_dir().join(TOKEN)
}

/// Forgets the desktop's answer: the next clip asks again.
pub fn forget() {
    let _ = std::fs::remove_file(token_path());
}

/// What the portal offers: its version, and the cursor modes it has (a bit each).
fn portal_info() -> Option<(u32, u32)> {
    let connection = portal::connection().ok()?;
    let get = |name: &str| -> Option<u32> {
        let reply = connection
            .call_method(
                Some(portal::DESKTOP),
                portal::OBJECT,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(SCREEN_CAST, name),
            )
            .ok()?;
        let value: zbus::zvariant::OwnedValue = reply.body().deserialize().ok()?;
        match bare(&value) {
            Value::U32(n) => Some(*n),
            _ => None,
        }
    };
    Some((get("version")?, get("AvailableCursorModes").unwrap_or(0)))
}

/// Clips can be recorded here: the desktop can share its screen, and PipeWire is installed.
pub fn available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| match (pipewire(), portal_info()) {
        (Ok(_), Some(_)) => true,
        (Err(why), _) => {
            eprintln!("asides: no clips: {why}");
            false
        }
        (_, None) => {
            eprintln!("asides: no clips: the desktop's portal can't share the screen");
            false
        }
    })
}

/// What a variant holds.
fn bare<'b, 'a>(value: &'b Value<'a>) -> &'b Value<'a> {
    match value {
        Value::Value(inner) => bare(inner),
        value => value,
    }
}

/// Two numbers, as a portal says a stream's position or size.
fn pair(value: &Value) -> Option<(i32, i32)> {
    match bare(value) {
        Value::Structure(s) => match s.fields() {
            [Value::I32(a), Value::I32(b)] => Some((*a, *b)),
            _ => None,
        },
        _ => None,
    }
}

/// A screen the desktop shares: its PipeWire node, and where it is among the desktop's (its
/// logical pixels), when the desktop says.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedScreen {
    pub node: u32,
    pub position: Option<(i32, i32)>,
    pub size: Option<(i32, i32)>,
}

/// The streams a started session shares.
fn streams_in(value: &Value) -> Vec<SharedScreen> {
    let Value::Array(streams) = bare(value) else { return Vec::new() };
    let stream = |item: &Value| -> Option<SharedScreen> {
        let Value::Structure(s) = bare(item) else { return None };
        let [Value::U32(node), Value::Dict(props)] = s.fields() else { return None };
        let (mut position, mut size) = (None, None);
        for (key, value) in props.iter() {
            match bare(key) {
                Value::Str(k) if k.as_str() == "position" => position = pair(value),
                Value::Str(k) if k.as_str() == "size" => size = pair(value),
                _ => {}
            }
        }
        Some(SharedScreen { node: *node, position, size })
    };
    streams.inner().iter().filter_map(stream).collect()
}

/// The stream of `monitor` (Xwayland's pixels; `monitors` of them): the one where the desktop says
/// it is, as Xwayland lays it out (scaled alike, if it is), or the only one where it doesn't say.
pub fn stream_for(streams: &[SharedScreen], monitor: &Monitor, monitors: usize) -> Option<u32> {
    if let [only] = streams
        && (monitors == 1 || only.position.is_none())
    {
        return Some(only.node);
    }
    let near = |a: f64, b: i32| (a - f64::from(b)).abs() < 2.0;
    streams
        .iter()
        .find(|s| match (s.position, s.size) {
            (Some((x, y)), Some((w, h))) if w > 0 => {
                let k = f64::from(monitor.width) / f64::from(w);
                near(f64::from(x) * k, monitor.left)
                    && near(f64::from(y) * k, monitor.top)
                    && near(f64::from(h) * k, monitor.height)
            }
            _ => false,
        })
        .map(|s| s.node)
}

/// The portal's session: closed when dropped, and the desktop stops sharing.
struct Session(String);

impl Drop for Session {
    fn drop(&mut self) {
        close(&self.0);
    }
}

/// Closes the portal's session `handle`: the desktop stops sharing, or stops asking.
fn close(handle: &str) {
    let Ok(connection) = portal::connection() else { return };
    let _ = connection.call_method(Some(portal::DESKTOP), handle, Some("org.freedesktop.portal.Session"), "Close", &());
}

/// The desktop being asked to share its screens, which a clip that ends meanwhile takes back: its
/// dialog closes (or never opens), and nothing is said.
#[derive(Default)]
pub struct Asking(Mutex<Question>);

#[derive(Default)]
enum Question {
    #[default]
    Opening,
    Open(String),
    TakenBack,
}

impl Asking {
    pub fn take_back(&self) {
        if let Question::Open(handle) = std::mem::replace(&mut *self.0.lock().unwrap(), Question::TakenBack) {
            close(&handle);
        }
    }

    /// The session `handle` is open: false once the question was taken back.
    fn opened(&self, handle: &str) -> bool {
        let mut question = self.0.lock().unwrap();
        if matches!(*question, Question::TakenBack) {
            return false;
        }
        *question = Question::Open(handle.to_string());
        true
    }
}

/// The desktop sharing its screens: PipeWire's connection for them. Dropped, it stops.
pub struct Cast {
    _session: Session,
    remote: Option<OwnedFd>,
}

impl Cast {
    /// The connection to PipeWire the desktop opened (once).
    pub fn remote(&mut self) -> Option<OwnedFd> {
        self.remote.take()
    }
}

/// Asks the desktop to share its screens, each as a stream: its dialog the first time, the answer
/// kept since afterwards. Blocks until the user has chosen, or `asking` is taken back.
pub fn share(asking: &Asking) -> Result<(Cast, Vec<SharedScreen>), String> {
    let (version, cursors) = portal_info().ok_or("The desktop can't share its screen.")?;
    let named = |token: &str| -> HashMap<&'static str, Value<'static>> {
        HashMap::from([("handle_token", Value::from(token.to_string()))])
    };
    let created = portal::request(
        SCREEN_CAST,
        "CreateSession",
        |token| {
            let mut options = named(token);
            options.insert("session_handle_token", Value::from(portal::token()));
            (options,)
        },
        CHOOSING,
    )?;
    let handle =
        portal::text(&created, "session_handle").ok_or("The desktop opened no session to share its screen.")?;
    let session = Session(handle.clone());
    if !asking.opened(&handle) {
        return Err("The clip ended.".into());
    }
    let path = ObjectPath::try_from(handle.as_str()).map_err(|err| err.to_string())?;
    let kept = std::fs::read_to_string(token_path()).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    portal::request(
        SCREEN_CAST,
        "SelectSources",
        |token| {
            let mut options = named(token);
            // Monitors, any of them: a clip is of the one asides is on.
            options.insert("types", Value::from(1u32));
            options.insert("multiple", Value::from(true));
            // Without the pointer: it would be a change in every frame it moves in.
            if cursors & 1 != 0 {
                options.insert("cursor_mode", Value::from(1u32));
            }
            // The answer kept until the user takes it back.
            if version >= 4 {
                options.insert("persist_mode", Value::from(2u32));
                if let Some(kept) = &kept {
                    options.insert("restore_token", Value::from(kept.clone()));
                }
            }
            (path.clone(), options)
        },
        CHOOSING,
    )?;
    let started = portal::request(SCREEN_CAST, "Start", |token| (path.clone(), "", named(token)), CHOOSING);
    let started = started.map_err(|err| match err.as_str() {
        "declined" => {
            forget();
            "No screen was chosen to share: a clip on this desktop records one.".to_string()
        }
        _ => err,
    })?;
    if let Some(token) = portal::text(&started, "restore_token") {
        let _ = std::fs::write(token_path(), token);
    }
    let streams = started.get("streams").map(|s| streams_in(s)).unwrap_or_default();
    if streams.is_empty() {
        return Err("The desktop shared no screen.".into());
    }
    let connection = portal::connection()?;
    let no_options: HashMap<&str, Value> = HashMap::new();
    let reply = connection
        .call_method(
            Some(portal::DESKTOP),
            portal::OBJECT,
            Some(SCREEN_CAST),
            "OpenPipeWireRemote",
            &(path, no_options),
        )
        .map_err(|err| format!("The desktop didn't open its screen's stream: {err}"))?;
    let fd: zbus::zvariant::OwnedFd =
        reply.body().deserialize().map_err(|err| format!("The desktop didn't open its screen's stream: {err}"))?;
    Ok((Cast { _session: session, remote: Some(fd.into()) }, streams))
}

// --- PipeWire ---

/// libpipewire's functions asides calls, as `pipewire/*.h` declares them.
struct Pipewire {
    thread_loop_new: unsafe extern "C" fn(*const c_char, *const c_void) -> *mut c_void,
    thread_loop_get_loop: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    thread_loop_start: unsafe extern "C" fn(*mut c_void) -> c_int,
    thread_loop_stop: unsafe extern "C" fn(*mut c_void),
    thread_loop_lock: unsafe extern "C" fn(*mut c_void),
    thread_loop_unlock: unsafe extern "C" fn(*mut c_void),
    thread_loop_destroy: unsafe extern "C" fn(*mut c_void),
    context_new: unsafe extern "C" fn(*mut c_void, *mut c_void, usize) -> *mut c_void,
    context_destroy: unsafe extern "C" fn(*mut c_void),
    context_connect_fd: unsafe extern "C" fn(*mut c_void, c_int, *mut c_void, usize) -> *mut c_void,
    core_disconnect: unsafe extern "C" fn(*mut c_void) -> c_int,
    properties_new_string: unsafe extern "C" fn(*const c_char) -> *mut c_void,
    stream_new: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void,
    stream_add_listener: unsafe extern "C" fn(*mut c_void, *mut SpaHook, *const StreamEvents, *mut c_void),
    stream_connect: unsafe extern "C" fn(*mut c_void, u32, u32, u32, *mut *const c_void, u32) -> c_int,
    stream_disconnect: unsafe extern "C" fn(*mut c_void) -> c_int,
    stream_destroy: unsafe extern "C" fn(*mut c_void),
    stream_dequeue_buffer: unsafe extern "C" fn(*mut c_void) -> *mut PwBuffer,
    stream_queue_buffer: unsafe extern "C" fn(*mut c_void, *mut PwBuffer) -> c_int,
    stream_update_params: unsafe extern "C" fn(*mut c_void, *mut *const c_void, u32) -> c_int,
}

fn pipewire() -> Result<&'static Pipewire, String> {
    static PIPEWIRE: OnceLock<Result<Pipewire, String>> = OnceLock::new();
    let loaded = PIPEWIRE.get_or_init(|| {
        // SAFETY: the library is loaded once and never unloaded; each symbol is cast to the type its
        // header declares.
        unsafe {
            let lib = libc::dlopen(c"libpipewire-0.3.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if lib.is_null() {
                return Err("PipeWire (libpipewire-0.3) isn't installed".into());
            }
            macro_rules! load {
                ($name:literal) => {
                    symbol(lib, $name)?
                };
            }
            let init: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) = load!(c"pw_init");
            init(std::ptr::null_mut(), std::ptr::null_mut());
            Ok(Pipewire {
                thread_loop_new: load!(c"pw_thread_loop_new"),
                thread_loop_get_loop: load!(c"pw_thread_loop_get_loop"),
                thread_loop_start: load!(c"pw_thread_loop_start"),
                thread_loop_stop: load!(c"pw_thread_loop_stop"),
                thread_loop_lock: load!(c"pw_thread_loop_lock"),
                thread_loop_unlock: load!(c"pw_thread_loop_unlock"),
                thread_loop_destroy: load!(c"pw_thread_loop_destroy"),
                context_new: load!(c"pw_context_new"),
                context_destroy: load!(c"pw_context_destroy"),
                context_connect_fd: load!(c"pw_context_connect_fd"),
                core_disconnect: load!(c"pw_core_disconnect"),
                properties_new_string: load!(c"pw_properties_new_string"),
                stream_new: load!(c"pw_stream_new"),
                stream_add_listener: load!(c"pw_stream_add_listener"),
                stream_connect: load!(c"pw_stream_connect"),
                stream_disconnect: load!(c"pw_stream_disconnect"),
                stream_destroy: load!(c"pw_stream_destroy"),
                stream_dequeue_buffer: load!(c"pw_stream_dequeue_buffer"),
                stream_queue_buffer: load!(c"pw_stream_queue_buffer"),
                stream_update_params: load!(c"pw_stream_update_params"),
            })
        }
    });
    loaded.as_ref().map_err(Clone::clone)
}

/// A function of `lib`, as the type its header declares (`F`, a function pointer).
///
/// # Safety
/// `F` must be the function's type.
unsafe fn symbol<F: Copy>(lib: *mut c_void, name: &CStr) -> Result<F, String> {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    // SAFETY: `lib` is a loaded library; a function pointer is a pointer's size (checked above).
    let found = unsafe { libc::dlsym(lib, name.as_ptr()) };
    if found.is_null() {
        return Err(format!("PipeWire has no {}", name.to_string_lossy()));
    }
    Ok(unsafe { std::mem::transmute_copy::<*mut c_void, F>(&found) })
}

// The structures libpipewire hands over or takes, as `spa/` and `pipewire/` lay them out.

#[repr(C)]
struct SpaList {
    next: *mut SpaList,
    prev: *mut SpaList,
}

#[repr(C)]
struct SpaCallbacks {
    funcs: *const c_void,
    data: *mut c_void,
}

/// A listener's place in a list (libpipewire fills it in).
#[repr(C)]
struct SpaHook {
    link: SpaList,
    cb: SpaCallbacks,
    removed: Option<unsafe extern "C" fn(*mut SpaHook)>,
    private: *mut c_void,
}

/// `pw_stream_events`, version 0: up to `drained`.
#[repr(C)]
struct StreamEvents {
    version: u32,
    destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    state_changed: Option<unsafe extern "C" fn(*mut c_void, c_int, c_int, *const c_char)>,
    control_info: Option<unsafe extern "C" fn(*mut c_void, u32, *const c_void)>,
    io_changed: Option<unsafe extern "C" fn(*mut c_void, u32, *mut c_void, u32)>,
    param_changed: Option<unsafe extern "C" fn(*mut c_void, u32, *const SpaPod)>,
    add_buffer: Option<unsafe extern "C" fn(*mut c_void, *mut PwBuffer)>,
    remove_buffer: Option<unsafe extern "C" fn(*mut c_void, *mut PwBuffer)>,
    process: Option<unsafe extern "C" fn(*mut c_void)>,
    drained: Option<unsafe extern "C" fn(*mut c_void)>,
}

#[repr(C)]
struct SpaPod {
    size: u32,
    kind: u32,
}

/// `pw_buffer`'s first field (the rest isn't read).
#[repr(C)]
struct PwBuffer {
    buffer: *mut SpaBuffer,
}

#[repr(C)]
struct SpaBuffer {
    n_metas: u32,
    n_datas: u32,
    metas: *mut c_void,
    datas: *mut SpaData,
}

#[repr(C)]
struct SpaData {
    kind: u32,
    flags: u32,
    fd: i64,
    mapoffset: u32,
    maxsize: u32,
    data: *mut c_void,
    chunk: *mut SpaChunk,
}

#[repr(C)]
struct SpaChunk {
    offset: u32,
    size: u32,
    stride: i32,
    flags: i32,
}

static EVENTS: StreamEvents = StreamEvents {
    version: 0,
    destroy: None,
    state_changed: Some(state_changed),
    control_info: None,
    io_changed: None,
    param_changed: Some(param_changed),
    add_buffer: None,
    remove_buffer: None,
    process: Some(process),
    drained: None,
};

// SPA's numbers (`spa/utils/type.h`, `spa/param/*.h`).
const SPA_TYPE_ID: u32 = 3;
const SPA_TYPE_INT: u32 = 4;
const SPA_TYPE_RECTANGLE: u32 = 10;
const SPA_TYPE_FRACTION: u32 = 11;
const SPA_TYPE_OBJECT: u32 = 15;
const SPA_TYPE_CHOICE: u32 = 19;
const SPA_TYPE_OBJECT_FORMAT: u32 = 0x40003;
const SPA_TYPE_OBJECT_PARAM_BUFFERS: u32 = 0x40004;
const SPA_PARAM_ENUM_FORMAT: u32 = 3;
const SPA_PARAM_FORMAT: u32 = 4;
const SPA_PARAM_BUFFERS: u32 = 5;
const SPA_PARAM_BUFFERS_DATA_TYPE: u32 = 6;
const SPA_FORMAT_MEDIA_TYPE: u32 = 1;
const SPA_FORMAT_MEDIA_SUBTYPE: u32 = 2;
const SPA_FORMAT_VIDEO_FORMAT: u32 = 0x20001;
const SPA_FORMAT_VIDEO_SIZE: u32 = 0x20003;
const SPA_FORMAT_VIDEO_FRAMERATE: u32 = 0x20004;
const SPA_MEDIA_TYPE_VIDEO: u32 = 2;
const SPA_MEDIA_SUBTYPE_RAW: u32 = 1;
const SPA_CHOICE_RANGE: u32 = 1;
const SPA_CHOICE_ENUM: u32 = 3;
const SPA_CHOICE_FLAGS: u32 = 4;
const SPA_DATA_MEM_PTR: u32 = 1;
const SPA_DATA_MEM_FD: u32 = 2;
const SPA_CHUNK_FLAG_CORRUPTED: i32 = 1;
const SPA_VIDEO_FORMAT_RGBX: u32 = 7;
const SPA_VIDEO_FORMAT_BGRX: u32 = 8;
const SPA_VIDEO_FORMAT_XRGB: u32 = 9;
const SPA_VIDEO_FORMAT_XBGR: u32 = 10;
const SPA_VIDEO_FORMAT_RGBA: u32 = 11;
const SPA_VIDEO_FORMAT_BGRA: u32 = 12;
const SPA_VIDEO_FORMAT_ARGB: u32 = 13;
const SPA_VIDEO_FORMAT_ABGR: u32 = 14;
const PW_STREAM_STATE_ERROR: c_int = -1;
const PW_STREAM_STATE_UNCONNECTED: c_int = 0;
const PW_STREAM_STATE_PAUSED: c_int = 2;
const PW_DIRECTION_INPUT: u32 = 0;
const PW_STREAM_FLAG_AUTOCONNECT: u32 = 1 << 0;
const PW_STREAM_FLAG_MAP_BUFFERS: u32 = 1 << 2;

/// A pod (SPA's self-describing value: its size, its type, its body, each padded to 8 bytes),
/// built word by word.
#[derive(Default)]
struct Pod(Vec<u32>);

impl Pod {
    fn word(&mut self, w: u32) -> &mut Self {
        self.0.push(w);
        self
    }

    /// Pads to 8 bytes.
    fn pad(&mut self) {
        if !self.0.len().is_multiple_of(2) {
            self.0.push(0);
        }
    }

    /// A property: its key, no flags, and its value.
    fn prop(&mut self, key: u32, value: Pod) -> &mut Self {
        self.word(key).word(0);
        self.0.extend(value.0);
        self
    }

    fn id(id: u32) -> Pod {
        let mut p = Pod::default();
        p.word(4).word(SPA_TYPE_ID).word(id);
        p.pad();
        p
    }

    /// A choice among `values` (the first is the default), each of `size` bytes of type `kind`.
    fn choice(choice: u32, kind: u32, size: u32, values: &[&[u32]]) -> Pod {
        let mut p = Pod::default();
        let body = 16 + size * values.len() as u32;
        p.word(body).word(SPA_TYPE_CHOICE).word(choice).word(0).word(size).word(kind);
        values.iter().for_each(|v| p.0.extend_from_slice(v));
        p.pad();
        p
    }

    /// An object of `kind` for parameter `id`, with these properties.
    fn object(kind: u32, id: u32, props: Pod) -> Pod {
        let mut p = Pod::default();
        p.word(8 + 4 * props.0.len() as u32).word(SPA_TYPE_OBJECT).word(kind).word(id);
        p.0.extend(props.0);
        p
    }

    /// Aligned to 8 bytes, as libpipewire reads it.
    fn bytes(&self) -> Vec<u64> {
        self.0.chunks(2).map(|w| u64::from(w[0]) | (u64::from(*w.get(1).unwrap_or(&0)) << 32)).collect()
    }
}

/// The formats a clip takes: raw video, 4 bytes a pixel, any size, at most `rate` frames a second.
fn wanted_formats(rate: u32) -> Pod {
    let formats = [
        SPA_VIDEO_FORMAT_BGRX,
        SPA_VIDEO_FORMAT_BGRX,
        SPA_VIDEO_FORMAT_RGBX,
        SPA_VIDEO_FORMAT_BGRA,
        SPA_VIDEO_FORMAT_RGBA,
        SPA_VIDEO_FORMAT_XRGB,
        SPA_VIDEO_FORMAT_XBGR,
        SPA_VIDEO_FORMAT_ARGB,
        SPA_VIDEO_FORMAT_ABGR,
    ];
    let formats: Vec<[u32; 1]> = formats.iter().map(|&f| [f]).collect();
    let formats: Vec<&[u32]> = formats.iter().map(|f| &f[..]).collect();
    let mut props = Pod::default();
    props
        .prop(SPA_FORMAT_MEDIA_TYPE, Pod::id(SPA_MEDIA_TYPE_VIDEO))
        .prop(SPA_FORMAT_MEDIA_SUBTYPE, Pod::id(SPA_MEDIA_SUBTYPE_RAW))
        .prop(SPA_FORMAT_VIDEO_FORMAT, Pod::choice(SPA_CHOICE_ENUM, SPA_TYPE_ID, 4, &formats))
        .prop(
            SPA_FORMAT_VIDEO_SIZE,
            Pod::choice(SPA_CHOICE_RANGE, SPA_TYPE_RECTANGLE, 8, &[&[1920, 1080], &[1, 1], &[16384, 16384]]),
        )
        .prop(
            SPA_FORMAT_VIDEO_FRAMERATE,
            Pod::choice(SPA_CHOICE_RANGE, SPA_TYPE_FRACTION, 8, &[&[rate, 1], &[0, 1], &[rate, 1]]),
        );
    Pod::object(SPA_TYPE_OBJECT_FORMAT, SPA_PARAM_ENUM_FORMAT, props)
}

/// Buffers asides can read: in memory, not on the GPU.
fn wanted_buffers() -> Pod {
    let mut props = Pod::default();
    let types = (1 << SPA_DATA_MEM_PTR) | (1 << SPA_DATA_MEM_FD);
    props.prop(SPA_PARAM_BUFFERS_DATA_TYPE, Pod::choice(SPA_CHOICE_FLAGS, SPA_TYPE_INT, 4, &[&[types]]));
    Pod::object(SPA_TYPE_OBJECT_PARAM_BUFFERS, SPA_PARAM_BUFFERS, props)
}

/// The video format and size a stream settled on, from its `Format` pod (`words`, its header first).
fn settled_format(words: &[u32]) -> Option<(u32, u32, u32)> {
    let (&size, &kind) = (words.first()?, words.get(1)?);
    if kind != SPA_TYPE_OBJECT {
        return None;
    }
    let end = (2 + size as usize / 4).min(words.len());
    // The value of a property: plain, or a choice's default.
    let value = |at: usize| -> Option<&[u32]> {
        let (size, kind) = (*words.get(at)? as usize, *words.get(at + 1)?);
        match kind {
            SPA_TYPE_CHOICE => words.get(at + 6..at + 6 + words.get(at + 4).map(|&s| s as usize / 4)?),
            _ => words.get(at + 2..at + 2 + size / 4),
        }
    };
    let (mut format, mut width_height) = (None, None);
    let mut at = 4;
    while at + 4 <= end {
        let key = words[at];
        let value_size = words[at + 2] as usize;
        match key {
            SPA_FORMAT_VIDEO_FORMAT => format = value(at + 2).and_then(|v| v.first().copied()),
            SPA_FORMAT_VIDEO_SIZE => width_height = value(at + 2).and_then(|v| Some((*v.first()?, *v.get(1)?))),
            _ => {}
        }
        at += 4 + value_size.div_ceil(8) * 2;
    }
    let (width, height) = width_height?;
    Some((format?, width, height))
}

/// The part of a monitor a clip is of, as fractions of it (its stream's size is known only once
/// it's streaming).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Crop {
    /// In a frame `width` × `height`: left, top, width, height (at least a pixel).
    fn pixels(&self, width: u32, height: u32) -> (usize, usize, usize, usize) {
        let (w, h) = (f64::from(width), f64::from(height));
        let left = (self.x * w).floor().clamp(0.0, w - 1.0) as usize;
        let top = (self.y * h).floor().clamp(0.0, h - 1.0) as usize;
        let right = ((self.x + self.width) * w).ceil().clamp(left as f64 + 1.0, w) as usize;
        let bottom = ((self.y + self.height) * h).ceil().clamp(top as f64 + 1.0, h) as usize;
        (left, top, right - left, bottom - top)
    }
}

/// A frame as the stream had it, cut to the clip's part: its pixels in the stream's format.
pub struct Raw {
    pub width: u32,
    pub height: u32,
    format: u32,
    bytes: Vec<u8>,
}

impl Raw {
    /// As RGBA.
    pub fn to_frame(&self) -> Option<Frame> {
        // Where red, green and blue are in each pixel's 4 bytes.
        let (r, g, b) = match self.format {
            SPA_VIDEO_FORMAT_BGRX | SPA_VIDEO_FORMAT_BGRA => (2, 1, 0),
            SPA_VIDEO_FORMAT_RGBX | SPA_VIDEO_FORMAT_RGBA => (0, 1, 2),
            SPA_VIDEO_FORMAT_XRGB | SPA_VIDEO_FORMAT_ARGB => (1, 2, 3),
            SPA_VIDEO_FORMAT_XBGR | SPA_VIDEO_FORMAT_ABGR => (3, 2, 1),
            _ => return None,
        };
        let rgba = self.bytes.as_chunks::<4>().0.iter().flat_map(|p| [p[r], p[g], p[b], 255]).collect();
        Frame::new(self.width, self.height, rgba)
    }
}

/// What a stream tells its clip.
pub enum Got {
    /// What the desktop answered (`share`).
    Shared(Result<(Cast, Vec<SharedScreen>), String>),
    /// A new frame is in `latest`.
    Frame,
    Failed(String),
    /// The clip ends.
    Stop,
}

/// What a stream's callbacks hold, on PipeWire's thread.
struct Listener {
    pw: &'static Pipewire,
    stream: *mut c_void,
    crop: Crop,
    /// The format and size it settled on.
    format: Mutex<Option<(u32, u32, u32)>>,
    latest: Arc<Mutex<Option<Raw>>>,
    tell: Sender<Got>,
    /// Said once: a stream on the GPU (asides asked for memory).
    unreadable: std::sync::atomic::AtomicBool,
}

unsafe extern "C" fn state_changed(data: *mut c_void, old: c_int, state: c_int, error: *const c_char) {
    // SAFETY: `data` is the `Listener` the listener was added with, alive until the stream is destroyed.
    let s = unsafe { &*(data as *const Listener) };
    let why = match state {
        PW_STREAM_STATE_ERROR => {
            let error = (!error.is_null()).then(|| unsafe { CStr::from_ptr(error) }.to_string_lossy().into_owned());
            format!("The screen's stream failed: {}", error.unwrap_or_else(|| "PipeWire said no more".into()))
        }
        PW_STREAM_STATE_UNCONNECTED if old >= PW_STREAM_STATE_PAUSED => {
            "The desktop stopped sharing the screen.".into()
        }
        _ => return,
    };
    let _ = s.tell.send(Got::Failed(why));
}

unsafe extern "C" fn param_changed(data: *mut c_void, id: u32, param: *const SpaPod) {
    if param.is_null() || id != SPA_PARAM_FORMAT {
        return;
    }
    // SAFETY: as `state_changed`; the pod is valid for the call, its size in its header.
    let s = unsafe { &*(data as *const Listener) };
    let words = unsafe {
        let size = (*param).size as usize + 8;
        std::slice::from_raw_parts(param as *const u32, size / 4)
    };
    let Some(format) = settled_format(words) else { return };
    *s.format.lock().unwrap() = Some(format);
    let buffers = wanted_buffers().bytes();
    let mut params = [buffers.as_ptr() as *const c_void];
    // SAFETY: on PipeWire's thread, its loop locked, as callbacks are; the pod outlives the call.
    unsafe { (s.pw.stream_update_params)(s.stream, params.as_mut_ptr(), 1) };
}

unsafe extern "C" fn process(data: *mut c_void) {
    // SAFETY: as `state_changed`.
    let s = unsafe { &*(data as *const Listener) };
    let pw = s.pw;
    // The newest buffer only: older ones go back.
    let mut newest: *mut PwBuffer = std::ptr::null_mut();
    loop {
        // SAFETY: on PipeWire's thread, the stream alive.
        let next = unsafe { (pw.stream_dequeue_buffer)(s.stream) };
        if next.is_null() {
            break;
        }
        if !newest.is_null() {
            unsafe { (pw.stream_queue_buffer)(s.stream, newest) };
        }
        newest = next;
    }
    if newest.is_null() {
        return;
    }
    let raw = unsafe { s.read(newest) };
    unsafe { (pw.stream_queue_buffer)(s.stream, newest) };
    if let Some(raw) = raw {
        *s.latest.lock().unwrap() = Some(raw);
        let _ = s.tell.send(Got::Frame);
    }
}

impl Listener {
    /// The clip's part of a buffer, copied.
    ///
    /// # Safety
    /// `buffer` was dequeued from this stream and isn't queued back yet.
    unsafe fn read(&self, buffer: *mut PwBuffer) -> Option<Raw> {
        let (format, width, height) = (*self.format.lock().unwrap())?;
        let spa = unsafe { (*buffer).buffer.as_ref()? };
        if spa.n_datas < 1 {
            return None;
        }
        let data = unsafe { spa.datas.as_ref()? };
        let chunk = unsafe { data.chunk.as_ref()? };
        if data.data.is_null() {
            if !self.unreadable.swap(true, std::sync::atomic::Ordering::Relaxed) {
                eprintln!("asides: the screen's stream isn't in memory (type {}): no frames", data.kind);
            }
            return None;
        }
        if chunk.size == 0 || chunk.flags & SPA_CHUNK_FLAG_CORRUPTED != 0 {
            return None;
        }
        let stride = if chunk.stride > 0 { chunk.stride as usize } else { width as usize * 4 };
        let (left, top, w, h) = self.crop.pixels(width, height);
        let start = chunk.offset as usize % data.maxsize.max(1) as usize;
        let needed = start + (top + h - 1) * stride + (left + w) * 4;
        if needed > data.maxsize as usize {
            return None;
        }
        let base = unsafe { (data.data as *const u8).add(start) };
        let mut bytes = Vec::with_capacity(w * h * 4);
        for row in top..top + h {
            // SAFETY: within the buffer's `maxsize` bytes, checked above.
            let line = unsafe { std::slice::from_raw_parts(base.add(row * stride + left * 4), w * 4) };
            bytes.extend_from_slice(line);
        }
        Some(Raw { width: w as u32, height: h as u32, format, bytes })
    }
}

/// A stream of a shared screen being recorded, on PipeWire's thread: each frame (at most `rate` a
/// second, as the desktop has something new to show), cut to `crop`, is put in `latest` and said on
/// `tell` (the newest only, if they come faster than they're taken). Dropped, it stops.
pub struct Recording {
    pw: &'static Pipewire,
    thread_loop: *mut c_void,
    context: *mut c_void,
    core: *mut c_void,
    stream: *mut c_void,
    _shared: Option<Box<Listener>>,
    _hook: Box<SpaHook>,
}

// SAFETY: its pointers are used only with PipeWire's loop locked (or once it's stopped).
unsafe impl Send for Recording {}

impl Recording {
    pub fn start(
        remote: OwnedFd,
        node: u32,
        crop: Crop,
        rate: u32,
        latest: Arc<Mutex<Option<Raw>>>,
        tell: Sender<Got>,
    ) -> Result<Recording, String> {
        let pw = pipewire()?;
        // SAFETY: libpipewire's calls as its headers say; what fails is undone by `drop`.
        unsafe {
            let hook = Box::new(std::mem::zeroed::<SpaHook>());
            let mut recording = Recording {
                pw,
                thread_loop: (pw.thread_loop_new)(c"asides-clip".as_ptr(), std::ptr::null()),
                context: std::ptr::null_mut(),
                core: std::ptr::null_mut(),
                stream: std::ptr::null_mut(),
                _shared: None,
                _hook: hook,
            };
            if recording.thread_loop.is_null() {
                return Err("Could not start PipeWire's loop.".into());
            }
            recording.context =
                (pw.context_new)((pw.thread_loop_get_loop)(recording.thread_loop), std::ptr::null_mut(), 0);
            if recording.context.is_null() || (pw.thread_loop_start)(recording.thread_loop) < 0 {
                return Err("Could not start PipeWire.".into());
            }
            (pw.thread_loop_lock)(recording.thread_loop);
            let started = recording.connect(remote, node, crop, rate, latest, tell);
            (pw.thread_loop_unlock)(recording.thread_loop);
            started.map(|()| recording)
        }
    }

    /// Connects to the desktop's PipeWire and its screen's stream. Its loop locked.
    unsafe fn connect(
        &mut self,
        remote: OwnedFd,
        node: u32,
        crop: Crop,
        rate: u32,
        latest: Arc<Mutex<Option<Raw>>>,
        tell: Sender<Got>,
    ) -> Result<(), String> {
        let pw = self.pw;
        // SAFETY: as `start`.
        unsafe {
            self.core = (pw.context_connect_fd)(self.context, remote.into_raw_fd(), std::ptr::null_mut(), 0);
            if self.core.is_null() {
                return Err("Could not reach the desktop's PipeWire.".into());
            }
            let props =
                (pw.properties_new_string)(c"media.type=Video media.category=Capture media.role=Screen".as_ptr());
            self.stream = (pw.stream_new)(self.core, c"asides clip".as_ptr(), props);
            if self.stream.is_null() {
                return Err("Could not make a PipeWire stream.".into());
            }
            let mut shared = Box::new(Listener {
                pw,
                stream: self.stream,
                crop,
                format: Mutex::new(None),
                latest,
                tell,
                unreadable: std::sync::atomic::AtomicBool::new(false),
            });
            let data = &mut *shared as *mut Listener as *mut c_void;
            (pw.stream_add_listener)(self.stream, &mut *self._hook, &EVENTS, data);
            self._shared = Some(shared);
            let formats = wanted_formats(rate).bytes();
            let mut params = [formats.as_ptr() as *const c_void];
            let flags = PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS;
            if (pw.stream_connect)(self.stream, PW_DIRECTION_INPUT, node, flags, params.as_mut_ptr(), 1) < 0 {
                return Err("Could not connect to the screen's stream.".into());
            }
        }
        Ok(())
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let pw = self.pw;
        // SAFETY: what was made is destroyed once, its loop locked, then the loop stopped.
        unsafe {
            if self.thread_loop.is_null() {
                return;
            }
            (pw.thread_loop_lock)(self.thread_loop);
            if !self.stream.is_null() {
                (pw.stream_disconnect)(self.stream);
                (pw.stream_destroy)(self.stream);
            }
            if !self.core.is_null() {
                (pw.core_disconnect)(self.core);
            }
            (pw.thread_loop_unlock)(self.thread_loop);
            (pw.thread_loop_stop)(self.thread_loop);
            if !self.context.is_null() {
                (pw.context_destroy)(self.context);
            }
            (pw.thread_loop_destroy)(self.thread_loop);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(left: i32, top: i32, width: i32, height: i32) -> Monitor {
        Monitor { left, top, width, height, scale: 1.0, primary: left == 0 }
    }

    #[test]
    fn finds_the_stream_of_a_monitor() {
        let streams = [
            SharedScreen { node: 40, position: Some((0, 0)), size: Some((1920, 1080)) },
            SharedScreen { node: 41, position: Some((1920, 0)), size: Some((1440, 900)) },
        ];
        assert_eq!(stream_for(&streams, &monitor(1920, 0, 1440, 900), 2), Some(41));
        assert_eq!(stream_for(&streams, &monitor(0, 0, 1920, 1080), 2), Some(40));
        // Xwayland scaled alike (its pixels twice the desktop's).
        assert_eq!(stream_for(&streams, &monitor(3840, 0, 2880, 1800), 2), Some(41));
        // A screen not shared.
        assert_eq!(stream_for(&streams[..1], &monitor(1920, 0, 1440, 900), 2), None);
        // One screen, or one stream that doesn't say where.
        assert_eq!(stream_for(&streams[..1], &monitor(0, 0, 1280, 800), 1), Some(40));
        let nowhere = [SharedScreen { node: 7, position: None, size: None }];
        assert_eq!(stream_for(&nowhere, &monitor(1920, 0, 1440, 900), 2), Some(7));
    }

    #[test]
    fn builds_pods_as_spa_lays_them_out() {
        let id = Pod::id(SPA_MEDIA_TYPE_VIDEO);
        assert_eq!(id.0, vec![4, SPA_TYPE_ID, SPA_MEDIA_TYPE_VIDEO, 0]);
        let choice = Pod::choice(SPA_CHOICE_RANGE, SPA_TYPE_RECTANGLE, 8, &[&[1, 2], &[3, 4], &[5, 6]]);
        assert_eq!(choice.0, vec![40, SPA_TYPE_CHOICE, SPA_CHOICE_RANGE, 0, 8, SPA_TYPE_RECTANGLE, 1, 2, 3, 4, 5, 6]);
        let format = wanted_formats(60);
        // The object's size is its body's: all but its 8-byte header.
        assert_eq!(format.0[0] as usize, (format.0.len() - 2) * 4);
        assert!(format.0.len().is_multiple_of(2));
        assert_eq!(format.bytes().len() * 2, format.0.len());
    }

    #[test]
    fn reads_the_format_a_stream_settled_on() {
        let mut props = Pod::default();
        props
            .prop(SPA_FORMAT_MEDIA_TYPE, Pod::id(SPA_MEDIA_TYPE_VIDEO))
            .prop(SPA_FORMAT_VIDEO_FORMAT, Pod::id(SPA_VIDEO_FORMAT_BGRX))
            .prop(SPA_FORMAT_VIDEO_SIZE, {
                let mut p = Pod::default();
                p.word(8).word(SPA_TYPE_RECTANGLE).word(2880).word(1800);
                p
            });
        let settled = Pod::object(SPA_TYPE_OBJECT_FORMAT, SPA_PARAM_FORMAT, props);
        assert_eq!(settled_format(&settled.0), Some((SPA_VIDEO_FORMAT_BGRX, 2880, 1800)));
        // A choice gives its default.
        assert_eq!(settled_format(&wanted_formats(60).0), Some((SPA_VIDEO_FORMAT_BGRX, 1920, 1080)));
    }

    #[test]
    fn cuts_a_monitor_to_the_part_asked_for() {
        let crop = Crop { x: 0.25, y: 0.5, width: 0.5, height: 0.25 };
        assert_eq!(crop.pixels(1920, 1080), (480, 540, 960, 270));
        // Scaled: the same part of a larger frame.
        assert_eq!(crop.pixels(3840, 2160), (960, 1080, 1920, 540));
        let whole = Crop { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };
        assert_eq!(whole.pixels(1366, 768), (0, 0, 1366, 768));
    }

    #[test]
    fn turns_each_format_into_rgba() {
        let raw = |format, pixel: [u8; 4]| Raw { width: 1, height: 1, format, bytes: pixel.to_vec() };
        let rgba = |raw: Raw| raw.to_frame().unwrap().rgba;
        assert_eq!(rgba(raw(SPA_VIDEO_FORMAT_BGRX, [3, 2, 1, 0])), vec![1, 2, 3, 255]);
        assert_eq!(rgba(raw(SPA_VIDEO_FORMAT_RGBA, [1, 2, 3, 9])), vec![1, 2, 3, 255]);
        assert_eq!(rgba(raw(SPA_VIDEO_FORMAT_XRGB, [0, 1, 2, 3])), vec![1, 2, 3, 255]);
        assert_eq!(rgba(raw(SPA_VIDEO_FORMAT_ABGR, [9, 3, 2, 1])), vec![1, 2, 3, 255]);
        assert!(raw(1, [0; 4]).to_frame().is_none());
    }
}
