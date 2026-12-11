//! Tumeric Delay, measured: echo timing in ms and at the host tempo, and ping-pong.

mod delay {

    use fx_core::delay::{Delay, DelaySettings};
    use fx_core::effect::{StereoEffect, Transport};
    use fx_core::tempo::NoteDivision;

    use crate::signals::*;

    /// Wet only, one echo.
    fn echo_only() -> DelaySettings {
        DelaySettings {
            feedback: 0.0,
            mix: 1.0,
            ..DelaySettings::default()
        }
    }

    fn in_ms(left: f32, right: f32) -> DelaySettings {
        DelaySettings {
            sync: false,
            ms: [left, right],
            ..echo_only()
        }
    }

    #[test]
    fn echoes_arrive_at_the_time_in_ms_or_after_the_steps_at_the_tempo_and_pingpong_alternates() {
        let input = impulse(2 * RATE as usize);
        let synced = |steps| DelaySettings {
            sync: true,
            steps,
            ..echo_only()
        };
        // A sixteenth is 6000 samples at 120 BPM and 8000 at 90 BPM.
        for (settings, bpm, expected) in [
            (in_ms(250.0, 125.0), 120.0, [12_000, 6_000]),
            (synced([3, 4]), 120.0, [18_000, 24_000]),
            (synced([3, 1]), 90.0, [24_000, 8_000]),
            // Two sixteenth triplets are an eighth triplet, three 32nds a dotted sixteenth.
            (
                DelaySettings {
                    step: NoteDivision::SixteenthTriplet,
                    ..synced([2, 3])
                },
                120.0,
                [8_000, 12_000],
            ),
            (
                DelaySettings {
                    step: NoteDivision::ThirtySecond,
                    ..synced([3, 1])
                },
                120.0,
                [9_000, 3_000],
            ),
            (
                DelaySettings {
                    step: NoteDivision::SixtyFourth,
                    ..synced([1, 32])
                },
                120.0,
                [1_500, 48_000],
            ),
        ] {
            let transport = Transport::at_tempo(bpm);
            let output = run(&mut Delay::new(RATE), &settings, &input, &input, &transport);
            for (channel, want) in output.iter().zip(expected) {
                assert_eq!(
                    onset(channel, 1e-3),
                    Some(want),
                    "{settings:?} at {bpm} BPM"
                );
            }
        }

        let settings = DelaySettings {
            feedback: 0.5,
            pingpong: true,
            ..in_ms(100.0, 100.0)
        };
        let [left, right] = run_mono(
            &mut Delay::new(RATE),
            &settings,
            &burst(200.0, 480, RATE as usize),
        );
        // Each echo of the 10 ms burst, 100 ms apart.
        for n in 1..7 {
            let echo = |channel: &[f32]| window_rms(channel, n * 4800, 480);
            let (l, r) = (echo(&left), echo(&right));
            let (loud, quiet) = if n % 2 == 1 { (l, r) } else { (r, l) };
            assert!(
                loud > 1e-3 && quiet < loud * 1e-3,
                "echo {n}: left {l}, right {r}"
            );
        }
    }
}
