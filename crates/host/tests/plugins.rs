//! Hosting the `test-plugins` fixture: a plugin's sidechain input gets what `process_keyed`
//! passes, scaled by its gains, and silence otherwise; a parameter change made just before
//! deactivating is kept; and threads that used a plugin exit cleanly, the library still loaded
//! while their exit destructors (some registered by the plugin) run. Tumeric FM leaves such a
//! destructor; the fixture sine does not, but is always available.

use host::fixture::{GAIN_ID, KEY_ID, SINE_ID, test_plugins, workspace_root};
use host::{Bundle, Key, PluginEvent};
use std::path::PathBuf;

#[test]
fn the_key_reaches_the_sidechain_input_of_a_plugin_that_has_one() {
    let bundle = Bundle::load(test_plugins()).unwrap();
    let mut plugin = bundle.instantiate(KEY_ID).unwrap();
    assert!(plugin.has_sidechain());
    assert_eq!(plugin.ports().sidechain().unwrap().name, "Sidechain");
    let mut processor = plugin.activate(48_000.0, 64).unwrap();
    assert!(processor.has_sidechain());

    let key_left: Vec<f32> = (0..64).map(|i| i as f32 / 64.0).collect();
    let key_right = vec![-0.25f32; 64];
    let (mut left, mut right) = (vec![0.5f32; 64], vec![0.5f32; 64]);
    let key = Key::new(&key_left, &key_right);
    processor
        .process_keyed(&mut left, &mut right, Some(key), &[], None)
        .unwrap();
    for i in 0..64 {
        assert_eq!(left[i], 0.5 + key_left[i]);
        assert_eq!(right[i], 0.25);
    }

    // Scaled per channel on the way in.
    let (mut left, mut right) = (vec![0.5f32; 64], vec![0.5f32; 64]);
    let key = Some(key.scaled([0.5, 0.0]));
    processor
        .process_keyed(&mut left, &mut right, key, &[], None)
        .unwrap();
    for i in 0..64 {
        assert_eq!(left[i], 0.5 + 0.5 * key_left[i]);
        assert_eq!(right[i], 0.5);
    }

    // Without a key the sidechain is silent, also after one was given.
    let (mut left, mut right) = (vec![0.5f32; 64], vec![0.5f32; 64]);
    processor.process(&mut left, &mut right, &[], None).unwrap();
    assert!(left.iter().chain(&right).all(|&s| s == 0.5));

    processor.stop_processing();
    plugin.deactivate(processor);

    // A plugin without a sidechain ignores the key.
    let mut gain = bundle.instantiate(GAIN_ID).unwrap();
    assert!(!gain.has_sidechain());
    let mut processor = gain.activate(48_000.0, 64).unwrap();
    let key = [1.0f32; 64];
    let (mut left, mut right) = (vec![0.5f32; 64], vec![0.5f32; 64]);
    processor
        .process_keyed(&mut left, &mut right, Some(Key::new(&key, &key)), &[], None)
        .unwrap();
    assert!(left.iter().chain(&right).all(|&s| s == 0.5));

    // A change no block picked up before the plugin was deactivated still reaches it: the
    // next activation is silent.
    let gain_param = gain.params()[0].id;
    gain.set_param(gain_param, 0.0).unwrap();
    processor.stop_processing();
    gain.deactivate(processor);
    let mut processor = gain.activate(48_000.0, 64).unwrap();
    processor.process(&mut left, &mut right, &[], None).unwrap();
    assert!(left.iter().chain(&right).all(|&s| s == 0.0));
    processor.stop_processing();
    gain.deactivate(processor);
}

fn use_on_its_own_thread(path: PathBuf, plugin_id: &'static str) {
    std::thread::spawn(move || {
        let bundle = Bundle::load(&path).unwrap();
        let mut synth = bundle.instantiate(plugin_id).unwrap();
        let mut processor = synth.activate(48_000.0, 256).unwrap();
        let (mut left, mut right) = (vec![0.0; 256], vec![0.0; 256]);
        let note = PluginEvent::NoteOn {
            time: 0,
            key: 69,
            velocity: 1.0,
        };
        for _ in 0..4 {
            processor
                .process(&mut left, &mut right, &[note], None)
                .unwrap();
        }
        processor.stop_processing();
        synth.deactivate(processor);
    })
    .join()
    .expect("the thread ended without crashing");
}

#[test]
fn threads_that_used_a_plugin_exit_cleanly() {
    for _ in 0..4 {
        use_on_its_own_thread(test_plugins(), SINE_ID);
    }
    let fm = workspace_root().join("target/bundled/Tumeric FM.clap");
    if !fm.exists() {
        eprintln!("Tumeric FM is not bundled; checked the fixture only");
        return;
    }
    // Several at once, as test harnesses and export threads do: the last thread to drop the
    // library must not pull it from under another one that is still ending.
    for _ in 0..10 {
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let fm = fm.clone();
                std::thread::spawn(move || use_on_its_own_thread(fm, "tumeric-quest.fm-synth"))
            })
            .collect();
        for thread in threads {
            thread.join().expect("no crash");
        }
    }
}
