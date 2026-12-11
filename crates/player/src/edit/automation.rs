//! Automation lanes and their points: plugin parameter lanes and note lanes (velocity and
//! timing). Points stay sorted by tick with at most one per tick.

use super::{keep_only, remove_at};
use song::{
    AutomationLane, AutomationPoint, Curve, NoteLane, NoteTarget, ParamTarget, Pattern, Tick,
};

/// One lane of a pattern: a note lane or a plugin parameter's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LaneKey {
    Note(NoteTarget),
    Param(ParamTarget),
}

/// The points of the lane `key`, if the pattern has it.
pub fn points_mut(pattern: &mut Pattern, key: LaneKey) -> Option<&mut Vec<AutomationPoint>> {
    match key {
        LaneKey::Param(target) => pattern
            .automation
            .iter_mut()
            .find(|l| l.target == target)
            .map(|l| &mut l.points),
        LaneKey::Note(target) => pattern
            .note_lanes
            .iter_mut()
            .find(|l| l.target == target)
            .map(|l| &mut l.points),
    }
}

/// Every lane of the pattern, note lanes first (velocity, then timing), with its points.
pub fn lanes(pattern: &Pattern) -> Vec<(LaneKey, &[AutomationPoint])> {
    let notes = NoteTarget::ALL.into_iter().filter_map(|target| {
        let lane = pattern.note_lane(target)?;
        Some((LaneKey::Note(target), lane.points.as_slice()))
    });
    let params = pattern
        .automation
        .iter()
        .map(|l| (LaneKey::Param(l.target), l.points.as_slice()));
    notes.chain(params).collect()
}

/// Adds a lane for `target` starting at `value`, or returns the existing one.
pub fn add_lane(pattern: &mut Pattern, target: ParamTarget, value: f64) -> usize {
    if let Some(index) = pattern.automation.iter().position(|l| l.target == target) {
        return index;
    }
    pattern.automation.push(AutomationLane {
        target,
        points: vec![first_point(value)],
    });
    pattern.automation.len() - 1
}

/// Adds a note lane for `target` that leaves the notes as drawn, or keeps the existing one.
/// Returns whether it added one.
pub fn add_note_lane(pattern: &mut Pattern, target: NoteTarget) -> bool {
    if pattern.note_lane(target).is_some() {
        return false;
    }
    pattern.note_lanes.push(NoteLane {
        target,
        points: vec![first_point(target.neutral())],
    });
    // The order lanes show in.
    pattern.note_lanes.sort_by_key(|l| l.target as u8);
    true
}

fn first_point(value: f64) -> AutomationPoint {
    AutomationPoint {
        tick: 0,
        value,
        curve: Curve::Step,
    }
}

pub fn remove_lane(pattern: &mut Pattern, target: ParamTarget) -> bool {
    keep_only(&mut pattern.automation, |l| l.target != target)
}

/// Removes the lane `key`; returns whether there was one.
pub fn remove(pattern: &mut Pattern, key: LaneKey) -> bool {
    match key {
        LaneKey::Param(target) => remove_lane(pattern, target),
        LaneKey::Note(target) => keep_only(&mut pattern.note_lanes, |l| l.target != target),
    }
}

/// Adds a point, replacing one on the same tick; returns its index.
pub fn add_point(points: &mut Vec<AutomationPoint>, tick: Tick, value: f64, curve: Curve) -> usize {
    let point = AutomationPoint { tick, value, curve };
    match points.binary_search_by_key(&tick, |p| p.tick) {
        Ok(index) => {
            points[index] = point;
            index
        }
        Err(index) => {
            points.insert(index, point);
            index
        }
    }
}

/// Moves a point to `tick` and `value`, keeping the order. A point never lands on another
/// point's tick: it stays at its own tick instead. Returns the point's new index.
pub fn move_point(
    points: &mut Vec<AutomationPoint>,
    index: usize,
    tick: Tick,
    value: f64,
) -> usize {
    let Some(point) = points.get(index).copied() else {
        return index;
    };
    let occupied = points
        .iter()
        .enumerate()
        .any(|(i, p)| i != index && p.tick == tick);
    let tick = if occupied { point.tick } else { tick };
    points.remove(index);
    add_point(points, tick, value, point.curve)
}

pub fn remove_point(points: &mut Vec<AutomationPoint>, index: usize) -> bool {
    remove_at(points, index)
}

pub fn toggle_curve(points: &mut [AutomationPoint], index: usize) -> bool {
    let Some(point) = points.get_mut(index) else {
        return false;
    };
    point.curve = match point.curve {
        Curve::Step => Curve::Linear,
        Curve::Linear => Curve::Step,
    };
    true
}

/// How far the note lanes move the note drawn at `tick` (pattern-relative), in milliseconds:
/// what a timing lane reads there, within its range. 0 without a timing lane.
pub fn timing_offset_ms(pattern: &Pattern, tick: Tick) -> f64 {
    let range = NoteTarget::Timing.range();
    pattern
        .note_lane(NoteTarget::Timing)
        .and_then(|lane| lane.value_at(tick as f64))
        .map_or(0.0, |ms| ms.clamp(*range.start(), *range.end()))
}
