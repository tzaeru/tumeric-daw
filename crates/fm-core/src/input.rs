//! An operator's input box: which sources drive it, how two sources combine, and how deep the
//! combined signal modulates the operator.
//!
//! - One source connected: its signal as is.
//! - Parallel: `m = w1 · m1 + w2 · m2` with the balance weights.
//! - Series (first into second): the second source's latest sample re-evaluated with the first
//!   source's signal added to its phase, `m = gain₂ · wave₂(φ₂ + stack · m₁)`. The second
//!   source's own state is untouched, so another box can use it in parallel at the same time.
//!   If the second source is noise it has no phase to move and gives its signal unchanged. If
//!   it is off, it has no oscillator either: it passes on its own input, and the two add as in
//!   parallel at the centre.

use std::f32::consts::TAU;

use fx_core::smoothing::Smoother;

use crate::controls::OperatorControls;
use crate::modulation::{DepthRamps, ModInput};
use crate::operator::Operator;
use crate::patch::{InputMode, InputPatch, balance_weights};
use crate::smoothing;

pub(crate) struct InputControls {
    pub sources: [bool; 2],
    pub mode: InputMode,
    balance: Smoother,
    stack: Smoother,
    depths: DepthRamps,
}

/// One source as an input box sees it this sample.
pub(crate) struct Source<'a> {
    /// Its signal, or for a disabled A the input it passes on.
    pub output: f32,
    /// Its operator, if it ran as an oscillator this sample.
    pub oscillator: Option<(&'a Operator, &'a OperatorControls)>,
}

/// Per-voice state of one input box.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct InputState {
    /// The latest stacked lookup phase, to measure how fast it moves.
    stacked_lookup: Option<f64>,
}

impl InputControls {
    pub fn new(patch: &InputPatch, sample_rate: f32) -> Self {
        let ramp = |value| smoothing::ramp(value, sample_rate);
        Self {
            sources: patch.sources,
            mode: patch.mode,
            balance: ramp(patch.balance),
            stack: ramp(patch.stack),
            depths: DepthRamps::new(&patch.depths, sample_rate),
        }
    }

    pub fn apply(&mut self, patch: &InputPatch, snap: bool) {
        self.sources = patch.sources;
        self.mode = patch.mode;
        self.balance.set(patch.balance, snap);
        self.stack.set(patch.stack, snap);
        self.depths.apply(&patch.depths, snap);
    }

    pub fn advance(&mut self) {
        self.balance.next();
        self.stack.next();
        self.depths.advance();
    }

    /// The combined signal of the connected sources, before the depths.
    pub fn combine(&self, sources: [Source; 2], state: &mut InputState) -> f32 {
        let [first, second] = &sources;
        let stack = |into: &Source, from: &Source, state: &mut InputState| match into.oscillator {
            Some((operator, controls)) => {
                let offset = self.stack.value() * from.output / TAU;
                operator.stacked(controls, offset as f64, &mut state.stacked_lookup)
            }
            None => from.output + into.output,
        };
        match (self.sources, self.mode) {
            ([true, true], InputMode::FirstIntoSecond) => return stack(second, first, state),
            ([true, true], InputMode::SecondIntoFirst) => return stack(first, second, state),
            _ => {}
        }
        state.stacked_lookup = None;
        match self.sources {
            [false, false] => 0.0,
            [true, false] => first.output,
            [false, true] => second.output,
            [true, true] => {
                let weights = balance_weights(self.balance.value());
                weights[0] * first.output + weights[1] * second.output
            }
        }
    }

    /// How the combined signal drives the operator.
    pub fn drive(&self, combined: f32) -> ModInput {
        self.depths.current().drive(combined)
    }
}
