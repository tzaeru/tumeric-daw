//! The computer keyboard as a piano.

use eframe::egui::Key;

/// Semitones above the keyboard's base C for a key in the two piano rows, by physical
/// position (US layout names): `Z S X D C V ...` from the base C, `Q 2 W 3 E ...` an octave up.
fn qwerty_semitone(key: Key) -> Option<i32> {
    let semitone = match key {
        Key::Z => 0,
        Key::S => 1,
        Key::X => 2,
        Key::D => 3,
        Key::C => 4,
        Key::V => 5,
        Key::G => 6,
        Key::B => 7,
        Key::H => 8,
        Key::N => 9,
        Key::J => 10,
        Key::M => 11,
        Key::Comma => 12,
        Key::L => 13,
        Key::Period => 14,
        Key::Semicolon => 15,
        Key::Slash => 16,
        Key::Q => 12,
        Key::Num2 => 13,
        Key::W => 14,
        Key::Num3 => 15,
        Key::E => 16,
        Key::R => 17,
        Key::Num5 => 18,
        Key::T => 19,
        Key::Num6 => 20,
        Key::Y => 21,
        Key::Num7 => 22,
        Key::U => 23,
        Key::I => 24,
        Key::Num9 => 25,
        Key::O => 26,
        Key::Num0 => 27,
        Key::P => 28,
        Key::OpenBracket => 29,
        Key::Equals => 30,
        Key::CloseBracket => 31,
        _ => return None,
    };
    Some(semitone)
}

/// The MIDI key the computer keyboard plays for `key` with the base C at `octave`
/// (octave 4 puts Z on middle C).
pub fn qwerty_note(key: Key, octave: i32) -> Option<u8> {
    let note = (octave + 1) * 12 + qwerty_semitone(key)?;
    u8::try_from(note).ok().filter(|n| *n <= 127)
}
