//! The plugin editors in real X11 windows, through the host as the player opens them.

use crate::common::*;

/// Editors draw however often they reopen. baseview used to leak each editor's OpenGL context,
/// and from the second or third opening on most editors stayed black (see
/// `vendor/baseview/PATCHED.md`). Needs an X server (XWayland on Wayland desktops) and
/// ImageMagick's `import`: `cargo test -p render --test end_to_end -- --ignored`.
#[test]
#[ignore]
fn reopened_editors_draw() {
    use std::time::{Duration, Instant};
    let bundle = host::Bundle::load(bundle_path(FM_ID)).unwrap();
    let mut plugin = bundle.instantiate(FM_ID).unwrap();
    let shot = std::env::temp_dir().join(format!("mm-editor-{}.rgb", std::process::id()));
    for round in 0..8 {
        plugin
            .open_gui(&format!("editor test, opening {round}"))
            .unwrap();
        let until = Instant::now() + Duration::from_millis(700);
        while Instant::now() < until {
            plugin.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        let window = format!("0x{:x}", plugin.gui_window_id().unwrap());
        let status = std::process::Command::new("import")
            .args(["-window", &window, &format!("rgb:{}", shot.display())])
            .status()
            .expect("ImageMagick's import");
        assert!(status.success(), "capturing the editor window");
        plugin.close_gui();
        let pixels = std::fs::read(&shot).unwrap();
        let lit = pixels.iter().filter(|&&byte| byte > 16).count();
        assert!(lit * 20 > pixels.len(), "opening {round} drew nothing");
    }
    let _ = std::fs::remove_file(&shot);
}
