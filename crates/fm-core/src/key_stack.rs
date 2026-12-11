//! The held-key stack for the one-note-at-a-time voice modes.

/// Keys held in mono and legato modes, oldest first, with those only the pedal holds marked.
#[derive(Clone, Copy, Debug)]
pub struct KeyStack {
    keys: [u8; 128],
    sustained: [bool; 128],
    len: usize,
}

impl Default for KeyStack {
    fn default() -> Self {
        Self {
            keys: [0; 128],
            sustained: [false; 128],
            len: 0,
        }
    }
}

impl KeyStack {
    pub fn press(&mut self, key: u8) {
        self.lift(key);
        if self.len < self.keys.len() {
            self.keys[self.len] = key;
            self.len += 1;
        }
    }

    pub fn sustain(&mut self, key: u8) {
        if self.contains(key) {
            self.sustained[key as usize & 127] = true;
        }
    }

    pub fn lift_sustained(&mut self) {
        let mut kept = 0;
        for index in 0..self.len {
            let key = self.keys[index];
            if self.sustained[key as usize & 127] {
                self.sustained[key as usize & 127] = false;
            } else {
                self.keys[kept] = key;
                kept += 1;
            }
        }
        self.len = kept;
    }

    pub fn lift(&mut self, key: u8) {
        if let Some(index) = self.keys[..self.len].iter().position(|&k| k == key) {
            self.keys.copy_within(index + 1..self.len, index);
            self.len -= 1;
        }
        self.sustained[key as usize & 127] = false;
    }

    pub fn contains(&self, key: u8) -> bool {
        self.keys[..self.len].contains(&key)
    }

    pub fn newest(&self) -> Option<u8> {
        self.len.checked_sub(1).map(|index| self.keys[index])
    }
}
