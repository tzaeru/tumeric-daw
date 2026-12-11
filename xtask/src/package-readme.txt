Tumeric DAW

Music Maker, a pattern-based song editor that hosts CLAP plugins, with the Tumeric synths
and effects. Source: https://github.com/tzaeru/tumeric-daw

  music-maker    Music Maker. Try: music-maker examples/ducking-example.ron
  mm-render      renders a song to a file without a window
  mm-import      turns Ableton Live sets into songs
  mm-try         plays one plugin
  plugins/       the Tumeric plugins (CLAP). The programs find them here; copy them to
                 your CLAP folder to use them in other hosts.
  docs/          the manual: open docs/index.html
  examples/      example songs

Linux: needs ALSA, OpenGL and X11 (XWayland on a Wayland desktop).
macOS: the build is not signed. After unpacking, allow it to run with
  xattr -dr com.apple.quarantine .
Developed and tested on Linux. The Windows and macOS builds are made automatically and
have seen little use: expect rough edges.

Licences: LICENSE.txt is Tumeric DAW's own. music-maker and mm-render contain the MP3
encoder LAME under the LGPL: you may replace it by rebuilding from the source above with
a LAME of your own. THIRD-PARTY-LICENSES.txt has the licences of everything the programs
are built from.
