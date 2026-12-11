//! Cross-chain routing: which operators run, and which connections carry modulation.
//!
//! Each A takes B1 and/or B2 in its input box; each carrier takes A1 and/or A2. A disabled A
//! outputs its input box's combined signal, so a B can still reach a carrier; a disabled B
//! outputs nothing. An operator runs only if it reaches a carrier that is heard; the rest are
//! skipped and their envelopes wait.

/// The switches that decide the routing; index 0 is chain 1, index 1 chain 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Routing {
    /// Whether each carrier is heard (its chain is on).
    pub carriers: [bool; 2],
    pub a_enabled: [bool; 2],
    pub b_enabled: [bool; 2],
    /// `carrier_sources[carrier][a]`: that carrier's input box takes that A.
    pub carrier_sources: [[bool; 2]; 2],
    /// `a_sources[a][b]`: that A's input box takes that B.
    pub a_sources: [[bool; 2]; 2],
}

/// What a `Routing` makes run and sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reach {
    /// Carriers that are heard.
    pub carriers: [bool; 2],
    /// A's that reach a heard carrier: they run if on, or pass their input on if off.
    pub a: [bool; 2],
    /// B's that are on and reach a heard carrier.
    pub b: [bool; 2],
    /// A's whose output is not silent: they reach a carrier and are on or pass on a running B.
    pub a_active: [bool; 2],
    /// `into_a[a][b]`: connected B → A routes that carry modulation toward something heard.
    pub into_a: [[bool; 2]; 2],
    /// `into_carrier[carrier][a]`: connected A → carrier routes that carry modulation.
    pub into_carrier: [[bool; 2]; 2],
}

impl Routing {
    pub fn reach(&self) -> Reach {
        let carriers = self.carriers;
        let a = [0, 1].map(|j| (0..2).any(|c| carriers[c] && self.carrier_sources[c][j]));
        let b = [0, 1].map(|j| self.b_enabled[j] && (0..2).any(|i| a[i] && self.a_sources[i][j]));
        let a_active = [0, 1]
            .map(|i| a[i] && (self.a_enabled[i] || (0..2).any(|j| b[j] && self.a_sources[i][j])));
        let into_a = [0, 1].map(|i| [0, 1].map(|j| self.a_sources[i][j] && a[i] && b[j]));
        let into_carrier = [0, 1]
            .map(|c| [0, 1].map(|j| self.carrier_sources[c][j] && carriers[c] && a_active[j]));
        Reach {
            carriers,
            a,
            b,
            a_active,
            into_a,
            into_carrier,
        }
    }
}
