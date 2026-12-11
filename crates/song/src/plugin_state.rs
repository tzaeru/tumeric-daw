//! Plugin state in song files: the base64 bytes with the length and CRC-32 they were saved
//! with, so damage is noticed when the song is loaded rather than by the plugin.

use crate::state_bytes;
use serde::{Deserialize, Serialize};

/// The form a state takes in version 2 files.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredState {
    length: u64,
    crc32: u32,
    data: String,
}

/// Either form a song file may hold: version 2's checked state or version 1's bare base64.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum AnyState {
    Checked(StoredState),
    Plain(String),
}

/// A saved state that did not survive storage: its text is not valid base64, or its length
/// or checksum differs from what was recorded. The slot keeps it so saving writes it back
/// exactly as read; see [`PluginSlot::state_problem`](crate::PluginSlot::state_problem).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateDamage {
    pub problem: String,
    /// The bytes as decoded when loaded (`None` if they did not decode). While the slot's
    /// state is still these bytes, the damaged form is what gets saved.
    pub(crate) decoded: Option<Vec<u8>>,
    pub(crate) stored: StoredState,
}

impl AnyState {
    /// The state's bytes, and what is wrong with them if anything.
    pub(crate) fn read(self) -> (Option<Vec<u8>>, Option<StateDamage>) {
        let (stored, checked) = match self {
            AnyState::Checked(stored) => (stored, true),
            AnyState::Plain(data) => {
                let stored = StoredState {
                    length: 0,
                    crc32: 0,
                    data,
                };
                (stored, false)
            }
        };
        let damage = match state_bytes::decode(&stored.data) {
            Err(error) => {
                let problem = format!("the saved state is not valid base64 ({error})");
                stored.damaged(None, problem)
            }
            // A version 1 state has no checksum: trust what decodes.
            Ok(bytes) => match checked.then(|| stored.check(&bytes)).flatten() {
                None => return (Some(bytes), None),
                Some(problem) => stored.damaged(Some(bytes), problem),
            },
        };
        (damage.decoded.clone(), Some(damage))
    }
}

impl StoredState {
    pub(crate) fn of(bytes: &[u8]) -> Self {
        Self {
            length: bytes.len() as u64,
            crc32: crc32(bytes),
            data: state_bytes::encode(bytes),
        }
    }

    fn damaged(self, decoded: Option<Vec<u8>>, problem: String) -> StateDamage {
        StateDamage {
            problem,
            decoded,
            stored: self,
        }
    }

    fn check(&self, bytes: &[u8]) -> Option<String> {
        if bytes.len() as u64 != self.length {
            return Some(format!(
                "the saved state is {} bytes long, but {} were saved",
                bytes.len(),
                self.length
            ));
        }
        let crc = crc32(bytes);
        (crc != self.crc32).then(|| {
            format!(
                "the saved state's checksum is {crc:08x}, but {:08x} was saved",
                self.crc32
            )
        })
    }
}

/// The CLAP id nih-plug gives the parameter with string id `id` (its `hash_param_id`, a 31-bit
/// Java string hash). Automation lanes and plugin states refer to parameters by these ids.
pub fn clap_param_id(id: &str) -> u32 {
    let hash = id.bytes().fold(0u32, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(byte as u32)
    });
    hash & !(1 << 31)
}

/// CRC-32 (IEEE 802.3, as zlib and PNG use).
pub fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    !bytes.iter().fold(!0u32, |crc, &b| {
        TABLE[((crc ^ b as u32) & 0xff) as usize] ^ (crc >> 8)
    })
}
