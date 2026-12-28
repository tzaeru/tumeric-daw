//! Effects in their chains: moved between chains with their running plugin.

use crate::common::*;
use engine::offline::OfflineSession;
use host::fixture::{ECHO_ID, GAIN_ID, KEY_ID, LATE_ID};
use song::*;

/// Two tracks playing the same 440 Hz sine at 0.4 from the start, so their levels add up in
/// the mix; the first has a gain effect in slot 3.
fn two_sines() -> Song {
    let sine = SignalKind::Sine { hz: 440.0 };
    let mut first = signal_track(1, sine.clone(), 0.4, SignalGate::Always);
    first.effects.push(gain_slot(3));
    let second = signal_track(2, sine, 0.4, SignalGate::Always);
    song_with(vec![first, second], 0)
}

/// The peaks of each track (after its fader) and of the mix over the next `frames`.
fn levels(session: &mut OfflineSession, frames: usize) -> (f32, f32, f32) {
    // Let the change arrive, then measure afresh.
    session.render(512);
    let handle = session.handle();
    for track in [1, 2] {
        handle.track_meter(TrackId(track));
    }
    let start = session.frames();
    session.render(frames);
    let mix = peak(&session.output().left[start..]);
    let handle = session.handle();
    let track = |id| handle.track_meter(TrackId(id)).unwrap().max_peak();
    (track(1), track(2), mix)
}

fn assert_levels(actual: (f32, f32, f32), expected: (f32, f32, f32), what: &str) {
    let (a, b, mix) = actual;
    assert_near(a, expected.0, 0.01, &format!("{what}: first track"));
    assert_near(b, expected.1, 0.01, &format!("{what}: second track"));
    assert_near(mix, expected.2, 0.01, &format!("{what}: mix"));
}

#[test]
fn a_moved_effect_keeps_its_plugin_and_the_audio_follows_it() {
    let mut song = two_sines();
    let mut session = OfflineSession::new(config());
    assert!(session.handle().sync(&song).unwrap().errors.is_empty());
    // Half gain, set live: the song's slot has no saved state to rebuild it from.
    let gain = param_id(GAIN_ID, "Gain");
    session
        .handle()
        .set_param(SlotId(3), gain, 0.5 / 4.0)
        .unwrap();
    assert_levels(
        levels(&mut session, 4_800),
        (0.2, 0.4, 0.6),
        "on the first track",
    );

    // To the master bus: the first track is at full level, the whole mix at half.
    let effect = song.tracks[0].effects.remove(0);
    song.master.effects.push(effect);
    assert!(session.handle().sync(&song).unwrap().errors.is_empty());
    assert_eq!(
        session.handle().pending_retirements(),
        0,
        "the plugin moved, nothing was retired"
    );
    assert_levels(
        levels(&mut session, 4_800),
        (0.4, 0.4, 0.4),
        "on the master",
    );
    let value = session
        .handle()
        .plugin(SlotId(3))
        .unwrap()
        .param_value(gain);
    assert_near(value.unwrap() as f32, 0.125, 1e-6, "its live setting");

    // On to the second track, behind another effect there: only that track is halved.
    let effect = song.master.effects.remove(0);
    song.tracks[1].effects = vec![gain_slot(4), effect];
    assert!(session.handle().sync(&song).unwrap().errors.is_empty());
    assert_levels(
        levels(&mut session, 4_800),
        (0.4, 0.2, 0.6),
        "on the second track",
    );

    // Back to the first track's front, reordered there in the same sync.
    let effect = song.tracks[1].effects.remove(1);
    song.tracks[0].effects.insert(0, effect);
    song.tracks[0].effects.push(gain_slot(5));
    assert!(session.handle().sync(&song).unwrap().errors.is_empty());
    assert_levels(levels(&mut session, 4_800), (0.2, 0.4, 0.6), "back");
    assert_eq!(session.handle().pending_retirements(), 0);

    // The same slot id with another plugin is another effect: the gain retires.
    let mut other = song.clone();
    other.tracks[0].effects.remove(0);
    other
        .master
        .effects
        .push(PluginSlot::new(SlotId(3), ECHO_ID));
    session.handle().sync(&other).unwrap();
    assert_eq!(session.handle().pending_retirements(), 1);
    session.render(512);
    assert_eq!(session.handle().pending_retirements(), 0);

    let out = session.finish();
    assert!(analysis::all_finite(&out.left) && analysis::all_finite(&out.right));
}

/// After a silence long enough for every plugin to rest, a note sounds exactly as it did the
/// first time: through a late plugin, into an echo's tail, and onto another track's sidechain.
#[test]
fn plugins_with_nothing_to_do_rest_and_wake_in_time() {
    let notes = vec![note(0, 24, 69), note(4 * 384, 24, 69)];
    let mut track = with_pattern(instrument_track(1, 1), 8 * 384, notes);
    let late = PluginSlot {
        state: Some(state_with(LATE_ID, "Delay", 1_000.0)),
        ..PluginSlot::new(SlotId(2), LATE_ID)
    };
    track.effects = vec![late, PluginSlot::new(SlotId(3), ECHO_ID)];
    // Lets its input through as the first track sounds.
    let keyed = PluginSlot {
        sidechain: Some(Sidechain::new(TrackId(1))),
        ..PluginSlot::new(SlotId(4), KEY_ID)
    };
    let mut listener = Track::new(TrackId(2), "Listener", Source::None);
    listener.effects = vec![keyed];
    let song = song_with(vec![track, listener], 0);

    let mut session = session();
    assert!(session.handle().sync(&song).unwrap().errors.is_empty());
    session.handle().play().unwrap();
    // Four bars at 120 BPM: the second note comes 8 s after the first.
    let apart = 8 * RATE as usize;
    session.render(apart);
    let rested = session.handle().rested_blocks();
    assert!(rested > 1_000, "only {rested} blocks of rest");
    session.render(2 * RATE as usize);

    let output = &session.output().left;
    let (first, second) = (&output[..2 * RATE as usize], &output[apart..]);
    assert!(peak(first) > 0.1);
    let differing = first
        .iter()
        .zip(second)
        .position(|(a, b)| (a - b).abs() > 1e-4);
    assert_eq!(differing, None, "the second note differs from there on");
}
