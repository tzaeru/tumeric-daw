//! A bare top-level window for a plugin editor to embed into, made with the platform's own
//! API so that it does not depend on the toolkit the rest of the application uses: X11 on
//! Linux, Win32 on Windows, Cocoa on macOS. Windows belong to the thread that opens them, the
//! instance's main thread.

#[cfg(all(unix, not(target_os = "macos")))]
mod x11;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use x11::ParentWindow;

#[cfg(windows)]
mod win32;
#[cfg(windows)]
pub(crate) use win32::ParentWindow;

#[cfg(target_os = "macos")]
mod cocoa;
#[cfg(target_os = "macos")]
pub(crate) use cocoa::ParentWindow;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum WindowEvent {
    CloseRequested,
    Resized(u32, u32),
}
