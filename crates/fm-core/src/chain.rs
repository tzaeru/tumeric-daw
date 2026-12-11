//! One chain's three operators within a voice. `Voice::render` wires them together.

use crate::operator::Operator;
use crate::voices::hash_seed;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ChainVoice {
    pub carrier: Operator,
    pub mod_a: Operator,
    pub mod_b: Operator,
}

impl ChainVoice {
    pub fn new() -> Self {
        Self {
            carrier: Operator::new(0),
            mod_a: Operator::new(0),
            mod_b: Operator::new(0),
        }
    }

    pub fn start(&mut self, seed: u32) {
        self.carrier.start(hash_seed(seed));
        self.mod_a.start(hash_seed(seed.wrapping_add(1)));
        self.mod_b.start(hash_seed(seed.wrapping_add(2)));
    }

    pub fn retrigger(&mut self) {
        self.operators().for_each(Operator::retrigger);
    }

    pub fn release(&mut self) {
        self.operators().for_each(Operator::release);
    }

    pub fn is_silent(&self) -> bool {
        self.carrier.is_idle()
    }

    pub fn loudness(&self) -> f32 {
        self.carrier.envelope_level()
    }

    fn operators(&mut self) -> impl Iterator<Item = &mut Operator> {
        [&mut self.carrier, &mut self.mod_a, &mut self.mod_b].into_iter()
    }
}
