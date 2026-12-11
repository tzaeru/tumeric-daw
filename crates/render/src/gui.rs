//! `mm-render gui`: shows a plugin editor until it is closed.

use anyhow::Result;
use host::{Bundle, HostEvent, LogSeverity};
use std::path::Path;
use std::time::{Duration, Instant};

pub fn run(bundle_path: &Path, plugin_id: Option<&str>, seconds: Option<f64>) -> Result<()> {
    let bundle = Bundle::load(bundle_path)?;
    let mut instance = bundle.instantiate_single(plugin_id)?;
    let title = format!("{} (mm-render)", instance.descriptor().name);
    instance.open_gui(&title)?;
    match instance.gui_window_id() {
        // Printed so scripts can capture the editor: `import -window <id> shot.png`.
        Some(id) => println!("window 0x{id:x} {title}"),
        // A floating editor, or a window that is not an X11 one.
        None => println!("window {title}"),
    }

    let deadline = seconds.map(|s| Instant::now() + Duration::from_secs_f64(s));
    loop {
        for event in instance.poll() {
            match event {
                HostEvent::GuiClosed => return Ok(()),
                HostEvent::ParamChanged {
                    param_id, value, ..
                } => {
                    let name = instance
                        .param(param_id)
                        .map(|p| p.name.clone())
                        .unwrap_or_default();
                    let text = instance.value_to_text(param_id, value).unwrap_or_default();
                    println!("param {param_id} {name} = {value} ({text})");
                }
                HostEvent::Log { severity, message } if severity >= LogSeverity::Warning => {
                    eprintln!("[{severity}] {message}");
                }
                _ => {}
            }
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            instance.close_gui();
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
