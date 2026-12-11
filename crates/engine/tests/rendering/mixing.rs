//! The mix: track faders, pans, solo and mute, and signal gates.

use crate::common::*;
use song::*;

#[test]
fn the_mixer_applies_volume_pan_solo_mute_and_signal_gates() {
    let mut quiet = signal_track(1, SignalKind::Sine { hz: 440.0 }, 0.5, SignalGate::Always);
    quiet.volume_db = -6.0206;
    quiet.pan = 1.0;
    let loud = signal_track(2, SignalKind::Sine { hz: 1000.0 }, 0.5, SignalGate::Always);
    let mut song = song_with(vec![quiet, loud], 0);
    let mut mixer = session();
    mixer.handle().sync(&song).unwrap();

    let mut measure = |song: &Song| {
        mixer.handle().sync(song).unwrap();
        let start = mixer.frames();
        mixer.render(9600);
        let out = mixer.output();
        let spectrum = |s: &[f32]| analysis::spectrum(&s[start + 4800..], RATE as f32);
        let (left, right) = (spectrum(&out.left), spectrum(&out.right));
        [
            left.magnitude_at(440.0),
            left.magnitude_at(1000.0),
            right.magnitude_at(440.0),
            right.magnitude_at(1000.0),
        ]
    };
    let [l440, l1000, r440, r1000] = measure(&song);
    assert!(l440 < 0.01, "panned hard right: {l440}");
    assert_near(r440, 0.25, 0.02, "-6 dB");
    assert_near(l1000, 0.5, 0.02, "centre is unity");
    assert_near(r1000, 0.5, 0.02, "centre is unity");

    song.tracks[1].solo = true;
    let [_, _, r440, r1000] = measure(&song);
    assert!(r440 < 0.01 && r1000 > 0.45, "solo silences the rest");

    song.tracks[1].mute = true;
    let [l440, l1000, r440, r1000] = measure(&song);
    assert!(
        l440.max(l1000).max(r440).max(r1000) < 0.01,
        "mute beats solo"
    );

    // A Notes gate opens with a note, a Playing gate with the transport.
    let mut notes = signal_track(1, SignalKind::Sine { hz: 440.0 }, 0.5, SignalGate::Notes);
    notes.pan = -1.0;
    let mut playing = signal_track(2, SignalKind::Sine { hz: 1000.0 }, 0.5, SignalGate::Playing);
    playing.pan = 1.0;
    let mut gates = session();
    gates
        .handle()
        .sync(&song_with(vec![notes, playing], 0))
        .unwrap();
    gates.render(4800);
    assert_eq!(peak(&gates.output().left), 0.0);
    assert_eq!(peak(&gates.output().right), 0.0);
    gates.handle().note_on(TrackId(1), 60, 1.0).unwrap();
    gates.handle().play().unwrap();
    gates.render(4800);
    let out = gates.output();
    assert_eq!(out.left[4800], 0.0, "starts from phase 0");
    assert_near(peak(&out.left[4800..]), 0.5, 1e-3, "a note opens the gate");
    assert_near(
        peak(&out.right[4800..]),
        0.5,
        1e-3,
        "playing opens the gate",
    );

    // A key pressed and let go between two blocks is played in that order: the gate closes.
    gates.handle().note_off(TrackId(1), 60).unwrap();
    gates.render(480);
    gates.handle().note_on(TrackId(1), 60, 1.0).unwrap();
    gates.handle().note_off(TrackId(1), 60).unwrap();
    gates.render(4800);
    assert_eq!(peak(&gates.output().left[4800 + 4800 + 480 + 480..]), 0.0);
}
