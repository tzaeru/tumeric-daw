//! Plugin delay compensation, worked out on the main thread: from the latency each plugin
//! reports, how long to hold back every track so that all reach the mix together, and how to
//! line up each sidechain with the sound it shapes.
//!
//! A chain is as late as its plugins' latencies add up to. Every track waits for the latest
//! one. A plugin's sidechain should hear its key track as late as the plugin's own input is:
//! a key that is earlier is delayed, and for one that is later the input waits, which makes
//! the rest of that chain later too. Bypassed plugins and ones that did not load pass their
//! input on at once, and count as no latency.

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TrackPlan {
    /// How late the chain's output is.
    pub latency: usize,
    /// How long that output waits before the mix.
    pub delay: usize,
    /// Per link.
    pub links: Vec<Alignment>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Per track, in the order given.
    pub tracks: Vec<TrackPlan>,
    /// Per master effect.
    pub master: Vec<Alignment>,
    /// How late the engine's output is: the latest track's chain and the master's.
    pub output: usize,
}

/// The plan for `tracks`, given in render order (a sidechain is lined up only with a track
/// before its own, the only kind it hears), and the `master` chain. No delay is longer than
/// `reach`.
pub(crate) fn plan(tracks: &[(TrackId, Vec<Link>)], master: &[Link], reach: usize) -> Plan {
    let mut late: HashMap<TrackId, usize> = HashMap::new();
    let mut plans = Vec::with_capacity(tracks.len());
    for (id, links) in tracks {
        let mut at = 0;
        let alignments = links
            .iter()
            .map(|link| {
                let alignment = align(link, at, &late, reach);
                at += alignment.input_delay + link.latency;
                alignment
            })
            .collect();
        late.insert(*id, at);
        plans.push(TrackPlan {
            latency: at,
            delay: 0,
            links: alignments,
        });
    }
    let latest = plans.iter().map(|p| p.latency).max().unwrap_or(0);
    for plan in &mut plans {
        plan.delay = (latest - plan.latency).min(reach);
    }
    let mut at = latest;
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
        master,
        output: at,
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
