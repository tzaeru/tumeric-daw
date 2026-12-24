Tumeric plugins

The synths and effects of Tumeric DAW, as CLAP plugins for any host that loads them.
Source: https://github.com/tzaeru/tumeric-daw
Manual: https://tzaeru.github.io/tumeric-daw/

Copy the .clap files to a CLAP folder and let the host scan again:

  Linux      ~/.clap
  Windows    %LOCALAPPDATA%\Programs\Common\CLAP
  macOS      ~/Library/Audio/Plug-Ins/CLAP

Tumeric DAW's own download has these plugins in it already.

Linux: needs OpenGL and X11 (XWayland on a Wayland desktop).
macOS: the build is not signed. After unpacking, allow it to run with
  xattr -dr com.apple.quarantine .
Developed and tested on Linux. The Windows and macOS builds are made automatically and
have seen little use: expect rough edges.

Licences: LICENSE.txt is Tumeric DAW's own. THIRD-PARTY-LICENSES.txt has the licences of
everything Tumeric DAW, the plugins included, is built from.
