//! The drive between the source and the filters, one per voice and channel.
//!
//! fx-core's curves with antiderivative anti-aliasing, as in Tumeric Hybrid: the input is
//! raised by up to `MAX_DRIVE_GAIN`, shaped, and scaled back so a full-scale input still peaks
//! near full scale (Fold stays within ±1 by itself). The gain grows exponentially with the
//! amount, so the knob's lower half is the gentle saturation where Warm's even harmonics live;
//! driven hard, both halves of any curve flatten and the asymmetry turns into DC instead.
//!
//! The shaped signal is blended in with the amount, so a little drive is a little saturation.
//! The anti-aliasing averages over one step, which delays the curve by half a sample, so the
//! clean signal it is blended with is delayed by half a sample too, or the two would partly
//! cancel near Nyquist.

use fx_core::drive::{Curve, Shaper};

use crate::limits;
use crate::patch::DriveCurve;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DriveChannel {
    shaper: Shaper,
    previous: f32,
}

impl DriveChannel {
    pub fn process(&mut self, input: f32, amount: f32, curve: DriveCurve) -> f32 {
        if amount <= 0.0 {
            self.previous = input;
            return input;
        }
        let (curve, gain, scale) = match curve {
            DriveCurve::Soft | DriveCurve::Warm => {
                let gain = limits::MAX_DRIVE_GAIN.powf(amount);
                let curve = if curve == DriveCurve::Soft {
                    Curve::Soft
                } else {
                    Curve::Tube
                };
                (curve, gain, 1.0 / gain.tanh())
            }
            DriveCurve::Fold => (Curve::Fold, limits::MAX_FOLD_GAIN.powf(amount), 1.0),
        };
        let shaped = scale * self.shaper.process(curve, gain * input);
        let aligned = 0.5 * (input + self.previous);
        self.previous = input;
        aligned + amount * (shaped - aligned)
    }
}
