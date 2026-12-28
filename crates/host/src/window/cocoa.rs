//! A bare top-level Cocoa window for a plugin editor to embed into: the editor becomes a
//! subview of its content view.
//!
//! Cocoa windows belong to the program's main thread, whose event loop serves them (Music
//! Maker's does). In a program without one, `poll` hands the waiting events on itself.

use anyhow::{Context, Result};
use clack_extensions::gui::{GuiApiType, Window as ClapWindow};
use objc2::MainThreadMarker;
use objc2::MainThreadOnly as _;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSEventMask, NSView,
    NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSDefaultRunLoopMode, NSPoint, NSRect, NSSize, NSString};
use std::time::{Duration, Instant};

use super::WindowEvent;

pub(crate) struct ParentWindow {
    app: Retained<NSApplication>,
    window: Retained<NSWindow>,
    content: Retained<NSView>,
    size: (u32, u32),
    closed: bool,
}

/// Proof of being on the main thread, checked before the editor is created.
pub(crate) struct Connection {
    main_thread: MainThreadMarker,
}

impl Connection {
    /// Cocoa sizes are in points, which the system scales itself.
    pub fn scale(&self) -> Option<f64> {
        None
    }

    /// Not needed: Cocoa keeps windows on the screen.
    pub fn monitor(&self) -> Option<(u32, u32)> {
        None
    }
}

impl ParentWindow {
    pub const API: GuiApiType<'static> = GuiApiType::COCOA;

    pub fn connect() -> Result<Connection> {
        let main_thread = MainThreadMarker::new()
            .context("a plugin editor can only be opened from the program's main thread")?;
        Ok(Connection { main_thread })
    }

    pub fn open(
        connection: Connection,
        title: &str,
        width: u32,
        height: u32,
        resizable: bool,
    ) -> Result<Self> {
        let main_thread = connection.main_thread;
        let app = NSApplication::sharedApplication(main_thread);
        if !app.isRunning() {
            // A command-line program: without this its windows cannot come to the front.
            app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        }
        // No miniaturize button: `poll` takes a window that is not on screen for a closed one.
        let mut style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable;
        if resizable {
            style |= NSWindowStyleMask::Resizable;
        }
        let size = (width.max(1), height.max(1));
        let content_rect = NSRect::new(NSPoint::new(0.0, 0.0), point_size(size));
        // SAFETY: a new window initialised with valid arguments. It is told not to release
        // itself when closed, because `window` owns a reference.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(main_thread),
                content_rect,
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        let content = window
            .contentView()
            .context("the plugin editor's window has no content view")?;
        window.setTitle(&NSString::from_str(title));
        window.center();
        window.makeKeyAndOrderFront(None);
        Ok(Self {
            app,
            window,
            content,
            size,
            closed: false,
        })
    }

    /// Only X11 windows have an id to give.
    pub fn x11_id(&self) -> Option<u32> {
        None
    }

    /// The window as the parent a plugin embeds its editor into.
    pub fn clap_window(&self) -> ClapWindow<'static, '_> {
        let view = Retained::as_ptr(&self.content) as *mut std::ffi::c_void;
        // SAFETY: the pointer is the content view, which this value keeps alive.
        unsafe { ClapWindow::from_cocoa_nsview(view) }
    }

    /// Window events since the last call. Never blocks.
    pub fn poll(&mut self) -> Vec<WindowEvent> {
        self.dispatch_events();
        let mut events = Vec::new();
        // The close button takes the window off screen; so does hiding the whole application.
        if !self.closed && !self.window.isVisible() && !self.app.isHidden() {
            self.closed = true;
            events.push(WindowEvent::CloseRequested);
        }
        let frame = self.content.frame().size;
        let size = (frame.width.round() as u32, frame.height.round() as u32);
        if size != self.size {
            self.size = size;
            events.push(WindowEvent::Resized(size.0, size.1));
        }
        events
    }

    /// Waits, at most `timeout`, until no view is embedded in this window.
    pub fn wait_for_children(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        loop {
            self.dispatch_events();
            if self.content.subviews().count() == 0 {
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
        self.window.setContentSize(point_size(self.size));
    }

    /// Hands the waiting events to their windows, unless the application's own event loop is
    /// running and does that.
    fn dispatch_events(&self) {
        if self.app.isRunning() {
            return;
        }
        // SAFETY: the run loop mode is a constant of the system.
        let mode = unsafe { NSDefaultRunLoopMode };
        while let Some(event) = self.app.nextEventMatchingMask_untilDate_inMode_dequeue(
            NSEventMask::Any,
            None,
            mode,
            true,
        ) {
            self.app.sendEvent(&event);
        }
    }
}

impl Drop for ParentWindow {
    fn drop(&mut self) {
        self.window.close();
    }
}

/// CLAP gives Cocoa sizes in points, as Cocoa takes them.
fn point_size(size: (u32, u32)) -> NSSize {
    NSSize::new(size.0 as f64, size.1 as f64)
}
