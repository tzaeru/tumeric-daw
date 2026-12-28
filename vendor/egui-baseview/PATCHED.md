# egui-baseview, patched

egui-baseview (MIT) at revision `ec70c3fe6b2f070dcacbc22924431edbe24bd1c0`, the one nih-plug pins,
wired in through `[patch]` in the workspace `Cargo.toml`. The examples, the screenshot and the
README are left out.

The change: egui's zoom factor works. The plugin editors' size menu (`plugin_ui::size`) sets it,
and unpatched only the layout followed it: the pointer landed elsewhere, and the window drew at the
old scale. Now `src/window.rs` divides the window's size and the pointer's position by the zoom,
and draws at the scale the pass was laid out at. Every place is marked "Patched for Tumeric DAW".
At a zoom of 1 nothing differs.

Drop this copy when nih-plug pins a revision that follows egui's zoom factor.
