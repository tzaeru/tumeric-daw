//! MIDI keyboard input through midir. Every input port is opened, also those plugged in
//! later; notes arrive on a channel the GUI thread drains, since the engine handle lives there.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

/// How often to look for keyboards that were plugged in or out: more often than a cable that
/// comes loose is back, as the port then has the same name and id as before.
const LOOK_EVERY: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MidiNote {
    On {
        key: u8,
        velocity: f32,
    },
    Off {
        key: u8,
    },
    /// All of the keyboard's notes end: its panic button, for one.
    AllOff,
}

/// Reads a note on or off from a MIDI message on any channel. A note on with velocity 0 is
/// a note off.
pub fn parse(message: &[u8]) -> Option<MidiNote> {
    let [status, key, velocity, ..] = *message else {
        return None;
    };
    let key = key & 0x7f;
    match status & 0xf0 {
        0x90 if velocity > 0 => Some(MidiNote::On {
            key,
            velocity: (velocity & 0x7f) as f32 / 127.0,
        }),
        0x80 | 0x90 => Some(MidiNote::Off { key }),
        // All sound off, all notes off.
        0xb0 if matches!(key, 120 | 123) => Some(MidiNote::AllOff),
        _ => None,
    }
}

/// The keys held on one keyboard, so that they can be let go when it does not say so itself.
#[derive(Clone, Debug, Default)]
pub struct HeldKeys(BTreeSet<u8>);

impl HeldKeys {
    /// Takes note of `note` and passes on what to play, in notes on and off.
    pub fn follow(&mut self, note: MidiNote) -> Vec<MidiNote> {
        match note {
            MidiNote::On { key, .. } => {
                self.0.insert(key);
            }
            MidiNote::Off { key } => {
                self.0.remove(&key);
            }
            MidiNote::AllOff => return self.release(),
        }
        vec![note]
    }

    /// Lets every key go.
    pub fn release(&mut self) -> Vec<MidiNote> {
        let keys = std::mem::take(&mut self.0);
        keys.into_iter().map(|key| MidiNote::Off { key }).collect()
    }
}

struct Keyboard {
    /// The port's id with the system, which no other port has at the same time.
    port: String,
    name: String,
    held: HeldKeys,
    /// Open for as long as it is kept.
    _connection: midir::MidiInputConnection<()>,
}

/// What [`MidiInput::look`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Names of the keyboards that are there now and were not.
    pub plugged_in: Vec<String>,
    pub unplugged: Vec<String>,
}

/// Open connections to MIDI inputs.
pub struct MidiInput {
    /// Lists the ports.
    probe: midir::MidiInput,
    keyboards: Vec<Keyboard>,
    /// Ports that would not open, not to be tried again while they are there.
    refused: Vec<String>,
    /// Given to each connection: the port's id and what it plays.
    sender: Sender<(String, MidiNote)>,
    notes: Receiver<(String, MidiNote)>,
    wake: Arc<dyn Fn() + Send + Sync>,
    last_look: Instant,
}

impl MidiInput {
    /// Connects to every input port except ALSA's "Midi Through". `wake` runs on midir's
    /// thread after each note, e.g. to request a GUI repaint.
    pub fn connect_all(wake: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let (sender, notes) = channel();
        let mut input = Self {
            probe: midir::MidiInput::new("music-maker").map_err(|e| e.to_string())?,
            keyboards: Vec::new(),
            refused: Vec::new(),
            sender,
            notes,
            wake: Arc::new(wake),
            last_look: Instant::now(),
        };
        input.look();
        Ok(input)
    }

    /// Names of the connected ports.
    pub fn ports(&self) -> Vec<String> {
        self.keyboards.iter().map(|k| k.name.clone()).collect()
    }

    /// Notes received since the last call, and the ends of those held on a keyboard that is
    /// gone. Looks for keyboards plugged in or out every now and then.
    pub fn poll(&mut self) -> (Vec<MidiNote>, Changes) {
        let mut played = self.drain();
        let mut changes = Changes::default();
        if self.last_look.elapsed() >= LOOK_EVERY {
            let (released, found) = self.look();
            played.extend(released);
            changes = found;
        }
        (played, changes)
    }

    fn drain(&mut self) -> Vec<MidiNote> {
        let mut played = Vec::new();
        for (port, note) in self.notes.try_iter() {
            // One from a keyboard that is gone would never end.
            if let Some(keyboard) = self.keyboards.iter_mut().find(|k| k.port == port) {
                played.extend(keyboard.held.follow(note));
            }
        }
        played
    }

    /// Opens the ports that are new and closes those that are gone, letting their keys go.
    fn look(&mut self) -> (Vec<MidiNote>, Changes) {
        self.last_look = Instant::now();
        let ports = self.probe.ports();
        let there = |id: &String| ports.iter().any(|port| port.id() == *id);
        let mut changes = Changes::default();
        let mut released = Vec::new();
        self.keyboards.retain_mut(|keyboard| {
            let stays = there(&keyboard.port);
            if !stays {
                released.extend(keyboard.held.release());
                changes.unplugged.push(keyboard.name.clone());
            }
            stays
        });
        self.refused.retain(there);
        for port in &ports {
            let id = port.id();
            if self.refused.contains(&id) || self.keyboards.iter().any(|k| k.port == id) {
                continue;
            }
            match self.open(port, &id) {
                Some(keyboard) => {
                    changes.plugged_in.push(keyboard.name.clone());
                    self.keyboards.push(keyboard);
                }
                None => self.refused.push(id),
            }
        }
        (released, changes)
    }

    fn open(&self, port: &midir::MidiInputPort, id: &str) -> Option<Keyboard> {
        let input = midir::MidiInput::new("music-maker").ok()?;
        let name = input.port_name(port).unwrap_or_else(|_| id.to_owned());
        if name.contains("Midi Through") {
            return None;
        }
        let (sender, wake, from) = (self.sender.clone(), self.wake.clone(), id.to_owned());
        let callback = move |_: u64, message: &[u8], _: &mut ()| {
            if let Some(note) = parse(message) {
                let _ = sender.send((from.clone(), note));
                wake();
            }
        };
        Some(Keyboard {
            port: id.to_owned(),
            name,
            held: HeldKeys::default(),
            _connection: input.connect(port, "music-maker-in", callback, ()).ok()?,
        })
    }
}
