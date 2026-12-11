//! Tumeric FM through the engine: saved state reloading to the same sound.

use crate::common::*;
use song::*;

#[test]
fn saved_state_reloads_to_the_same_sound() {
    let settings = [
        ("c1_car_wave", "Saw"),
        ("c1_car_atk", "20 ms"),
        ("in_c1_pm", "3"),
        ("c1_ma_crs", "2"),
        ("c1_mb_on", "On"),
        ("in_a1_pm", "1.5"),
        ("in_c2_src_a1", "On"),
        ("in_c1_src_a2", "On"),
        ("in_c1_mode", "A2▶A1"),
        ("in_c1_stk", "2.5"),
        ("in_a1_bal", "100:40"),
        ("vc_mode", "Legato"),
        ("vc_glide", "40 ms"),
        ("pe_amt", "5"),
        ("lfo_pitch", "30"),
        ("lfo_dly", "100 ms"),
        ("c1_car_kl", "+3 dB"),
        ("c2_on", "On"),
        ("c2_tr", "7"),
        ("c2_car_wave", "Square"),
        ("mx_c1_pan", "30L"),
        ("mx_c2_mid", "6"),
        ("mx_gain", "-3 dB"),
    ];
    let mut song = fm_song(None, 192, vec![note(0, 96, 60, 0.8), note(48, 96, 67, 1.0)]);
    let frames = seconds(1.5);

    // Configure live, play, then save the state into the song as the player does.
    let mut live = session_with(&song);
    set(live.handle(), INSTRUMENT, &settings);
    let before = play(&mut live, frames);
    assert_clean(&mut live);
    let values = |session: &mut engine::offline::OfflineSession| -> Vec<f64> {
        let plugin = session.handle().plugin_mut(INSTRUMENT).unwrap();
        plugin.refresh_param_values();
        let ids: Vec<u32> = plugin.params().iter().map(|p| p.id).collect();
        ids.into_iter()
            .map(|id| plugin.param_value(id).unwrap())
            .collect()
    };
    let live_values = values(&mut live);
    live.handle().store_plugin_states(&mut song).unwrap();
    let saved = song.tracks[0].instrument().unwrap().state.clone().unwrap();
    live.finish();

    // Through a song file and into a fresh engine.
    let song = Song::from_ron(&song.to_ron().unwrap()).unwrap();
    let mut reloaded = session_with(&song);
    let after = play(&mut reloaded, frames);
    assert_eq!(
        first_difference(&before, &after),
        None,
        "identical after reload"
    );
    assert_eq!(
        values(&mut reloaded),
        live_values,
        "every parameter value restored"
    );
    let plugin = reloaded.handle().plugin_mut(INSTRUMENT).unwrap();
    assert_eq!(
        plugin.save_state().unwrap(),
        saved,
        "re-saved state is byte-identical"
    );
    reloaded.finish();

    let notes = song.tracks[0].patterns[0].notes.clone();
    let default_sound = play(&mut session_with(&fm_song(None, 192, notes)), frames);
    assert!(
        first_difference(&before, &default_sound).is_some(),
        "the settings change the sound"
    );
}
