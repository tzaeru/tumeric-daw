//! Arrangement automation as automation lanes, and the tempo envelope as a tempo map.

use super::fx::ValueMap;
use super::units::ticks;
use crate::als::{Envelope, EnvelopeEvent};
use song::{AutomationPoint, Curve, TempoChange, Tick};

/// Lane points for an envelope, each value passed through `convert`.
///
/// Live ramps float events linearly and holds bool events; two events on one beat are a
/// step. Our lanes shape the segment leaving each point, so a step becomes the old value one
/// tick early and the new value on the beat.
pub fn lane_points(envelope: &Envelope, convert: impl Fn(f64) -> f64) -> Vec<AutomationPoint> {
    let events = &envelope.events;
    let mut points: Vec<AutomationPoint> = Vec::new();
    let mut push = |point: AutomationPoint| match points.last_mut() {
        Some(last) if last.tick == point.tick => *last = point,
        Some(last) if last.tick > point.tick => {}
        _ => points.push(point),
    };
    for (index, event) in events.iter().enumerate() {
        let tick = ticks(event.time);
        let next = events.get(index + 1);
        let value = convert(event.value);
        if next.is_some_and(|n| ticks(n.time) == tick) {
            if tick > 0 {
                push(AutomationPoint {
                    tick: tick - 1,
                    value,
                    curve: Curve::Step,
                });
            }
            continue;
        }
        let curve = if event.ramps && next.is_some_and(|n: &EnvelopeEvent| ticks(n.time) > tick) {
            Curve::Linear
        } else {
            Curve::Step
        };
        push(AutomationPoint { tick, value, curve });
    }
    points
}

/// Whether a lane would only ever hold one value.
pub fn is_flat(points: &[AutomationPoint]) -> bool {
    points
        .windows(2)
        .all(|w| (w[0].value - w[1].value).abs() <= 1e-9 * w[0].value.abs().max(1.0))
}

/// Our plain value for a Live value, as the CLAP value a lane stores.
pub fn clap_converter(plugin: &str, param: &str, map: ValueMap) -> Option<impl Fn(f64) -> f64> {
    let kind = crate::contract::kind(plugin, param)?;
    Some(move |value: f64| kind.clap_value(map.apply(value)))
}

/// The tempo map of `(beat, bpm)` events in file order, as the starting tempo and the changes
/// after it: steps stay steps; ramps (none in these sets) become a step per beat at the ramp's
/// mid-beat tempo.
pub fn tempo_map(events: &[(f64, f64)]) -> (f64, Vec<TempoChange>, bool) {
    let Some(&(_, first)) = events.first() else {
        return (120.0, Vec::new(), false);
    };
    let mut changes: Vec<TempoChange> = Vec::new();
    let mut current = first;
    let mut ramped = false;
    let mut change = |tick: Tick, bpm: f64, current: &mut f64| {
        if (bpm - *current).abs() < 1e-9 {
            return;
        }
        *current = bpm;
        if tick == 0 {
            return;
        }
        match changes.last_mut() {
            Some(last) if last.tick == tick => last.bpm = bpm,
            _ => changes.push(TempoChange { tick, bpm }),
        }
    };
    let mut start_bpm = first;
    for pair in events.windows(2) {
        let ((t0, v0), (t1, v1)) = (pair[0], pair[1]);
        if t1 <= t0 + 1e-9 || (v1 - v0).abs() < 1e-9 {
            change(ticks(t1), v1, &mut current);
            continue;
        }
        ramped = true;
        let mut beat = t0;
        while beat < t1 - 1e-9 {
            let mid = (beat + 0.5).min((beat + t1) / 2.0);
            let bpm = v0 + (v1 - v0) * (mid - t0) / (t1 - t0);
            if ticks(beat) == 0 {
                start_bpm = bpm;
                current = bpm;
            } else {
                change(ticks(beat), bpm, &mut current);
            }
            beat += 1.0;
        }
        change(ticks(t1), v1, &mut current);
    }
    (start_bpm, changes, ramped)
}
