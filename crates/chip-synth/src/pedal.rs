//! The sustain pedal (MIDI CC 64), handled before notes reach the synth: while it is down,
//! note-offs are held back, and lifting it sends those of keys no longer pressed.

/// Which held-back note-offs are waiting for the pedal.
#[derive(Clone, Copy, Debug)]
pub struct SustainPedal {
    down: bool,
    /// Keys let go of while the pedal was down.
    waiting: [bool; 128],
}

impl Default for SustainPedal {
    fn default() -> Self {
        Self {
            down: false,
            waiting: [false; 128],
        }
    }
}

impl SustainPedal {
    /// A key went down: it is pressed again, so lifting the pedal must not release it.
    pub fn press(&mut self, key: u8) {
        self.waiting[key as usize & 127] = false;
    }

    /// A key went up. Returns whether the note-off goes through now.
    pub fn lift(&mut self, key: u8) -> bool {
        if self.down {
            self.waiting[key as usize & 127] = true;
        }
        !self.down
    }

    /// The pedal moved. Lifting it calls `release` for every key it was holding.
    pub fn set(&mut self, down: bool, mut release: impl FnMut(u8)) {
        self.down = down;
        if down {
            return;
        }
        for key in 0..128u8 {
            if std::mem::take(&mut self.waiting[key as usize]) {
                release(key);
            }
        }
    }

    /// Forgets the held-back note-offs (everything was released some other way), keeping the
    /// pedal's position.
    pub fn forget(&mut self) {
        self.waiting = [false; 128];
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
