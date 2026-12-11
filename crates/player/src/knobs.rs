//! Plugin parameter changes as undo steps. Turns of a plugin's own controls (reported by the
//! plugin, with or without CLAP gestures) and of the plugin panel's controls gather here until
//! the controls rest, then become one step.

use song::SlotId;

/// How long, in seconds, no control is held and nothing changes before the changes so far
/// become one undo step.
pub const QUIET: f64 = 0.5;

/// One parameter's value before and after a step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnobChange {
    pub slot: SlotId,
    pub param_id: u32,
    pub before: f64,
    pub after: f64,
}

/// Parameters changed together, as one undo step.
#[derive(Clone, Debug, PartialEq)]
pub struct KnobStep {
    /// What the step did, e.g. "Cutoff 0.42 → 0.61 (Tumeric FM, track Bass)".
    pub label: String,
    pub changes: Vec<KnobChange>,
}

/// The changes not yet an undo step, and the clock that decides when they become one.
#[derive(Debug, Default)]
pub struct KnobTurns {
    /// Seconds since the studio started, advanced every frame.
    now: f64,
    /// When something last changed or was let go.
    last: f64,
    changes: Vec<KnobChange>,
    /// Controls held in a plugin's editor (between CLAP gesture begin and end).
    held: Vec<(SlotId, u32)>,
    /// A control of the plugin panel is held (the mouse button is down).
    panel_held: bool,
}

impl KnobTurns {
    pub fn advance(&mut self, seconds: f64) {
        self.now += seconds;
    }

    pub fn grab(&mut self, slot: SlotId, param_id: u32) {
        if !self.held.contains(&(slot, param_id)) {
            self.held.push((slot, param_id));
        }
    }

    pub fn release(&mut self, slot: SlotId, param_id: u32) {
        self.held.retain(|&held| held != (slot, param_id));
        self.last = self.now;
    }

    /// Lets go of a plugin's held controls, e.g. when its editor closes.
    pub fn release_slot(&mut self, slot: SlotId) {
        self.held.retain(|&(s, _)| s != slot);
    }

    /// A parameter changed from `before` to `after`; `panel` when the plugin panel changed it.
    pub fn changed(&mut self, slot: SlotId, param_id: u32, before: f64, after: f64, panel: bool) {
        self.panel_held |= panel;
        self.last = self.now;
        match (self.changes.iter_mut()).find(|c| (c.slot, c.param_id) == (slot, param_id)) {
            Some(change) => change.after = after,
            None => self.changes.push(KnobChange {
                slot,
                param_id,
                before,
                after,
            }),
        }
    }

    /// The mouse button is up: the plugin panel's controls are let go.
    pub fn release_panel(&mut self) {
        if std::mem::take(&mut self.panel_held) {
            self.last = self.now;
        }
    }

    /// Whether changes are waiting to become a step.
    pub fn pending(&self) -> bool {
        !self.changes.is_empty()
    }

    /// The changes that make a step: once nothing is held and nothing changed for
    /// [`QUIET`] seconds, or at once when `now` (before an undo or a song edit). Changes that
    /// came back to where they started are left out.
    pub fn finish(&mut self, now: bool) -> Option<Vec<KnobChange>> {
        let resting = self.held.is_empty() && !self.panel_held && self.now - self.last >= QUIET;
        if !now && !resting {
            return None;
        }
        let changes: Vec<KnobChange> = std::mem::take(&mut self.changes)
            .into_iter()
            .filter(|c| c.before != c.after)
            .collect();
        (!changes.is_empty()).then_some(changes)
    }

    /// Forgets everything pending, e.g. when another song opens.
    pub fn clear(&mut self) {
        self.changes.clear();
        self.held.clear();
        self.panel_held = false;
    }
}
