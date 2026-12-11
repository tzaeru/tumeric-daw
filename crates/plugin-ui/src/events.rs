//! Note events for the instruments' `process`: the MIDI controllers they answer, and rendering
//! a block in slices so every event lands on its exact sample.

use nih_plug::prelude::{Buffer, NoteEvent, Plugin, ProcessContext};

pub const SUSTAIN_PEDAL: u8 = 64;
pub const ALL_SOUND_OFF: u8 = 120;
pub const ALL_NOTES_OFF: u8 = 123;

/// Renders the block's first two channels with `render`, slice by slice, handing each event to
/// `handle` before the slice that starts at its sample. Events timed at or past the end of the
/// block come last.
pub fn render_between_events<P: Plugin<SysExMessage = ()>, T>(
    target: &mut T,
    buffer: &mut Buffer,
    context: &mut impl ProcessContext<P>,
    mut handle: impl FnMut(&mut T, NoteEvent<()>),
    mut render: impl FnMut(&mut T, &mut [f32], &mut [f32]),
) {
    let samples = buffer.samples();
    let [left, right, ..] = buffer.as_slice() else {
        return;
    };
    let mut next_event = context.next_event();
    let mut start = 0;
    while start < samples {
        while let Some(event) = next_event {
            if event.timing() as usize > start {
                break;
            }
            handle(target, event);
            next_event = context.next_event();
        }
        let end = next_event.map_or(samples, |event| (event.timing() as usize).min(samples));
        render(target, &mut left[start..end], &mut right[start..end]);
        start = end;
    }
    while let Some(event) = next_event {
        handle(target, event);
        next_event = context.next_event();
    }
}
