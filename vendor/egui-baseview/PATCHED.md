# egui-baseview, patched

egui-baseview (MIT) at revision `ec70c3fe6b2f070dcacbc22924431edbe24bd1c0`, the one nih-plug pins,
wired in through `[patch]` in the workspace `Cargo.toml`. The examples, the screenshot and the
README are left out.

The first change: egui's zoom factor works. The plugin editors' size menu (`plugin_ui::size`) sets it,
and unpatched only the layout followed it: the pointer landed elsewhere, and the window drew at the
old scale. Now `src/window.rs` divides the window's size and the pointer's position by the zoom,
and draws at the scale the pass was laid out at. Every place is marked "Patched for Tumeric DAW".
At a zoom of 1 nothing differs.

A second change: a window is painted only when its picture changed. nih-plug asks for a repaint
every frame, so every open editor laid out, tessellated and painted its whole window 66 times a
second: about 70% of a core for Tumeric FM's, with nothing moving. Now a pass that gives the
shapes of the last one is not painted, and a window that has been still for 0.3 s looks for
changes ten times a second, until one shows (a knob moved by automation, a meter) or an event
comes. The same picture is still painted twice a second, for desktops that do not keep the
contents of a covered window.

Drop this copy when nih-plug pins a revision that follows egui's zoom factor and leaves a still
window alone.
