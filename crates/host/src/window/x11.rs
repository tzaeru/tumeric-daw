//! A bare top-level X11 window for a plugin editor to embed into.
//!
//! nih-plug (through baseview) only embeds into X11 parents, so on a Wayland desktop this
//! window lives on XWayland. Each window has its own X connection, which keeps it independent
//! of whatever toolkit the rest of the application uses; `poll` never blocks.

use anyhow::{Context, Result};
use clack_extensions::gui::{GuiApiType, Window as ClapWindow};
use std::time::{Duration, Instant};
use x11rb::connection::Connection as _;
use x11rb::properties::WmSizeHints;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
    WindowClass,
};
use x11rb::resource_manager::new_from_default;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::WindowEvent;

pub(crate) struct ParentWindow {
    conn: RustConnection,
    window: u32,
    wm_protocols: u32,
    wm_delete_window: u32,
    size: (u32, u32),
    resizable: bool,
}

/// An X connection made before the editor is created, so a missing X server fails early.
pub(crate) struct Connection {
    conn: RustConnection,
    screen: usize,
}

impl Connection {
    /// How much larger than at 96 dpi the desktop wants programs to draw, from `Xft.dpi`, where
    /// desktops (KDE and GNOME on Wayland too) put it for X11 programs.
    pub fn scale(&self) -> Option<f64> {
        let resources = new_from_default(&self.conn).ok()?;
        let dpi: f64 = resources.get_value("Xft.dpi", "").ok()??;
        Some(dpi / 96.0)
    }

    /// The largest monitor's size in pixels: which one the window lands on is not known.
    pub fn monitor(&self) -> Option<(u32, u32)> {
        let root = self.conn.setup().roots[self.screen].root;
        let monitors = self.conn.randr_get_monitors(root, true).ok()?;
        let monitors = monitors.reply().ok()?.monitors;
        let sizes = monitors
            .iter()
            .map(|monitor| (u32::from(monitor.width), u32::from(monitor.height)));
        sizes.max_by_key(|(width, height)| width * height)
    }
}

impl ParentWindow {
    pub const API: GuiApiType<'static> = GuiApiType::X11;

    /// Connects to the X server named by `DISPLAY`.
    pub fn connect() -> Result<Connection> {
        let (conn, screen) = x11rb::connect(None).context(
            "cannot connect to the X server for the plugin editor \
             (DISPLAY unset? On Wayland the editor needs XWayland)",
        )?;
        Ok(Connection { conn, screen })
    }

    pub fn open(
        connection: Connection,
        title: &str,
        width: u32,
        height: u32,
        resizable: bool,
    ) -> Result<Self> {
        let Connection { conn, screen } = connection;
        let screen = &conn.setup().roots[screen];
        let window = conn.generate_id()?;
        let (w, h) = (
            width.clamp(1, u16::MAX as u32),
            height.clamp(1, u16::MAX as u32),
        );
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            screen.root,
            0,
            0,
            w as u16,
            h as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .background_pixel(screen.black_pixel)
                .event_mask(EventMask::STRUCTURE_NOTIFY),
        )?;

        let intern =
            |name: &[u8]| -> Result<u32> { Ok(conn.intern_atom(false, name)?.reply()?.atom) };
        let wm_protocols = intern(b"WM_PROTOCOLS")?;
        let wm_delete_window = intern(b"WM_DELETE_WINDOW")?;
        let net_wm_name = intern(b"_NET_WM_NAME")?;
        let utf8_string = intern(b"UTF8_STRING")?;

        conn.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            title.as_bytes(),
        )?;
        conn.change_property8(
            PropMode::REPLACE,
            window,
            net_wm_name,
            utf8_string,
            title.as_bytes(),
        )?;
        conn.change_property8(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_CLASS,
            AtomEnum::STRING,
            b"music-maker-plugin\0Music Maker\0",
        )?;
        conn.change_property32(
            PropMode::REPLACE,
            window,
            wm_protocols,
            AtomEnum::ATOM,
            &[wm_delete_window],
        )?;
        if !resizable {
            fix_size(&conn, window, w, h)?;
        }
        conn.map_window(window)?;
        conn.flush()?;
        Ok(Self {
            conn,
            window,
            wm_protocols,
            wm_delete_window,
            size: (w, h),
            resizable,
        })
    }

    pub fn x11_id(&self) -> Option<u32> {
        Some(self.window)
    }

    /// The window as the parent a plugin embeds its editor into.
    pub fn clap_window(&self) -> ClapWindow<'static, '_> {
        ClapWindow::from_x11_handle(self.window as std::ffi::c_ulong)
    }

    /// Window events since the last call. Never blocks.
    pub fn poll(&mut self) -> Vec<WindowEvent> {
        let mut events = Vec::new();
        while let Ok(Some(event)) = self.conn.poll_for_event() {
            match event {
                Event::ClientMessage(message)
                    if message.type_ == self.wm_protocols
                        && message.data.as_data32()[0] == self.wm_delete_window =>
                {
                    events.push(WindowEvent::CloseRequested);
                }
                Event::ConfigureNotify(e) if e.window == self.window => {
                    let size = (e.width as u32, e.height as u32);
                    if size != self.size {
                        self.size = size;
                        events.push(WindowEvent::Resized(size.0, size.1));
                    }
                }
                _ => {}
            }
        }
        events
    }

    /// Waits, at most `timeout`, until no window is embedded in this one. An editor closes its
    /// window on its own thread some time after the plugin is told to destroy it (baseview
    /// tears down its GL context first); destroying this window before that pulls the
    /// editor's window from under it, and the editor's thread panics on the X error.
    pub fn wait_for_children(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        loop {
            let children = self
                .conn
                .query_tree(self.window)
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .map_or(0, |tree| tree.children.len());
            if children == 0 {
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
        self.size = (width, height);
        if !self.resizable {
            let _ = fix_size(&self.conn, self.window, width, height);
        }
        let aux = ConfigureWindowAux::new().width(width).height(height);
        let _ = self.conn.configure_window(self.window, &aux);
        let _ = self.conn.flush();
    }
}

/// Tells the window manager the user may not resize the window.
fn fix_size(conn: &RustConnection, window: u32, width: u32, height: u32) -> Result<()> {
    let fixed = Some((width as i32, height as i32));
    let hints = WmSizeHints {
        min_size: fixed,
        max_size: fixed,
        ..WmSizeHints::default()
    };
    hints.set_normal_hints(conn, window)?;
    Ok(())
}

impl Drop for ParentWindow {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.window);
        let _ = self.conn.flush();
    }
}
