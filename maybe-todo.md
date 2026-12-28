# Maybe-todo

Ideas for later. Nothing here is planned or promised.

## Music Maker

- Real audio tracks: waveform clips on the timeline, and recording. Audio plays as Sampler notes today.
- Wiring, next steps: groups and return tracks from Live sets (the importer leaves them out; the song format has buses and sends now), sends before the fader, transposing or limiting the key range of the notes a track gets from another (splits and layers), automating a send's level.
- Automation lanes per track on the timeline, and mixer volume and pan automation. Today automation goes through Automation patterns.
- Tempo ramps (tempo changes are steps) and time-signature changes.
- Latency compensation: keep a bypassed plugin's latency (delay its dry signal) so that toggling a bypass does not move the other tracks; a low-latency mode for playing live, which leaves the slow tracks late instead of holding the others back; crossfade a changed delay instead of jumping.
- Note-triggered ducking (a sidechain from a track's notes rather than its sound), and importing Ableton's sidechain settings (Compressor, Echo's ducking).
- Playing live: glide mutes, solos and faders over a few milliseconds (they step from block to block now, which can click); run third-party plugins in a process of their own, so that one that crashes does not end the set.
- Shorter gaps on an overloaded computer: ALSA often reports a sound buffer that ran empty as a device error, which cpal 0.17 leaves to the player. It reopens the device, a gap of about 0.1 s. cpal 0.18 restarts the stream by itself; its interface changed, so moving to it means trying the sound anew on every platform.
- Freezing or bouncing a track to audio. (Stems: File > Export layers writes a file per track layer; give each track its own layer for one stem per track.)
- VST3 and LV2 hosting: most Linux plugins come in those formats. For Helm's exact sound, host it, or use Surge XT's CLAP build.

## Effects

- Gate and Phaser.
- A convolution reverb that loads impulse-response files (free ones are easy to find).
- Pitch beyond ±24 semitones.

## Tumeric Voice

- MIDI notes as a guide: steer toward the notes of a pattern instead of the sidechain's sound. Exact and instant, with no wait for bass notes. Needs a note input on the effect and Music Maker sending a track's notes to it.
- Hear a moving bass sooner: a bass stepping a semitone without a rest takes about 0.4 s to be heard, because the low resonators are narrow. Its harmonics move just as far and could tell sooner.
- Follow lower voices: the tracker stops at 75 Hz (D2), so a bass singer's lowest notes and creaky low speech pass unshifted. 60 Hz would make the latency 25 ms.
- Less latency for higher voices: a "high voice" switch that follows only from 150 Hz up would halve the latency, to 10 ms.
- Hold the last note: when the sidechain goes quiet under a voice that sings on, keep its last note instead of letting go over Release.
- Octaves from the guide: it hears pitch classes only, so a melody wider than about an octave and a half is folded. Its strongest note's octave could be heard as well.
- A scale of your own: twelve switches instead of the five built-in scales.
- Vocoder controls: the number of bands (8 for the old robot sound), a noise carrier for unpitched sound instead of passing the voice, a formant shift of its own.
- Harmony voices: one or two copies of the voice tuned to other notes of the sidechain's chord, for backing vocals from one take.

## Tumeric Vox

- Playing a bark in the game when a dialogue starts: the speaker's voice and word, read with the first line.
- A batch export of barks as audio files for Godot: every word, or a list, per character preset.
- Legato between held notes: a new note on a held word glides on from it instead of starting the word over.
- A stylized calling contour for "oi" and "hey": a step down of a minor third, as when calling someone.
- A zero per nasal place: m, n and ng share one nasal zero today.

## Ableton import

Each imported song has its report beside it (`<set>.import.md`, also *File > Import report*) listing what was approximated, substituted or left out. Ways to get closer to the originals, biggest payoff first:

1. **Real drum samples.** The sets' kits use Live's Core Library, which only a Live install has; the import uses stand-ins from `$TUMERIC_STAND_INS`. Copy `Resources/Core Library/Samples` from any Live 11/12 install (a Windows or Mac machine, or a VM) and re-import with it as a samples folder.
2. **Levels.** Some songs render several dB quieter than the original renders; rebalance them by ear.
3. **Devices the importer leaves out:** Erosion, Gate, Auto Pan, Phaser and Vocoder; Echo's built-in reverb, noise and ducking; Drum Buss boom and transients; Auto Filter's envelope follower; per-pad drum effects. Each needs an effect above, or importer support once one exists.
