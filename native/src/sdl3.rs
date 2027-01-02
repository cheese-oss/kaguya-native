//! Minimal dynamically-loaded SDL3 binding plus a synthetic display backend.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fmt;
use std::path::Path;
use std::rc::Rc;

use libloading::Library;

pub const LIBRARY_ENV: &str = "KAGUYA_SDL3_LIBRARY";
pub const DEFAULT_LIBRARY_NAMES: [&str; 2] = ["libSDL3.so.0", "libSDL3.so"];

pub const SDL_INIT_AUDIO: u32 = 0x0000_0010;
pub const SDL_INIT_VIDEO: u32 = 0x0000_0020;
pub const SDL_INIT_EVENTS: u32 = 0x0000_4000;
pub const SDL_WINDOW_FULLSCREEN: u32 = 0x0000_0001;
pub const SDL_WINDOW_RESIZABLE: u32 = 0x0000_0020;
pub const SDL_WINDOW_HIGH_PIXEL_DENSITY: u32 = 0x0000_2000;
pub const SDL_TEXTUREACCESS_STREAMING: c_int = 1;
pub const SDL_PIXELFORMAT_RGBA32: u32 = 0x1676_2004;
pub const SDL_AUDIO_S16LE: u32 = 0x8010;
pub const SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK: u32 = 0xFFFF_FFFF;

pub const SDL_EVENT_QUIT: u32 = 0x100;
pub const SDL_EVENT_WINDOW_RESIZED: u32 = 0x206;
pub const SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED: u32 = 0x207;
pub const SDL_EVENT_WINDOW_FOCUS_GAINED: u32 = 0x20E;
pub const SDL_EVENT_WINDOW_CLOSE_REQUESTED: u32 = 0x210;
pub const SDL_EVENT_WINDOW_DESTROYED: u32 = 0x219;
pub const SDL_EVENT_KEY_DOWN: u32 = 0x300;
pub const SDL_EVENT_KEY_UP: u32 = 0x301;
pub const SDL_EVENT_TEXT_INPUT: u32 = 0x303;
pub const SDL_EVENT_MOUSE_MOTION: u32 = 0x400;
pub const SDL_EVENT_MOUSE_BUTTON_DOWN: u32 = 0x401;
pub const SDL_EVENT_MOUSE_BUTTON_UP: u32 = 0x402;
pub const SDL_EVENT_MOUSE_WHEEL: u32 = 0x403;

pub const SDL_BUTTON_LEFT: u32 = 1;
pub const SDL_BUTTON_MIDDLE: u32 = 2;
pub const SDL_BUTTON_RIGHT: u32 = 3;
pub const SDL_PEEKEVENT: c_int = 1;

pub const SDLK_UNKNOWN: u32 = 0;
pub const SDLK_RETURN: u32 = 0x0D;
pub const SDLK_ESCAPE: u32 = 0x1B;
pub const SDLK_SPACE: u32 = 0x20;
pub const SDLK_LEFT: u32 = 0x4000_0050;
pub const SDLK_RIGHT: u32 = 0x4000_004F;
pub const SDLK_DOWN: u32 = 0x4000_0051;
pub const SDLK_UP: u32 = 0x4000_0052;
pub const SDLK_F1: u32 = 0x4000_003A;
pub const SDLK_F2: u32 = 0x4000_003B;
pub const SDLK_F3: u32 = 0x4000_003C;
pub const SDLK_F4: u32 = 0x4000_003D;
pub const SDLK_F5: u32 = 0x4000_003E;
pub const SDLK_F6: u32 = 0x4000_003F;
pub const SDLK_F7: u32 = 0x4000_0040;
pub const SDLK_F8: u32 = 0x4000_0041;
pub const SDLK_F9: u32 = 0x4000_0042;
pub const SDLK_F10: u32 = 0x4000_0043;
pub const SDLK_F11: u32 = 0x4000_0044;
pub const SDLK_F12: u32 = 0x4000_0045;
pub const SDLK_INSERT: u32 = 0x4000_0049;
pub const SDLK_HOME: u32 = 0x4000_004A;
pub const SDLK_PAGEUP: u32 = 0x4000_004B;
pub const SDLK_PAGEDOWN: u32 = 0x4000_004E;
pub const SDLK_LCTRL: u32 = 0x4000_00E0;
pub const SDLK_LSHIFT: u32 = 0x4000_00E1;
pub const SDLK_RCTRL: u32 = 0x4000_00E4;
pub const SDLK_RSHIFT: u32 = 0x4000_00E5;
pub const SDLK_TAB: u32 = 0x09;
pub const SDLK_BACKSPACE: u32 = 0x08;
pub const SDLK_DELETE: u32 = 0x7F;
pub const SDLK_A: u32 = 0x61;
pub const SDLK_S: u32 = 0x73;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdlError {
    Unavailable(String),
    Runtime(String),
}

impl fmt::Display for SdlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SdlError::Unavailable(m) | SdlError::Runtime(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for SdlError {}

impl From<SdlError> for crate::binary::KaguyaError {
    fn from(value: SdlError) -> Self {
        crate::binary::KaguyaError::Value(value.to_string())
    }
}

pub type SdlResult<T> = Result<T, SdlError>;

pub fn runtime_error(message: impl Into<String>) -> SdlError {
    SdlError::Runtime(message.into())
}

#[derive(Debug, Clone, PartialEq)]
pub struct InputEvent {
    pub kind: String,
    pub key: Option<u32>,
    pub scancode: Option<u32>,
    pub repeat: bool,
    pub button: Option<u32>,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub xrel: Option<f32>,
    pub yrel: Option<f32>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub raw_type: Option<u32>,
    pub text: Option<String>,
}

impl Default for InputEvent {
    fn default() -> Self {
        Self {
            kind: String::new(),
            key: None,
            scancode: None,
            repeat: false,
            button: None,
            x: None,
            y: None,
            xrel: None,
            yrel: None,
            width: None,
            height: None,
            raw_type: None,
            text: None,
        }
    }
}

impl InputEvent {
    pub fn quit() -> Self {
        Self {
            kind: "quit".into(),
            ..Self::default()
        }
    }
    pub fn keydown(key: u32) -> Self {
        Self {
            kind: "keydown".into(),
            key: Some(key),
            ..Self::default()
        }
    }
    pub fn keyup(key: u32) -> Self {
        Self {
            kind: "keyup".into(),
            key: Some(key),
            ..Self::default()
        }
    }
    pub fn keydown_full(key: u32, scancode: u32, repeat: bool, raw_type: u32) -> Self {
        Self {
            kind: "keydown".into(),
            key: Some(key),
            scancode: Some(scancode),
            repeat,
            raw_type: Some(raw_type),
            ..Self::default()
        }
    }
    pub fn keyup_full(key: u32, scancode: u32, repeat: bool, raw_type: u32) -> Self {
        Self {
            kind: "keyup".into(),
            key: Some(key),
            scancode: Some(scancode),
            repeat,
            raw_type: Some(raw_type),
            ..Self::default()
        }
    }
    pub fn text_input(text: impl Into<String>) -> Self {
        Self {
            kind: "textinput".into(),
            text: Some(text.into()),
            ..Self::default()
        }
    }
    pub fn mouse_motion(x: f32, y: f32, xrel: f32, yrel: f32, raw_type: Option<u32>) -> Self {
        Self {
            kind: "mousemotion".into(),
            x: Some(x),
            y: Some(y),
            xrel: Some(xrel),
            yrel: Some(yrel),
            raw_type,
            ..Self::default()
        }
    }
    pub fn mouse_button(down: bool, button: u32, x: f32, y: f32, raw_type: Option<u32>) -> Self {
        Self {
            kind: if down {
                "mousebuttondown".into()
            } else {
                "mousebuttonup".into()
            },
            button: Some(button),
            x: Some(x),
            y: Some(y),
            raw_type,
            ..Self::default()
        }
    }
    pub fn mouse_wheel(x: f32, y: f32, dx: f32, dy: f32) -> Self {
        Self {
            kind: "mousewheel".into(),
            x: Some(x),
            y: Some(y),
            xrel: Some(dx),
            yrel: Some(dy),
            raw_type: Some(SDL_EVENT_MOUSE_WHEEL),
            ..Self::default()
        }
    }
    pub fn window_resize(width: i32, height: i32, raw_type: Option<u32>) -> Self {
        Self {
            kind: "windowresize".into(),
            width: Some(width),
            height: Some(height),
            raw_type,
            ..Self::default()
        }
    }
}

// -- raw SDL3 ABI structures ------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SdlAudioSpec {
    pub format: u32,
    pub channels: c_int,
    pub freq: c_int,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SdlFRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SdlRect {
    pub x: c_int,
    pub y: c_int,
    pub w: c_int,
    pub h: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SdlQuitEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SdlWindowEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub data1: i32,
    pub data2: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SdlKeyboardEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub which: u32,
    pub scancode: i32,
    pub key: u32,
    pub mod_: u32,
    pub raw: u16,
    pub down: bool,
    pub repeat: bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SdlMouseMotionEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub which: u32,
    pub state: u32,
    pub x: f32,
    pub y: f32,
    pub xrel: f32,
    pub yrel: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SdlMouseButtonEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub which: u32,
    pub button: u8,
    pub down: bool,
    pub clicks: u8,
    pub padding: u8,
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SdlMouseWheelEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub which: u32,
    pub x: f32,
    pub y: f32,
    pub direction: c_int,
    pub mouse_x: f32,
    pub mouse_y: f32,
    pub integer_x: i32,
    pub integer_y: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SdlTextInputEvent {
    pub type_: u32,
    pub reserved: u32,
    pub timestamp: u64,
    pub window_id: u32,
    pub text: [c_char; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union SdlEvent {
    pub type_: u32,
    pub common: SdlQuitEvent,
    pub quit: SdlQuitEvent,
    pub window: SdlWindowEvent,
    pub key: SdlKeyboardEvent,
    pub text_input: SdlTextInputEvent,
    pub motion: SdlMouseMotionEvent,
    pub button: SdlMouseButtonEvent,
    pub wheel: SdlMouseWheelEvent,
    pub padding: [u8; 128],
}

impl Default for SdlEvent {
    fn default() -> Self {
        Self {
            padding: [0u8; 128],
        }
    }
}

// SDL3 ABI layout assertions (x86_64/aarch64 LP64 Linux). These catch field
// order/padding mistakes against the C headers at compile time.
const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<SdlQuitEvent>() == 16);
    assert!(offset_of!(SdlQuitEvent, timestamp) == 8);

    assert!(size_of::<SdlWindowEvent>() == 32);
    assert!(offset_of!(SdlWindowEvent, timestamp) == 8);
    assert!(offset_of!(SdlWindowEvent, window_id) == 16);
    assert!(offset_of!(SdlWindowEvent, data1) == 20);
    assert!(offset_of!(SdlWindowEvent, data2) == 24);

    assert!(size_of::<SdlKeyboardEvent>() == 40);
    assert!(offset_of!(SdlKeyboardEvent, timestamp) == 8);
    assert!(offset_of!(SdlKeyboardEvent, window_id) == 16);
    assert!(offset_of!(SdlKeyboardEvent, which) == 20);
    assert!(offset_of!(SdlKeyboardEvent, scancode) == 24);
    assert!(offset_of!(SdlKeyboardEvent, key) == 28);
    assert!(offset_of!(SdlKeyboardEvent, mod_) == 32);
    assert!(offset_of!(SdlKeyboardEvent, raw) == 36);
    assert!(offset_of!(SdlKeyboardEvent, down) == 38);
    assert!(offset_of!(SdlKeyboardEvent, repeat) == 39);

    assert!(size_of::<SdlMouseMotionEvent>() == 48);
    assert!(offset_of!(SdlMouseMotionEvent, timestamp) == 8);
    assert!(offset_of!(SdlMouseMotionEvent, window_id) == 16);
    assert!(offset_of!(SdlMouseMotionEvent, which) == 20);
    assert!(offset_of!(SdlMouseMotionEvent, state) == 24);
    assert!(offset_of!(SdlMouseMotionEvent, x) == 28);
    assert!(offset_of!(SdlMouseMotionEvent, y) == 32);
    assert!(offset_of!(SdlMouseMotionEvent, xrel) == 36);
    assert!(offset_of!(SdlMouseMotionEvent, yrel) == 40);

    assert!(size_of::<SdlMouseButtonEvent>() == 40);
    assert!(offset_of!(SdlMouseButtonEvent, timestamp) == 8);
    assert!(offset_of!(SdlMouseButtonEvent, window_id) == 16);
    assert!(offset_of!(SdlMouseButtonEvent, which) == 20);
    assert!(offset_of!(SdlMouseButtonEvent, button) == 24);
    assert!(offset_of!(SdlMouseButtonEvent, down) == 25);
    assert!(offset_of!(SdlMouseButtonEvent, clicks) == 26);
    assert!(offset_of!(SdlMouseButtonEvent, padding) == 27);
    assert!(offset_of!(SdlMouseButtonEvent, x) == 28);
    assert!(offset_of!(SdlMouseButtonEvent, y) == 32);

    assert!(size_of::<SdlMouseWheelEvent>() == 56);
    assert!(offset_of!(SdlMouseWheelEvent, timestamp) == 8);
    assert!(offset_of!(SdlMouseWheelEvent, window_id) == 16);
    assert!(offset_of!(SdlMouseWheelEvent, which) == 20);
    assert!(offset_of!(SdlMouseWheelEvent, x) == 24);
    assert!(offset_of!(SdlMouseWheelEvent, y) == 28);
    assert!(offset_of!(SdlMouseWheelEvent, direction) == 32);
    assert!(offset_of!(SdlMouseWheelEvent, mouse_x) == 36);
    assert!(offset_of!(SdlMouseWheelEvent, mouse_y) == 40);
    assert!(offset_of!(SdlMouseWheelEvent, integer_x) == 44);
    assert!(offset_of!(SdlMouseWheelEvent, integer_y) == 48);

    assert!(size_of::<SdlTextInputEvent>() == 56);
    assert!(offset_of!(SdlTextInputEvent, timestamp) == 8);
    assert!(offset_of!(SdlTextInputEvent, window_id) == 16);
    assert!(offset_of!(SdlTextInputEvent, text) == 20);

    assert!(size_of::<SdlEvent>() == 128);
    assert!(offset_of!(SdlEvent, quit) == 0);
    assert!(offset_of!(SdlEvent, window) == 0);
    assert!(offset_of!(SdlEvent, key) == 0);
    assert!(offset_of!(SdlEvent, text_input) == 0);
    assert!(offset_of!(SdlEvent, motion) == 0);
    assert!(offset_of!(SdlEvent, button) == 0);
    assert!(offset_of!(SdlEvent, wheel) == 0);
};

fn raw_event_type(event: &SdlEvent) -> u32 {
    unsafe { event.type_ }
}

pub fn translate_sdl_event(event: &SdlEvent) -> Option<InputEvent> {
    let raw_type = raw_event_type(event);
    if matches!(
        raw_type,
        SDL_EVENT_QUIT | SDL_EVENT_WINDOW_CLOSE_REQUESTED | SDL_EVENT_WINDOW_DESTROYED
    ) {
        return Some(InputEvent {
            kind: "quit".into(),
            raw_type: Some(raw_type),
            ..InputEvent::default()
        });
    }
    if raw_type == SDL_EVENT_KEY_DOWN || raw_type == SDL_EVENT_KEY_UP {
        let key = unsafe { event.key };
        let kind = if raw_type == SDL_EVENT_KEY_DOWN {
            "keydown"
        } else {
            "keyup"
        };
        return Some(InputEvent {
            kind: kind.into(),
            key: Some(key.key),
            scancode: Some(key.scancode.max(0) as u32),
            repeat: key.repeat,
            raw_type: Some(raw_type),
            ..InputEvent::default()
        });
    }
    if raw_type == SDL_EVENT_TEXT_INPUT {
        let input = unsafe { event.text_input };
        let mut bytes = Vec::new();
        for byte in input.text.iter() {
            if *byte == 0 {
                break;
            }
            bytes.push(*byte as u8);
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        return Some(InputEvent {
            kind: "textinput".into(),
            text: Some(text),
            raw_type: Some(raw_type),
            ..InputEvent::default()
        });
    }
    if raw_type == SDL_EVENT_MOUSE_MOTION {
        let motion = unsafe { event.motion };
        return Some(InputEvent {
            kind: "mousemotion".into(),
            x: Some(motion.x),
            y: Some(motion.y),
            xrel: Some(motion.xrel),
            yrel: Some(motion.yrel),
            raw_type: Some(raw_type),
            ..InputEvent::default()
        });
    }
    if raw_type == SDL_EVENT_MOUSE_BUTTON_DOWN || raw_type == SDL_EVENT_MOUSE_BUTTON_UP {
        let button = unsafe { event.button };
        return Some(InputEvent {
            kind: if raw_type == SDL_EVENT_MOUSE_BUTTON_DOWN {
                "mousebuttondown".into()
            } else {
                "mousebuttonup".into()
            },
            button: Some(u32::from(button.button)),
            x: Some(button.x),
            y: Some(button.y),
            raw_type: Some(raw_type),
            ..InputEvent::default()
        });
    }
    if raw_type == SDL_EVENT_MOUSE_WHEEL {
        let wheel = unsafe { event.wheel };
        return Some(InputEvent {
            kind: "mousewheel".into(),
            // SDL3 wheel x/y are scroll deltas; cursor coordinates come from
            // mouse_x/mouse_y (with integer_x/integer_y available in ABI).
            x: Some(wheel.mouse_x),
            y: Some(wheel.mouse_y),
            xrel: Some(wheel.x),
            yrel: Some(wheel.y),
            raw_type: Some(raw_type),
            ..InputEvent::default()
        });
    }
    if raw_type == SDL_EVENT_WINDOW_RESIZED || raw_type == SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED {
        let window = unsafe { event.window };
        if window.data1 > 0 && window.data2 > 0 {
            return Some(InputEvent {
                kind: "windowresize".into(),
                width: Some(window.data1),
                height: Some(window.data2),
                raw_type: Some(raw_type),
                ..InputEvent::default()
            });
        }
    }
    None
}

// -- backend abstraction ----------------------------------------------------

pub trait SdlBackend {
    fn backend_name(&self) -> &str;
    fn init(&mut self) -> SdlResult<()>;
    fn close(&mut self);
    fn create_window(&mut self, title: &str, width: i32, height: i32, flags: u32) -> SdlResult<()>;
    fn create_renderer(&mut self) -> SdlResult<()>;
    fn create_streaming_texture(&mut self, width: i32, height: i32) -> SdlResult<()>;
    fn destroy_texture(&mut self);
    fn texture_size(&self) -> (i32, i32);
    fn update_texture(&mut self, rgba: &[u8], pitch: i32) -> SdlResult<()>;
    fn render_clear(&mut self, color: [u8; 4]) -> SdlResult<()>;
    fn render_copy(&mut self, dst: (f32, f32, f32, f32)) -> SdlResult<()>;
    fn render_present(&mut self) -> SdlResult<()>;
    fn poll_events(&mut self) -> Vec<InputEvent>;
    fn peek_events(&mut self, max_events: usize) -> Vec<InputEvent>;
    fn get_surface_size(&mut self) -> (i32, i32);
    fn get_window_size(&mut self) -> (i32, i32);
    fn set_window_size(&mut self, width: i32, height: i32) -> SdlResult<()>;
    fn set_fullscreen(&mut self, enabled: bool) -> SdlResult<bool>;
    /// The system's own error box, for when the game's window cannot be used.
    fn show_message_box(&mut self, _title: &str, _text: &str) -> SdlResult<()> {
        Err(runtime_error("no system message box"))
    }
    fn toggle_fullscreen(&mut self) -> SdlResult<bool>;
    fn is_fullscreen(&self) -> bool;
    fn library_path(&self) -> String;

    fn init_audio(&mut self) -> SdlResult<()> {
        Err(runtime_error(format!(
            "{} does not expose audio stream APIs",
            self.backend_name()
        )))
    }
    fn open_audio_stream(&mut self, _freq: i32, _channels: i32) -> SdlResult<()> {
        Err(runtime_error(format!(
            "{} does not expose audio stream APIs",
            self.backend_name()
        )))
    }
    fn destroy_audio_stream(&mut self) -> SdlResult<()> {
        Ok(())
    }
    fn put_audio_stream_data(&mut self, _data: &[u8]) -> SdlResult<()> {
        Err(runtime_error("audio stream is unavailable"))
    }
    fn resume_audio_stream(&mut self) -> SdlResult<()> {
        Err(runtime_error("audio stream is unavailable"))
    }
    fn pause_audio_stream(&mut self) -> SdlResult<()> {
        Err(runtime_error("audio stream is unavailable"))
    }
    fn clear_audio_stream(&mut self) -> SdlResult<()> {
        Err(runtime_error("audio stream is unavailable"))
    }
    fn set_audio_stream_gain(&mut self, _gain: f32) -> SdlResult<()> {
        Err(runtime_error("audio stream is unavailable"))
    }
    fn get_audio_stream_queued(&mut self) -> SdlResult<i32> {
        Err(runtime_error("audio stream is unavailable"))
    }
}

/// Clonable handle shared between the interactive app and audio backend.
#[derive(Clone)]
pub struct Sdl {
    inner: Rc<RefCell<Box<dyn SdlBackend>>>,
}

impl Sdl {
    pub fn new<B: SdlBackend + 'static>(backend: B) -> Self {
        Self {
            inner: Rc::new(RefCell::new(Box::new(backend))),
        }
    }

    pub fn backend_name(&self) -> String {
        self.inner.borrow().backend_name().to_string()
    }
    pub fn library_path(&self) -> String {
        self.inner.borrow().library_path()
    }
    pub fn init(&self) -> SdlResult<()> {
        self.inner.borrow_mut().init()
    }
    pub fn close(&self) {
        self.inner.borrow_mut().close();
    }
    pub fn create_window(&self, title: &str, width: i32, height: i32, flags: u32) -> SdlResult<()> {
        self.inner
            .borrow_mut()
            .create_window(title, width, height, flags)
    }
    pub fn create_renderer(&self) -> SdlResult<()> {
        self.inner.borrow_mut().create_renderer()
    }
    pub fn create_streaming_texture(&self, width: i32, height: i32) -> SdlResult<()> {
        self.inner
            .borrow_mut()
            .create_streaming_texture(width, height)
    }
    pub fn destroy_texture(&self) {
        self.inner.borrow_mut().destroy_texture();
    }
    pub fn texture_size(&self) -> (i32, i32) {
        self.inner.borrow().texture_size()
    }
    pub fn update_texture(&self, rgba: &[u8], pitch: i32) -> SdlResult<()> {
        self.inner.borrow_mut().update_texture(rgba, pitch)
    }
    pub fn render_clear(&self, color: [u8; 4]) -> SdlResult<()> {
        self.inner.borrow_mut().render_clear(color)
    }
    pub fn render_copy(&self, dst: (f32, f32, f32, f32)) -> SdlResult<()> {
        self.inner.borrow_mut().render_copy(dst)
    }
    pub fn render_present(&self) -> SdlResult<()> {
        self.inner.borrow_mut().render_present()
    }
    pub fn poll_events(&self) -> Vec<InputEvent> {
        self.inner.borrow_mut().poll_events()
    }
    pub fn peek_events(&self, max_events: usize) -> Vec<InputEvent> {
        self.inner.borrow_mut().peek_events(max_events)
    }
    pub fn get_surface_size(&self) -> (i32, i32) {
        self.inner.borrow_mut().get_surface_size()
    }
    pub fn get_window_size(&self) -> (i32, i32) {
        self.inner.borrow_mut().get_window_size()
    }
    pub fn set_window_size(&self, width: i32, height: i32) -> SdlResult<()> {
        self.inner.borrow_mut().set_window_size(width, height)
    }
    pub fn show_message_box(&self, title: &str, text: &str) -> SdlResult<()> {
        self.inner.borrow_mut().show_message_box(title, text)
    }

    pub fn set_fullscreen(&self, enabled: bool) -> SdlResult<bool> {
        self.inner.borrow_mut().set_fullscreen(enabled)
    }
    pub fn toggle_fullscreen(&self) -> SdlResult<bool> {
        self.inner.borrow_mut().toggle_fullscreen()
    }
    pub fn is_fullscreen(&self) -> bool {
        self.inner.borrow().is_fullscreen()
    }
    pub fn init_audio(&self) -> SdlResult<()> {
        self.inner.borrow_mut().init_audio()
    }
    pub fn open_audio_stream(&self, freq: i32, channels: i32) -> SdlResult<()> {
        self.inner.borrow_mut().open_audio_stream(freq, channels)
    }
    pub fn destroy_audio_stream(&self) -> SdlResult<()> {
        self.inner.borrow_mut().destroy_audio_stream()
    }
    pub fn put_audio_stream_data(&self, data: &[u8]) -> SdlResult<()> {
        self.inner.borrow_mut().put_audio_stream_data(data)
    }
    pub fn resume_audio_stream(&self) -> SdlResult<()> {
        self.inner.borrow_mut().resume_audio_stream()
    }
    pub fn pause_audio_stream(&self) -> SdlResult<()> {
        self.inner.borrow_mut().pause_audio_stream()
    }
    pub fn clear_audio_stream(&self) -> SdlResult<()> {
        self.inner.borrow_mut().clear_audio_stream()
    }
    pub fn set_audio_stream_gain(&self, gain: f32) -> SdlResult<()> {
        self.inner.borrow_mut().set_audio_stream_gain(gain)
    }
    pub fn get_audio_stream_queued(&self) -> SdlResult<i32> {
        self.inner.borrow_mut().get_audio_stream_queued()
    }
}

// -- dynamic SDL3 backend ---------------------------------------------------

pub struct SDL3 {
    library: Library,
    pub library_path: String,
    initialized: bool,
    audio_initialized: bool,
    window: *mut c_void,
    renderer: *mut c_void,
    texture: *mut c_void,
    texture_width: i32,
    texture_height: i32,
    window_size: (i32, i32),
    fullscreen: bool,
    audio_stream: *mut c_void,
    audio_spec: SdlAudioSpec,
}

impl SDL3 {
    pub fn load(library_path: Option<&str>) -> SdlResult<Self> {
        let env_value = std::env::var(LIBRARY_ENV).ok();
        let (candidates, source): (Vec<String>, String) =
            if let Some(explicit) = library_path.filter(|s| !s.is_empty()) {
                (vec![explicit.to_string()], "path".into())
            } else if let Some(env_value) = env_value.filter(|s| !s.is_empty()) {
                (vec![env_value], format!("${LIBRARY_ENV}"))
            } else {
                (
                    DEFAULT_LIBRARY_NAMES
                        .iter()
                        .map(|s| s.to_string())
                        .collect(),
                    "default search".into(),
                )
            };
        let mut errors = Vec::new();
        for candidate in &candidates {
            match unsafe { Library::new(candidate) } {
                Ok(library) => {
                    // Verify core symbols before accepting the library.
                    let required: [&[u8]; 10] = [
                        b"SDL_Init\0",
                        b"SDL_Quit\0",
                        b"SDL_GetError\0",
                        b"SDL_CreateWindow\0",
                        b"SDL_DestroyWindow\0",
                        b"SDL_CreateRenderer\0",
                        b"SDL_DestroyRenderer\0",
                        b"SDL_CreateTexture\0",
                        b"SDL_DestroyTexture\0",
                        b"SDL_PollEvent\0",
                    ];
                    let mut missing = None;
                    for symbol in required {
                        if unsafe { library.get::<*const c_void>(symbol) }.is_err() {
                            missing = Some(
                                String::from_utf8_lossy(&symbol[..symbol.len() - 1]).into_owned(),
                            );
                            break;
                        }
                    }
                    if let Some(symbol) = missing {
                        errors.push(format!("{candidate}: missing symbol {symbol}"));
                        continue;
                    }
                    return Ok(Self {
                        library,
                        library_path: candidate.clone(),
                        initialized: false,
                        audio_initialized: false,
                        window: std::ptr::null_mut(),
                        renderer: std::ptr::null_mut(),
                        texture: std::ptr::null_mut(),
                        texture_width: 0,
                        texture_height: 0,
                        window_size: (0, 0),
                        fullscreen: false,
                        audio_stream: std::ptr::null_mut(),
                        audio_spec: SdlAudioSpec {
                            format: SDL_AUDIO_S16LE,
                            channels: 2,
                            freq: DEFAULT_RATE,
                        },
                    });
                }
                Err(exc) => errors.push(format!("{candidate}: {exc}")),
            }
        }
        let detail = if errors.is_empty() {
            "no candidates".to_string()
        } else {
            errors.join("; ")
        };
        Err(SdlError::Unavailable(format!(
            "could not load SDL3 library ({source}); tried {detail}. Install libSDL3.so.0, pass --sdl-library PATH, or set {LIBRARY_ENV}."
        )))
    }

    fn get_cstr(&self, name: &[u8]) -> SdlResult<*const c_char> {
        let symbol = unsafe {
            self.library
                .get::<unsafe extern "C" fn() -> *const c_char>(name)
        }
        .map_err(|_| {
            runtime_error(format!(
                "missing SDL3 symbol {}",
                String::from_utf8_lossy(&name[..name.len() - 1])
            ))
        })?;
        Ok(unsafe { symbol() })
    }

    fn get_error(&self) -> String {
        match self.get_cstr(b"SDL_GetError\0") {
            Ok(ptr) if !ptr.is_null() => unsafe {
                CStr::from_ptr(ptr).to_string_lossy().into_owned()
            },
            _ => String::new(),
        }
    }

    fn check_bool(&self, value: bool, action: &str) -> SdlResult<()> {
        if value {
            Ok(())
        } else {
            let message = self.get_error();
            Err(runtime_error(format!(
                "{action} failed: {}",
                if message.is_empty() {
                    "unknown SDL error"
                } else {
                    &message
                }
            )))
        }
    }
}

const DEFAULT_RATE: c_int = 48_000;

impl SdlBackend for SDL3 {
    fn backend_name(&self) -> &str {
        "sdl3"
    }
    fn library_path(&self) -> String {
        self.library_path.clone()
    }

    fn init(&mut self) -> SdlResult<()> {
        if self.initialized {
            return Ok(());
        }
        let symbol = unsafe {
            self.library
                .get::<unsafe extern "C" fn(u32) -> bool>(b"SDL_Init\0")
        }
        .map_err(|_| runtime_error("loaded SDL3 library is missing symbol SDL_Init"))?;
        let result = unsafe { symbol(SDL_INIT_VIDEO | SDL_INIT_EVENTS) };
        self.check_bool(result, "SDL_Init(VIDEO|EVENTS)")?;
        self.initialized = true;
        Ok(())
    }

    fn close(&mut self) {
        if self.texture != std::ptr::null_mut() {
            self.destroy_texture();
        }
        if self.renderer != std::ptr::null_mut() {
            if let Ok(symbol) = unsafe {
                self.library
                    .get::<unsafe extern "C" fn(*mut c_void)>(b"SDL_DestroyRenderer\0")
            } {
                unsafe { symbol(self.renderer) };
            }
            self.renderer = std::ptr::null_mut();
        }
        if self.window != std::ptr::null_mut() {
            if let Ok(symbol) = unsafe {
                self.library
                    .get::<unsafe extern "C" fn(*mut c_void)>(b"SDL_DestroyWindow\0")
            } {
                unsafe { symbol(self.window) };
            }
            self.window = std::ptr::null_mut();
        }
        let _ = self.destroy_audio_stream();
        if self.audio_initialized {
            if let Ok(symbol) = unsafe {
                self.library
                    .get::<unsafe extern "C" fn(u32)>(b"SDL_QuitSubSystem\0")
            } {
                unsafe { symbol(SDL_INIT_AUDIO) };
            }
            self.audio_initialized = false;
        }
        if self.initialized {
            if let Ok(symbol) = unsafe { self.library.get::<unsafe extern "C" fn()>(b"SDL_Quit\0") }
            {
                unsafe { symbol() };
            }
            self.initialized = false;
        }
    }

    fn create_window(&mut self, title: &str, width: i32, height: i32, flags: u32) -> SdlResult<()> {
        let width = width.max(1);
        let height = height.max(1);
        let c_title =
            CString::new(title).map_err(|_| runtime_error("window title contains NUL"))?;
        let symbol = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*const c_char, c_int, c_int, u32) -> *mut c_void>(
                    b"SDL_CreateWindow\0",
                )
        }
        .map_err(|_| runtime_error("missing SDL_CreateWindow symbol"))?;
        let handle = unsafe { symbol(c_title.as_ptr(), width, height, flags) };
        if handle.is_null() {
            let message = self.get_error();
            return Err(runtime_error(format!(
                "SDL_CreateWindow failed: {}",
                if message.is_empty() {
                    "SDL_CreateWindow returned NULL"
                } else {
                    &message
                }
            )));
        }
        self.window = handle;
        self.window_size = (width, height);
        Ok(())
    }

    fn create_renderer(&mut self) -> SdlResult<()> {
        if self.window.is_null() {
            return Err(runtime_error("SDL_CreateRenderer requires a window"));
        }
        let symbol = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>(
                    b"SDL_CreateRenderer\0",
                )
        }
        .map_err(|_| runtime_error("missing SDL_CreateRenderer symbol"))?;
        let handle = unsafe { symbol(self.window, std::ptr::null()) };
        if handle.is_null() {
            let message = self.get_error();
            return Err(runtime_error(format!(
                "SDL_CreateRenderer failed: {}",
                if message.is_empty() {
                    "SDL_CreateRenderer returned NULL"
                } else {
                    &message
                }
            )));
        }
        self.renderer = handle;
        Ok(())
    }

    fn create_streaming_texture(&mut self, width: i32, height: i32) -> SdlResult<()> {
        if self.renderer.is_null() {
            return Err(runtime_error("SDL_CreateTexture requires a renderer"));
        }
        let width = width.max(1);
        let height = height.max(1);
        let symbol = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void, u32, c_int, c_int, c_int) -> *mut c_void>(
                    b"SDL_CreateTexture\0",
                )
        }
        .map_err(|_| runtime_error("missing SDL_CreateTexture symbol"))?;
        let handle = unsafe {
            symbol(
                self.renderer,
                SDL_PIXELFORMAT_RGBA32,
                SDL_TEXTUREACCESS_STREAMING,
                width,
                height,
            )
        };
        if handle.is_null() {
            let message = self.get_error();
            return Err(runtime_error(format!(
                "SDL_CreateTexture failed: {}",
                if message.is_empty() {
                    "SDL_CreateTexture returned NULL"
                } else {
                    &message
                }
            )));
        }
        self.texture = handle;
        self.texture_width = width;
        self.texture_height = height;
        Ok(())
    }

    fn destroy_texture(&mut self) {
        if self.texture != std::ptr::null_mut() {
            if let Ok(symbol) = unsafe {
                self.library
                    .get::<unsafe extern "C" fn(*mut c_void)>(b"SDL_DestroyTexture\0")
            } {
                unsafe { symbol(self.texture) };
            }
            self.texture = std::ptr::null_mut();
        }
    }

    fn texture_size(&self) -> (i32, i32) {
        (self.texture_width, self.texture_height)
    }

    fn update_texture(&mut self, rgba: &[u8], pitch: i32) -> SdlResult<()> {
        if self.texture.is_null() {
            return Err(runtime_error("SDL_UpdateTexture requires a texture"));
        }
        let symbol = unsafe {
            self.library.get::<unsafe extern "C" fn(
                *mut c_void,
                *const SdlRect,
                *const c_void,
                c_int,
            ) -> bool>(b"SDL_UpdateTexture\0")
        }
        .map_err(|_| runtime_error("missing SDL_UpdateTexture symbol"))?;
        let result = unsafe {
            symbol(
                self.texture,
                std::ptr::null(),
                rgba.as_ptr().cast::<c_void>(),
                pitch,
            )
        };
        self.check_bool(result, "SDL_UpdateTexture")
    }

    fn render_clear(&mut self, color: [u8; 4]) -> SdlResult<()> {
        if self.renderer.is_null() {
            return Err(runtime_error("SDL_RenderClear requires a renderer"));
        }
        if let Ok(symbol) = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void, u8, u8, u8, u8) -> bool>(
                    b"SDL_SetRenderDrawColor\0",
                )
        } {
            let result = unsafe { symbol(self.renderer, color[0], color[1], color[2], color[3]) };
            self.check_bool(result, "SDL_SetRenderDrawColor")?;
        }
        let clear = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void) -> bool>(b"SDL_RenderClear\0")
        }
        .map_err(|_| runtime_error("missing SDL_RenderClear symbol"))?;
        let result = unsafe { clear(self.renderer) };
        self.check_bool(result, "SDL_RenderClear")
    }

    fn render_copy(&mut self, dst: (f32, f32, f32, f32)) -> SdlResult<()> {
        if self.renderer.is_null() {
            return Err(runtime_error("SDL_RenderTexture requires a renderer"));
        }
        if self.texture.is_null() {
            return Err(runtime_error("SDL_RenderTexture requires a texture"));
        }
        let rect = SdlFRect {
            x: dst.0,
            y: dst.1,
            w: dst.2,
            h: dst.3,
        };
        if let Ok(symbol) = unsafe {
            self.library.get::<unsafe extern "C" fn(
                *mut c_void,
                *mut c_void,
                *const SdlFRect,
                *const SdlFRect,
            ) -> bool>(b"SDL_RenderTexture\0")
        } {
            let result = unsafe { symbol(self.renderer, self.texture, std::ptr::null(), &rect) };
            return self.check_bool(result, "SDL_RenderTexture");
        }
        if let Ok(symbol) = unsafe {
            self.library.get::<unsafe extern "C" fn(
                *mut c_void,
                *mut c_void,
                *const SdlRect,
                *const SdlRect,
            ) -> c_int>(b"SDL_RenderCopy\0")
        } {
            let rect_i = SdlRect {
                x: dst.0.round() as c_int,
                y: dst.1.round() as c_int,
                w: dst.2.round() as c_int,
                h: dst.3.round() as c_int,
            };
            let result = unsafe { symbol(self.renderer, self.texture, std::ptr::null(), &rect_i) };
            if result == 0 || result == 1 {
                return Ok(());
            }
            let message = self.get_error();
            return Err(runtime_error(format!(
                "SDL_RenderCopy failed: {}",
                if message.is_empty() {
                    "unknown SDL error"
                } else {
                    &message
                }
            )));
        }
        Err(runtime_error(
            "loaded SDL3 library exposes neither SDL_RenderTexture nor SDL_RenderCopy",
        ))
    }

    fn render_present(&mut self) -> SdlResult<()> {
        if self.renderer.is_null() {
            return Err(runtime_error("SDL_RenderPresent requires a renderer"));
        }
        let symbol = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void)>(b"SDL_RenderPresent\0")
        }
        .map_err(|_| runtime_error("missing SDL_RenderPresent symbol"))?;
        unsafe { symbol(self.renderer) };
        Ok(())
    }

    fn poll_events(&mut self) -> Vec<InputEvent> {
        let mut events = Vec::new();
        if !self.initialized {
            return events;
        }
        let symbol = match unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut SdlEvent) -> bool>(b"SDL_PollEvent\0")
        } {
            Ok(symbol) => symbol,
            Err(_) => return events,
        };
        loop {
            let mut raw = SdlEvent::default();
            let has_event = unsafe { symbol(&mut raw) };
            if !has_event {
                break;
            }
            if let Some(translated) = translate_sdl_event(&raw) {
                events.push(translated);
            }
        }
        events
    }

    fn peek_events(&mut self, max_events: usize) -> Vec<InputEvent> {
        let mut out = Vec::new();
        if !self.initialized || max_events == 0 {
            return out;
        }
        let symbol = match unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut SdlEvent, c_int, c_int, u32, u32) -> c_int>(
                    b"SDL_PeepEvents\0",
                )
        } {
            Ok(symbol) => symbol,
            Err(_) => return out,
        };
        let mut raw: Vec<SdlEvent> = vec![SdlEvent::default(); max_events];
        let got = unsafe {
            symbol(
                raw.as_mut_ptr(),
                max_events as c_int,
                SDL_PEEKEVENT,
                0,
                u32::MAX,
            )
        };
        if got <= 0 {
            return out;
        }
        for event in raw.iter().take(got as usize) {
            if let Some(translated) = translate_sdl_event(event) {
                out.push(translated);
            }
        }
        out
    }

    fn get_window_size(&mut self) -> (i32, i32) {
        if self.window.is_null() {
            return self.window_size;
        }
        if let Ok(symbol) = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int) -> bool>(
                    b"SDL_GetWindowSize\0",
                )
        } {
            let mut width = 0;
            let mut height = 0;
            let _ = unsafe { symbol(self.window, &mut width, &mut height) };
            if width > 0 && height > 0 {
                self.window_size = (width, height);
            }
        }
        self.window_size
    }

    fn get_surface_size(&mut self) -> (i32, i32) {
        if self.window.is_null() {
            return self.window_size;
        }
        if let Ok(symbol) = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int) -> bool>(
                    b"SDL_GetWindowSizeInPixels\0",
                )
        } {
            let mut width = 0;
            let mut height = 0;
            let _ = unsafe { symbol(self.window, &mut width, &mut height) };
            if width > 0 && height > 0 {
                return (width, height);
            }
        }
        self.get_window_size()
    }

    fn set_window_size(&mut self, width: i32, height: i32) -> SdlResult<()> {
        if self.window.is_null() {
            return Err(runtime_error("SDL_SetWindowSize requires a window"));
        }
        let width = width.max(1);
        let height = height.max(1);
        if let Ok(symbol) = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void, c_int, c_int) -> bool>(
                    b"SDL_SetWindowSize\0",
                )
        } {
            let result = unsafe { symbol(self.window, width, height) };
            self.check_bool(result, "SDL_SetWindowSize")?;
        }
        self.window_size = (width, height);
        Ok(())
    }

    fn show_message_box(&mut self, title: &str, text: &str) -> SdlResult<()> {
        const ERROR_BOX: u32 = 0x10;
        let title = CString::new(title.replace('\0', "")).unwrap_or_default();
        let text = CString::new(text.replace('\0', "")).unwrap_or_default();
        let symbol = unsafe {
            self.library.get::<unsafe extern "C" fn(
                u32,
                *const std::ffi::c_char,
                *const std::ffi::c_char,
                *mut c_void,
            ) -> bool>(b"SDL_ShowSimpleMessageBox\0")
        }
        .map_err(|exc| runtime_error(exc.to_string()))?;
        let result = unsafe { symbol(ERROR_BOX, title.as_ptr(), text.as_ptr(), self.window) };
        self.check_bool(result, "SDL_ShowSimpleMessageBox")
    }

    fn set_fullscreen(&mut self, enabled: bool) -> SdlResult<bool> {
        if self.window.is_null() {
            return Err(runtime_error("SDL_SetWindowFullscreen requires a window"));
        }
        if let Ok(symbol) = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void, bool) -> bool>(
                    b"SDL_SetWindowFullscreen\0",
                )
        } {
            let result = unsafe { symbol(self.window, enabled) };
            self.check_bool(result, "SDL_SetWindowFullscreen")?;
            self.fullscreen = enabled;
        }
        Ok(self.fullscreen)
    }

    fn toggle_fullscreen(&mut self) -> SdlResult<bool> {
        self.set_fullscreen(!self.fullscreen)
    }

    fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }

    fn init_audio(&mut self) -> SdlResult<()> {
        if self.audio_initialized {
            return Ok(());
        }
        let symbol = unsafe {
            self.library
                .get::<unsafe extern "C" fn(u32) -> bool>(b"SDL_InitSubSystem\0")
        }
        .map_err(|_| {
            runtime_error(
                "loaded SDL3 library does not expose SDL_InitSubSystem; audio unavailable",
            )
        })?;
        let result = unsafe { symbol(SDL_INIT_AUDIO) };
        self.check_bool(result, "SDL_InitSubSystem(AUDIO)")?;
        self.audio_initialized = true;
        Ok(())
    }

    fn open_audio_stream(&mut self, freq: i32, channels: i32) -> SdlResult<()> {
        if !self.audio_initialized {
            self.init_audio()?;
        }
        let symbol = unsafe {
            self.library.get::<unsafe extern "C" fn(
                u32,
                *const SdlAudioSpec,
                *const c_void,
                *mut c_void,
            ) -> *mut c_void>(b"SDL_OpenAudioDeviceStream\0")
        }
        .map_err(|_| {
            runtime_error("loaded SDL3 library does not expose SDL_OpenAudioDeviceStream")
        })?;
        let spec = SdlAudioSpec {
            format: SDL_AUDIO_S16LE,
            channels,
            freq,
        };
        let handle = unsafe {
            symbol(
                SDL_AUDIO_DEVICE_DEFAULT_PLAYBACK,
                &spec,
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        };
        if handle.is_null() {
            let message = self.get_error();
            return Err(runtime_error(format!(
                "SDL_OpenAudioDeviceStream failed: {}",
                if message.is_empty() {
                    "SDL_OpenAudioDeviceStream returned NULL"
                } else {
                    &message
                }
            )));
        }
        self.audio_stream = handle;
        self.audio_spec = spec;
        Ok(())
    }

    fn destroy_audio_stream(&mut self) -> SdlResult<()> {
        if !self.audio_stream.is_null() {
            if let Ok(symbol) = unsafe {
                self.library
                    .get::<unsafe extern "C" fn(*mut c_void)>(b"SDL_DestroyAudioStream\0")
            } {
                unsafe { symbol(self.audio_stream) };
            }
            self.audio_stream = std::ptr::null_mut();
        }
        Ok(())
    }

    fn put_audio_stream_data(&mut self, data: &[u8]) -> SdlResult<()> {
        if self.audio_stream.is_null() {
            return Err(runtime_error(
                "SDL_PutAudioStreamData requires an audio stream",
            ));
        }
        if data.is_empty() {
            return Ok(());
        }
        let symbol = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void, *const c_void, c_int) -> bool>(
                    b"SDL_PutAudioStreamData\0",
                )
        }
        .map_err(|_| runtime_error("loaded SDL3 library does not expose SDL_PutAudioStreamData"))?;
        let result = unsafe {
            symbol(
                self.audio_stream,
                data.as_ptr().cast::<c_void>(),
                data.len() as c_int,
            )
        };
        self.check_bool(result, "SDL_PutAudioStreamData")
    }

    fn resume_audio_stream(&mut self) -> SdlResult<()> {
        if self.audio_stream.is_null() {
            return Err(runtime_error(
                "SDL_ResumeAudioStreamDevice requires an audio stream",
            ));
        }
        let symbol = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void) -> bool>(b"SDL_ResumeAudioStreamDevice\0")
        }
        .map_err(|_| {
            runtime_error("loaded SDL3 library does not expose SDL_ResumeAudioStreamDevice")
        })?;
        let result = unsafe { symbol(self.audio_stream) };
        self.check_bool(result, "SDL_ResumeAudioStreamDevice")
    }

    fn pause_audio_stream(&mut self) -> SdlResult<()> {
        if self.audio_stream.is_null() {
            return Err(runtime_error(
                "SDL_PauseAudioStreamDevice requires an audio stream",
            ));
        }
        let symbol = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void) -> bool>(b"SDL_PauseAudioStreamDevice\0")
        }
        .map_err(|_| {
            runtime_error("loaded SDL3 library does not expose SDL_PauseAudioStreamDevice")
        })?;
        let result = unsafe { symbol(self.audio_stream) };
        self.check_bool(result, "SDL_PauseAudioStreamDevice")
    }

    fn clear_audio_stream(&mut self) -> SdlResult<()> {
        if self.audio_stream.is_null() {
            return Ok(());
        }
        if let Ok(symbol) = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void) -> bool>(b"SDL_ClearAudioStream\0")
        } {
            let result = unsafe { symbol(self.audio_stream) };
            self.check_bool(result, "SDL_ClearAudioStream")?;
        }
        Ok(())
    }

    fn set_audio_stream_gain(&mut self, gain: f32) -> SdlResult<()> {
        if self.audio_stream.is_null() {
            return Ok(());
        }
        if let Ok(symbol) = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void, f32) -> bool>(b"SDL_SetAudioStreamGain\0")
        } {
            let result = unsafe { symbol(self.audio_stream, gain) };
            self.check_bool(result, "SDL_SetAudioStreamGain")?;
        }
        Ok(())
    }

    fn get_audio_stream_queued(&mut self) -> SdlResult<i32> {
        if self.audio_stream.is_null() {
            return Ok(0);
        }
        if let Ok(symbol) = unsafe {
            self.library
                .get::<unsafe extern "C" fn(*mut c_void) -> c_int>(b"SDL_GetAudioStreamQueued\0")
        } {
            return Ok(unsafe { symbol(self.audio_stream) });
        }
        Ok(0)
    }
}

// -- synthetic backend ------------------------------------------------------

#[derive(Debug)]
pub struct SyntheticState {
    pub window_size: (i32, i32),
    pub surface_size: (i32, i32),
    pub initialized: bool,
    pub closed: bool,
    pub fullscreen: bool,
    pub window: Option<i32>,
    pub renderer: Option<i32>,
    pub texture: Option<i32>,
    pub texture_size: (i32, i32),
    pub events: VecDeque<InputEvent>,
    pub calls: Vec<String>,
    pub last_error: String,
    pub present_calls: usize,
    pub last_rgba: Option<Vec<u8>>,
    pub last_pitch: Option<i32>,
    pub last_clear_color: Option<[u8; 4]>,
    pub last_dst_rect: Option<(f32, f32, f32, f32)>,
    pub last_src_rect: Option<(f32, f32, f32, f32)>,
    pub audio_initialized: bool,
    pub audio_stream: Option<i32>,
    pub audio_spec: Option<(u32, i32, i32)>,
    pub audio_bytes: Vec<u8>,
    pub audio_gain: f32,
    pub audio_paused: bool,
    pub audio_clear_count: usize,
}

#[derive(Clone)]
pub struct SyntheticControl {
    pub state: Rc<RefCell<SyntheticState>>,
}

impl SyntheticControl {
    pub fn push_event(&self, event: InputEvent) {
        self.state.borrow_mut().events.push_back(event);
    }
    pub fn set_window_size(&self, width: i32, height: i32) {
        let mut state = self.state.borrow_mut();
        state.window_size = (width, height);
        state.surface_size = (width, height);
    }
    pub fn present_calls(&self) -> usize {
        self.state.borrow().present_calls
    }
    pub fn closed(&self) -> bool {
        self.state.borrow().closed
    }
    pub fn calls(&self) -> Vec<String> {
        self.state.borrow().calls.clone()
    }
    pub fn audio_bytes(&self) -> Vec<u8> {
        self.state.borrow().audio_bytes.clone()
    }
    pub fn audio_gain(&self) -> f32 {
        self.state.borrow().audio_gain
    }
    pub fn last_dst_rect(&self) -> Option<(f32, f32, f32, f32)> {
        self.state.borrow().last_dst_rect
    }
    pub fn last_pitch(&self) -> Option<i32> {
        self.state.borrow().last_pitch
    }
    pub fn last_rgba(&self) -> Option<Vec<u8>> {
        self.state.borrow().last_rgba.clone()
    }
    pub fn last_clear_color(&self) -> Option<[u8; 4]> {
        self.state.borrow().last_clear_color
    }
}

pub struct SyntheticSDL3 {
    state: Rc<RefCell<SyntheticState>>,
}

impl SyntheticSDL3 {
    pub fn new(window_size: (i32, i32)) -> Self {
        let window_size = (window_size.0.max(1), window_size.1.max(1));
        Self {
            state: Rc::new(RefCell::new(SyntheticState {
                window_size,
                surface_size: window_size,
                initialized: false,
                closed: false,
                fullscreen: false,
                window: None,
                renderer: None,
                texture: None,
                texture_size: (0, 0),
                events: VecDeque::new(),
                calls: Vec::new(),
                last_error: String::new(),
                present_calls: 0,
                last_rgba: None,
                last_pitch: None,
                last_clear_color: None,
                last_dst_rect: None,
                last_src_rect: None,
                audio_initialized: false,
                audio_stream: None,
                audio_spec: None,
                audio_bytes: Vec::new(),
                audio_gain: 1.0,
                audio_paused: false,
                audio_clear_count: 0,
            })),
        }
    }

    pub fn control(&self) -> SyntheticControl {
        SyntheticControl {
            state: Rc::clone(&self.state),
        }
    }
}

impl SdlBackend for SyntheticSDL3 {
    fn backend_name(&self) -> &str {
        "synthetic"
    }
    fn library_path(&self) -> String {
        "synthetic".into()
    }

    fn init(&mut self) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.initialized = true;
        state.calls.push("init".into());
        Ok(())
    }

    fn close(&mut self) {
        let mut state = self.state.borrow_mut();
        if state.audio_stream.is_some() {
            state.audio_stream = None;
            state.calls.push("destroy_audio_stream".into());
        }
        if state.texture.is_some() {
            state.texture = None;
            state.calls.push("destroy_texture".into());
        }
        if state.renderer.is_some() {
            state.renderer = None;
            state.calls.push("destroy_renderer".into());
        }
        if state.window.is_some() {
            state.window = None;
            state.calls.push("destroy_window".into());
        }
        state.calls.push("quit".into());
        state.closed = true;
    }

    fn create_window(
        &mut self,
        _title: &str,
        width: i32,
        height: i32,
        _flags: u32,
    ) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        let size = (width.max(1), height.max(1));
        state.window_size = size;
        state.surface_size = size;
        state.window = Some(1);
        state.calls.push("create_window".into());
        Ok(())
    }

    fn create_renderer(&mut self) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.renderer = Some(1);
        state.calls.push("create_renderer".into());
        Ok(())
    }

    fn create_streaming_texture(&mut self, width: i32, height: i32) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.texture = Some(1);
        state.texture_size = (width, height);
        state.calls.push("create_texture".into());
        Ok(())
    }

    fn destroy_texture(&mut self) {
        let mut state = self.state.borrow_mut();
        state.texture = None;
        state.calls.push("destroy_texture".into());
    }

    fn texture_size(&self) -> (i32, i32) {
        self.state.borrow().texture_size
    }

    fn update_texture(&mut self, rgba: &[u8], pitch: i32) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.last_rgba = Some(rgba.to_vec());
        state.last_pitch = Some(pitch);
        state.calls.push("update_texture".into());
        Ok(())
    }

    fn render_clear(&mut self, color: [u8; 4]) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.last_clear_color = Some(color);
        state.calls.push("render_clear".into());
        Ok(())
    }

    fn render_copy(&mut self, dst: (f32, f32, f32, f32)) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.last_dst_rect = Some(dst);
        state.calls.push("render_copy".into());
        Ok(())
    }

    fn render_present(&mut self) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.present_calls += 1;
        state.calls.push("render_present".into());
        Ok(())
    }

    fn poll_events(&mut self) -> Vec<InputEvent> {
        let mut state = self.state.borrow_mut();
        state.events.drain(..).collect()
    }

    fn peek_events(&mut self, max_events: usize) -> Vec<InputEvent> {
        let state = self.state.borrow();
        state.events.iter().take(max_events).cloned().collect()
    }

    fn get_window_size(&mut self) -> (i32, i32) {
        self.state.borrow().window_size
    }

    fn get_surface_size(&mut self) -> (i32, i32) {
        self.state.borrow().surface_size
    }

    fn set_window_size(&mut self, width: i32, height: i32) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        let size = (width.max(1), height.max(1));
        state.window_size = size;
        state.surface_size = size;
        Ok(())
    }

    fn show_message_box(&mut self, _title: &str, text: &str) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.calls.push(format!("show_message_box: {text}"));
        Ok(())
    }

    fn set_fullscreen(&mut self, enabled: bool) -> SdlResult<bool> {
        let mut state = self.state.borrow_mut();
        state.fullscreen = enabled;
        state.calls.push("set_fullscreen".into());
        Ok(state.fullscreen)
    }

    fn toggle_fullscreen(&mut self) -> SdlResult<bool> {
        let enabled = !self.state.borrow().fullscreen;
        self.set_fullscreen(enabled)
    }

    fn is_fullscreen(&self) -> bool {
        self.state.borrow().fullscreen
    }

    fn init_audio(&mut self) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        if !state.audio_initialized {
            state.audio_initialized = true;
            state.calls.push("init_audio".into());
        }
        Ok(())
    }

    fn open_audio_stream(&mut self, freq: i32, channels: i32) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.audio_stream = Some(1);
        state.audio_spec = Some((SDL_AUDIO_S16LE, channels, freq));
        state.calls.push("open_audio_stream".into());
        Ok(())
    }

    fn destroy_audio_stream(&mut self) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.audio_stream = None;
        state.calls.push("destroy_audio_stream".into());
        Ok(())
    }

    fn put_audio_stream_data(&mut self, data: &[u8]) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.audio_bytes.extend_from_slice(data);
        state.calls.push("put_audio_stream_data".into());
        Ok(())
    }

    fn resume_audio_stream(&mut self) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.audio_paused = false;
        state.calls.push("resume_audio_stream".into());
        Ok(())
    }

    fn pause_audio_stream(&mut self) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.audio_paused = true;
        state.calls.push("pause_audio_stream".into());
        Ok(())
    }

    fn clear_audio_stream(&mut self) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.audio_bytes.clear();
        state.audio_clear_count += 1;
        state.calls.push("clear_audio_stream".into());
        Ok(())
    }

    fn set_audio_stream_gain(&mut self, gain: f32) -> SdlResult<()> {
        let mut state = self.state.borrow_mut();
        state.audio_gain = gain;
        state.calls.push("set_audio_stream_gain".into());
        Ok(())
    }

    fn get_audio_stream_queued(&mut self) -> SdlResult<i32> {
        Ok(self.state.borrow().audio_bytes.len() as i32)
    }
}

#[allow(dead_code)]
fn _unused_path(_: &Path) {}
