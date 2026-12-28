//! A bare top-level Win32 window for a plugin editor to embed into.
//!
//! The editor becomes a child window, and both get their messages on the thread that opened
//! them. `poll` dispatches the messages waiting for the two, so the editor also runs in a
//! program that has no message loop of its own; where there is one (Music Maker's), either
//! loop may deliver them.

use anyhow::{Result, bail};
use clack_extensions::gui::{GuiApiType, Window as ClapWindow};
use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GW_CHILD, GWLP_USERDATA, GetSystemMetrics, GetWindow, GetWindowLongPtrW,
    IDC_ARROW, LoadCursorW, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SIZE_MINIMIZED,
    SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, WINDOW_STYLE, WM_CLOSE, WM_SIZE,
    WNDCLASSW, WS_CAPTION, WS_CLIPCHILDREN, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPED,
    WS_SYSMENU, WS_THICKFRAME,
};

use super::WindowEvent;

/// What the window procedure has seen since the last `poll`.
type Inbox = RefCell<Vec<WindowEvent>>;

pub(crate) struct ParentWindow {
    window: HWND,
    /// Owned here and read by the window procedure through the window's user data.
    inbox: *mut Inbox,
    style: WINDOW_STYLE,
    size: (u32, u32),
}

/// Nothing to prepare on Windows.
pub(crate) struct Connection;

impl Connection {
    /// The main monitor's scale. 1 for a program that leaves scaling to Windows.
    pub fn scale(&self) -> Option<f64> {
        // SAFETY: takes no arguments and only reads a setting.
        Some(f64::from(unsafe { GetDpiForSystem() }) / 96.0)
    }

    /// The main monitor's size in pixels.
    pub fn monitor(&self) -> Option<(u32, u32)> {
        // SAFETY: only reads settings.
        let (width, height) =
            unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        (width > 0 && height > 0).then_some((width as u32, height as u32))
    }
}

impl ParentWindow {
    pub const API: GuiApiType<'static> = GuiApiType::WIN32;

    pub fn connect() -> Result<Connection> {
        Ok(Connection)
    }

    pub fn open(
        _connection: Connection,
        title: &str,
        width: u32,
        height: u32,
        resizable: bool,
    ) -> Result<Self> {
        let size = (width.max(1), height.max(1));
        let mut style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        if resizable {
            style |= WS_THICKFRAME | WS_MAXIMIZEBOX;
        }
        let (outer_width, outer_height) = outer_size(style, size);
        let title = wide(title);
        // SAFETY: the class name and the title are NUL-terminated and outlive the call.
        let window = unsafe {
            CreateWindowExW(
                0,
                class_name().as_ptr(),
                title.as_ptr(),
                style,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                outer_width,
                outer_height,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        if window.is_null() {
            bail!(
                "cannot open a window for the plugin editor: {}",
                std::io::Error::last_os_error()
            );
        }
        let inbox = Box::into_raw(Box::new(Inbox::default()));
        // SAFETY: `window` is ours and alive; `inbox` stays allocated until `drop` has
        // destroyed the window.
        unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, inbox as isize);
            ShowWindow(window, SW_SHOWNORMAL);
        }
        Ok(Self {
            window,
            inbox,
            style,
            size,
        })
    }

    /// Only X11 windows have an id to give.
    pub fn x11_id(&self) -> Option<u32> {
        None
    }

    /// The window as the parent a plugin embeds its editor into.
    pub fn clap_window(&self) -> ClapWindow<'static, '_> {
        // SAFETY: the handle is a live window, which this value keeps alive.
        unsafe { ClapWindow::from_win32_hwnd(self.window) }
    }

    /// Window events since the last call. Never blocks.
    pub fn poll(&mut self) -> Vec<WindowEvent> {
        self.dispatch_messages();
        // SAFETY: the inbox lives as long as `self`, and nothing else borrows it here: the
        // window procedure only runs inside `dispatch_messages` and the calls on the window.
        let seen = unsafe { (*self.inbox).take() };
        let mut events = Vec::new();
        for event in seen {
            match event {
                WindowEvent::Resized(width, height) if (width, height) == self.size => {}
                WindowEvent::Resized(width, height) => {
                    self.size = (width, height);
                    events.push(event);
                }
                WindowEvent::CloseRequested => events.push(event),
            }
        }
        events
    }

    /// Waits, at most `timeout`, until no window is embedded in this one. An editor takes its
    /// window down when it gets to the message that asks for it, so the messages are
    /// dispatched meanwhile.
    pub fn wait_for_children(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        loop {
            self.dispatch_messages();
            // SAFETY: the handle is a live window.
            if unsafe { GetWindow(self.window, GW_CHILD) }.is_null() {
                return true;
            }
            if start.elapsed() >= timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Resizes the window, e.g. because the plugin asked for a new editor size.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.size = (width.max(1), height.max(1));
        let (outer_width, outer_height) = outer_size(self.style, self.size);
        // SAFETY: the handle is a live window.
        unsafe {
            SetWindowPos(
                self.window,
                std::ptr::null_mut(),
                0,
                0,
                outer_width,
                outer_height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    /// Dispatches the messages waiting for this window and the editor embedded in it.
    fn dispatch_messages(&self) {
        // SAFETY: `message` is written by `PeekMessageW` before it is read, and the handle is
        // a live window of this thread.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, self.window, 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

impl Drop for ParentWindow {
    fn drop(&mut self) {
        // SAFETY: the window is destroyed first, so its procedure cannot reach the inbox
        // after it is freed; the inbox came from `Box::into_raw` in `open`.
        unsafe {
            SetWindowLongPtrW(self.window, GWLP_USERDATA, 0);
            DestroyWindow(self.window);
            drop(Box::from_raw(self.inbox));
        }
    }
}

/// The window size whose client area is `size`.
fn outer_size(style: WINDOW_STYLE, size: (u32, u32)) -> (i32, i32) {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: size.0.min(i32::MAX as u32) as i32,
        bottom: size.1.min(i32::MAX as u32) as i32,
    };
    // SAFETY: `rect` is a valid rectangle to adjust in place.
    unsafe { AdjustWindowRectEx(&mut rect, style, 0, 0) };
    (rect.right - rect.left, rect.bottom - rect.top)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The window class, registered on first use.
fn class_name() -> &'static [u16] {
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    NAME.get_or_init(|| {
        let name = wide("MusicMakerPluginEditor");
        // SAFETY: the class points at a procedure and a name that live as long as the program
        // (the name's buffer does not move when the vector is stored).
        unsafe {
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_procedure),
                hInstance: GetModuleHandleW(std::ptr::null()),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: GetStockObject(BLACK_BRUSH),
                lpszClassName: name.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&class);
        }
        name
    })
}

/// Notes a close request (the host decides what closing means) and a new client size.
unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: the user data is null or the inbox of the `ParentWindow` that owns the window.
    let inbox = unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Inbox).as_ref() };
    match (message, inbox) {
        (WM_CLOSE, Some(inbox)) => {
            inbox.borrow_mut().push(WindowEvent::CloseRequested);
            0
        }
        (WM_SIZE, Some(inbox)) if wparam != SIZE_MINIMIZED as usize => {
            let (width, height) = (lparam as u32 & 0xffff, (lparam as u32 >> 16) & 0xffff);
            inbox.borrow_mut().push(WindowEvent::Resized(width, height));
            0
        }
        // SAFETY: the arguments are the ones this procedure was called with.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}
