//! MIDI keyboard input through midir. Every input port is opened; notes arrive on a channel
//! the GUI thread drains, since the engine handle lives there.

use std::sync::mpsc::{Receiver, Sender, channel};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MidiNote {
    On { key: u8, velocity: f32 },
    Off { key: u8 },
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
        _ => None,
    }
}

/// Open connections to MIDI inputs.
pub struct MidiInput {
    connections: Vec<midir::MidiInputConnection<()>>,
    /// Names of the connected ports.
    pub ports: Vec<String>,
    notes: Receiver<MidiNote>,
}

impl MidiInput {
    /// Connects to every input port except ALSA's "Midi Through". `wake` runs on midir's
    /// thread after each note, e.g. to request a GUI repaint.
    pub fn connect_all(wake: impl Fn() + Send + Clone + 'static) -> Result<Self, String> {
        let (sender, notes) = channel();
        let probe = midir::MidiInput::new("music-maker").map_err(|e| e.to_string())?;
        let count = probe.ports().len();
        let mut connections = Vec::new();
        let mut ports = Vec::new();
        for index in 0..count {
            let Ok(input) = midir::MidiInput::new("music-maker") else {
                continue;
            };
            let Some(port) = input.ports().get(index).cloned() else {
                continue;
            };
            let name = input
                .port_name(&port)
                .unwrap_or_else(|_| format!("port {index}"));
            if name.contains("Midi Through") {
                continue;
            }
            let sender: Sender<MidiNote> = sender.clone();
            let wake = wake.clone();
            let callback = move |_: u64, message: &[u8], _: &mut ()| {
                if let Some(note) = parse(message) {
                    let _ = sender.send(note);
                    wake();
                }
            };
            if let Ok(connection) = input.connect(&port, "music-maker-in", callback, ()) {
                connections.push(connection);
                ports.push(name);
            }
        }
        Ok(Self {
            connections,
            ports,
            notes,
        })
    }

    pub fn is_connected(&self) -> bool {
        !self.connections.is_empty()
    }

    /// Notes received since the last call.
    pub fn drain(&self) -> Vec<MidiNote> {
        self.notes.try_iter().collect()
    }
}
