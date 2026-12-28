# baseview, patched

baseview (MIT OR Apache-2.0) at revision `9a0b42c09d712777b2edb4c5e0cb6baf21e988f0`, the one
nih-plug pins, wired in through `[patch]` in the workspace `Cargo.toml`. The examples, the
dev-dependencies and the nested workspace are left out.

The change: on X11 an editor's OpenGL context was never destroyed (`GlContext::drop` was empty),
and the X display it belongs to was closed under it. After that, most editors opened in the same
process drew nothing and stayed black (seen with the NVIDIA driver under XWayland; the test
`reopened_editors_draw` in `crates/render/tests/end_to_end/editors.rs` catches it).
`src/gl/x11.rs` now destroys the context, and `src/x11/window.rs` drops it before the
connection closes the display. Both places are marked "Patched for Tumeric DAW".

A second change, for the Windows VST3 builds (`just vst3`) under Wine: `src/gl/win.rs` asks for a
pixel format again without alpha bits when none matches. Wine's EGL backend has no format that
both draws to a window and has alpha bits, so the editor's request (8 alpha bits) found nothing,
the context could not be created, and opening an editor aborted the host. Also marked "Patched
for Tumeric DAW".

A third, small one: `src/gl/x11.rs` frees the lists that `glXChooseFBConfig` and
`glXGetVisualFromFBConfig` return. Every editor opened used to leave them behind.

Drop this copy when nih-plug pins a baseview revision that destroys the context and frees the
lists itself, and falls back to a format without alpha.
