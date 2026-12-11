//! Racks flattened into one instrument and a serial effect chain.
//!
//! An effect rack is usually one "wet" chain beside an empty "dry" chain, balanced by the
//! chain selector: that becomes the wet chain's effects with their mix scaled by the wet
//! share. Chain volumes and rack output levels become one gain for the track fader.

use crate::als::{Chain, Device, Param};

/// The flattened signal path of a track.
#[derive(Default)]
pub struct Flat<'a> {
    pub instrument: Option<Source<'a>>,
    pub effects: Vec<Item<'a>>,
    /// Linear gain of the rack chains along the way.
    pub gain: f64,
    /// `(device, why)` for everything left out.
    pub dropped: Vec<(String, String)>,
    pub notes: Vec<String>,
}

pub enum Source<'a> {
    /// One instrument, with the names of the racks around it, outermost first.
    Device {
        device: &'a Device,
        racks: Vec<String>,
    },
    /// An instrument rack whose chains layer several instruments.
    Layers {
        rack: &'a Device,
        racks: Vec<String>,
    },
}

pub struct Item<'a> {
    pub device: &'a Device,
    /// Share of the signal this effect processes (a parallel rack chain's wet share).
    pub wet: f64,
}

const INSTRUMENTS: [&str; 15] = [
    "OriginalSimpler",
    "MultiSampler",
    "Operator",
    "UltraAnalog",
    "InstrumentVector",
    "Drift",
    "Collision",
    "StringStudio",
    "InstrumentImpulse",
    "LoungeLizard",
    "InstrumentMeld",
    "MxDeviceInstrument",
    "InstrumentGroupDevice",
    "DrumGroupDevice",
    "Poli",
];

pub fn is_instrument(device: &Device) -> bool {
    INSTRUMENTS.contains(&device.class.as_str())
        || device.plugin.as_ref().is_some_and(|p| p.is_instrument)
}

pub fn is_midi_effect(device: &Device) -> bool {
    device.class.starts_with("Midi") || device.class == "MxDeviceMidiEffect"
}

/// The gain a chain gets from the rack's chain selector at `value` (0..127).
pub fn zone_gain(zone: Option<[f64; 4]>, value: f64) -> f64 {
    let Some([min, max, fade_in, fade_out]) = zone else {
        return 1.0;
    };
    if value < min || value > max {
        0.0
    } else if value < fade_in && fade_in > min {
        (value - min) / (fade_in - min)
    } else if value > fade_out && max > fade_out {
        (max - value) / (max - fade_out)
    } else {
        1.0
    }
}

/// A chain's level: selector zone, volume (swept like a fader when a macro drives it) and
/// its on switch.
pub fn chain_gain(rack: &Device, chain: &Chain) -> f64 {
    if !chain.on.on() {
        return 0.0;
    }
    zone_gain(chain.selector_zone, rack.f("ChainSelector", 0.0)) * chain.volume.fader_gain()
}

pub fn flatten<'a>(devices: &'a [Device], automated: &dyn Fn(&Param) -> bool) -> Flat<'a> {
    let mut flat = Flat {
        gain: 1.0,
        ..Flat::default()
    };
    flat.walk(devices, 1.0, &[], automated);
    flat
}

impl<'a> Flat<'a> {
    fn drop_device(&mut self, device: &Device, why: impl Into<String>) {
        self.dropped.push((super::fx::describe(device), why.into()));
    }

    fn walk(
        &mut self,
        devices: &'a [Device],
        wet: f64,
        racks: &[String],
        automated: &dyn Fn(&Param) -> bool,
    ) {
        for device in devices {
            if !device.on.on() && !automated(&device.on) {
                let why = if device.on.mapping.is_some() {
                    "switched off by its rack macro"
                } else {
                    "switched off"
                };
                self.drop_device(device, why);
                continue;
            }
            if is_midi_effect(device) {
                self.drop_device(device, "MIDI effects are not imported");
            } else if is_instrument(device) {
                if self.instrument.is_some() {
                    self.drop_device(device, "a second instrument on the track");
                } else if device.class == "InstrumentGroupDevice" {
                    self.instrument_rack(device, wet, racks, automated);
                } else {
                    self.instrument = Some(Source::Device {
                        device,
                        racks: racks.to_vec(),
                    });
                }
            } else if device.class == "AudioEffectGroupDevice" {
                self.effect_rack(device, wet, automated);
            } else {
                self.effects.push(Item { device, wet });
            }
        }
    }

    fn instrument_rack(
        &mut self,
        rack: &'a Device,
        wet: f64,
        racks: &[String],
        automated: &dyn Fn(&Param) -> bool,
    ) {
        let mut names = racks.to_vec();
        names.push(rack.label());
        let active: Vec<(&'a Chain, f64)> = rack
            .chains
            .iter()
            .map(|chain| (chain, chain_gain(rack, chain)))
            .filter(|(chain, gain)| *gain > 1e-6 && chain.devices.iter().any(is_instrument))
            .collect();
        match active.as_slice() {
            [] => self.drop_device(rack, "no chain plays"),
            [(chain, gain)] => {
                self.gain *= gain;
                self.walk(&chain.devices, wet, &names, automated);
            }
            layers => {
                let level = layers.iter().map(|(_, g)| g).sum::<f64>() / layers.len() as f64;
                self.gain *= level;
                self.instrument = Some(Source::Layers {
                    rack,
                    racks: racks.to_vec(),
                });
                for (chain, _) in layers {
                    for device in chain.devices.iter().filter(|d| !is_instrument(d)) {
                        self.drop_device(
                            device,
                            format!("inside the layer \"{}\" of a layered rack", chain.name),
                        );
                    }
                }
            }
        }
    }

    fn effect_rack(&mut self, rack: &'a Device, wet: f64, automated: &dyn Fn(&Param) -> bool) {
        let chains: Vec<(&'a Chain, f64)> = rack
            .chains
            .iter()
            .map(|chain| (chain, chain_gain(rack, chain)))
            .collect();
        let dry: f64 = chains
            .iter()
            .filter(|(chain, _)| chain.devices.is_empty())
            .map(|(_, gain)| gain)
            .sum();
        let main = chains
            .iter()
            .filter(|(chain, gain)| !chain.devices.is_empty() && *gain > 1e-6)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .copied();
        for (chain, gain) in &chains {
            let is_main = main.is_some_and(|(m, _)| std::ptr::eq(m, *chain));
            if !chain.devices.is_empty() && *gain > 1e-6 && !is_main {
                self.notes.push(format!(
                    "the parallel chain \"{}\" of {} was left out",
                    chain.name,
                    super::fx::describe(rack)
                ));
            }
        }
        let Some((chain, chain_level)) = main else {
            self.gain *= dry;
            if dry < 1e-6 {
                self.drop_device(rack, "no chain passes signal");
            }
            return;
        };
        let total = chain_level + dry;
        let share = chain_level / total;
        if dry > 1e-6 {
            self.notes.push(format!(
                "{} runs {:.0} % wet: its effects' mix scaled to match",
                super::fx::describe(rack),
                share * 100.0
            ));
        }
        self.gain *= total;
        self.walk(&chain.devices, wet * share, &[], automated);
    }
}
