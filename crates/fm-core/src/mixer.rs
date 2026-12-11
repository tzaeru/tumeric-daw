//! Mixer: each chain's mono bus goes through its EQ, then level and constant-power pan, then the
//! master gain.

use std::f32::consts::FRAC_PI_4;

use crate::eq::ThreeBandEq;
use crate::patch::{ChannelPatch, MixerPatch};
use fx_core::smoothing::Smoother;

use crate::smoothing::ramp;

pub(crate) struct Mixer {
    channels: [Channel; 2],
    master: Smoother,
}

struct Channel {
    eq: ThreeBandEq,
    /// Level and pan folded into one gain per side.
    left: Smoother,
    right: Smoother,
}

impl Mixer {
    pub fn new(patch: &MixerPatch, sample_rate: f32) -> Self {
        Self {
            channels: patch
                .channels
                .map(|channel| Channel::new(&channel, sample_rate)),
            master: ramp(patch.master_gain, sample_rate),
        }
    }

    pub fn apply(&mut self, patch: &MixerPatch, snap: bool) {
        for (channel, channel_patch) in self.channels.iter_mut().zip(&patch.channels) {
            channel.apply(channel_patch, snap);
        }
        self.master.set(patch.master_gain, snap);
    }

    pub fn clear(&mut self) {
        for channel in &mut self.channels {
            channel.eq.clear();
        }
    }

    pub fn process(&mut self, buses: [f32; 2]) -> [f32; 2] {
        let mut out = [0.0; 2];
        for (channel, bus) in self.channels.iter_mut().zip(buses) {
            let y = channel.eq.process(bus);
            out[0] += y * channel.left.next();
            out[1] += y * channel.right.next();
        }
        let master = self.master.next();
        out.map(|side| side * master)
    }
}

impl Channel {
    fn new(patch: &ChannelPatch, sample_rate: f32) -> Self {
        let [left, right] = pan_gains(patch);
        Self {
            eq: ThreeBandEq::new(&patch.eq, sample_rate),
            left: ramp(left, sample_rate),
            right: ramp(right, sample_rate),
        }
    }

    fn apply(&mut self, patch: &ChannelPatch, snap: bool) {
        let [left, right] = pan_gains(patch);
        self.left.set(left, snap);
        self.right.set(right, snap);
        self.eq.apply(&patch.eq, snap);
    }
}

/// Constant power: centre is -3 dB per side, and left² + right² stays `level²`.
fn pan_gains(patch: &ChannelPatch) -> [f32; 2] {
    let left = ((1.0 - patch.pan) * FRAC_PI_4).sin();
    let right = ((1.0 + patch.pan) * FRAC_PI_4).sin();
    [patch.level * left, patch.level * right]
}
