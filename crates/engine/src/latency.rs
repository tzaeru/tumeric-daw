//! Plugin delay compensation, worked out on the main thread: from the latency each plugin
//! reports, how long to hold back every track so that all reach the mix together, and how to
//! line up each sidechain with the sound it shapes.
//!
//! A chain is as late as its plugins' latencies add up to. Wherever sounds meet (the mix, or
//! a track that others go into), each waits for the latest one. A plugin's sidechain should
//! hear its key track as late as the plugin's own input is: a key that is earlier is delayed,
//! and for one that is later the input waits, which makes the rest of that chain later too.
//! Bypassed plugins and ones that did not load pass their input on at once, and count as no
//! latency.

use song::TrackId;
use std::collections::HashMap;

/// One plugin of a chain, as the plan sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Link {
    /// What the plugin reports, in frames; 0 while it is bypassed.
    pub latency: usize,
    /// The track its sidechain hears, while it is not bypassed.
    pub key: Option<TrackId>,
    /// An instrument has no input that could wait for a late key.
    pub instrument: bool,
}

/// How one plugin's sidechain is lined up with its input, in frames. At most one is not zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Alignment {
    /// The key is heard this much late.
    pub key_delay: usize,
    /// The input waits this long in front of the plugin.
    pub input_delay: usize,
}

/// One track, as the plan sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Strip {
    pub id: TrackId,
    /// Its instrument, if there is one, then its effects.
    pub links: Vec<Link>,
    /// The tracks whose sound comes in, in front of the effects.
    pub fed_by: Vec<TrackId>,
    /// It has a sound of its own, which waits for what comes in later.
    pub sounds: bool,
    /// Its sound goes straight to the mix.
    pub to_mix: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TrackPlan {
    /// How late the sound is in front of the effects, where others come in.
    pub input: usize,
    /// How long the track's own sound waits there.
    pub source_delay: usize,
    /// How late the chain's output is.
    pub latency: usize,
    /// Per link.
    pub links: Vec<Alignment>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Per track, in the order given.
    pub tracks: Vec<TrackPlan>,
    /// How late the mix is: as late as the latest track that goes into it.
    pub mix: usize,
    /// Per master effect.
    pub master: Vec<Alignment>,
    /// How late the engine's output is: the mix and the master's chain.
    pub output: usize,
    reach: usize,
}

impl Plan {
    /// How long the sound of the track at `index` waits to meet others that are `input` late.
    pub fn held_back(&self, index: usize, input: usize) -> usize {
        let late = self.tracks[index].latency;
        input.saturating_sub(late).min(self.reach)
    }
}

/// The plan for `tracks`, given in render order (a sidechain is lined up only with a track
/// before its own, the only kind it hears, and so is what comes in), and the `master` chain.
/// No delay is longer than `reach`.
pub(crate) fn plan(tracks: &[Strip], master: &[Link], reach: usize) -> Plan {
    let mut late: HashMap<TrackId, usize> = HashMap::new();
    let mut plans = Vec::with_capacity(tracks.len());
    let mut mix = 0;
    for strip in tracks {
        let mut plan = TrackPlan::default();
        let mut at = 0;
        let (instrument, effects) = match strip.links.split_first() {
            Some((first, effects)) if first.instrument => (Some(first), effects),
            _ => (None, &strip.links[..]),
        };
        if let Some(link) = instrument {
            plan.links.push(align(link, at, &late, reach));
            at += link.latency;
        }
        let incoming = strip.fed_by.iter().filter_map(|id| late.get(id)).max();
        plan.input = at.max(incoming.copied().unwrap_or(0));
        if strip.sounds {
            plan.source_delay = (plan.input - at).min(reach);
        }
        at = plan.input;
        for link in effects {
            let alignment = align(link, at, &late, reach);
            at += alignment.input_delay + link.latency;
            plan.links.push(alignment);
        }
        plan.latency = at;
        late.insert(strip.id, at);
        if strip.to_mix {
            mix = mix.max(at);
        }
        plans.push(plan);
    }
    let mut at = mix;
    let master = master
        .iter()
        .map(|link| {
            let alignment = align(link, at, &late, reach);
            at += link.latency;
            Alignment {
                input_delay: 0,
                ..alignment
            }
        })
        .collect();
    Plan {
        tracks: plans,
        mix,
        master,
        output: at,
        reach,
    }
}

/// Lines `link`'s key up with its input, which is `at` frames late.
fn align(link: &Link, at: usize, late: &HashMap<TrackId, usize>, reach: usize) -> Alignment {
    let Some(&key) = link.key.and_then(|track| late.get(&track)) else {
        return Alignment::default();
    };
    if key <= at {
        Alignment {
            key_delay: (at - key).min(reach),
            input_delay: 0,
        }
    } else if link.instrument {
        Alignment::default()
    } else {
        Alignment {
            key_delay: 0,
            input_delay: (key - at).min(reach),
        }
    }
}
