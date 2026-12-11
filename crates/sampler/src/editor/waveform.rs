//! The zone's file as a waveform overview, with its start, end and loop markers. Markers can be
//! dragged: S and E in the top half, where their labels sit, the L markers in the bottom half.

use plugin_ui::egui::{
    self, Align2, Color32, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2,
};
use plugin_ui::theme::palette;
use sampler_core::{LoopRegion, SampleData, Zone};

/// How close, in points, the pointer must be to grab a marker.
const GRAB_DISTANCE: f32 = 8.0;
/// Shortest span between paired markers, in seconds.
const SHORTEST: f64 = 0.001;
const START: Color32 = Color32::from_rgb(150, 200, 110);
const END: Color32 = Color32::from_rgb(220, 110, 90);
const LOOP: Color32 = palette::ACCENT_BRIGHT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marker {
    Start,
    End,
    LoopStart,
    LoopEnd,
}

impl Marker {
    fn is_loop(self) -> bool {
        matches!(self, Marker::LoopStart | Marker::LoopEnd)
    }
}

/// Draws the overview and lets the markers be dragged. `message` replaces the waveform when
/// there is no sample.
pub fn show(ui: &mut Ui, zone: &mut Zone, sample: Option<&SampleData>, message: &str, size: Vec2) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, palette::WELL);
    let Some(sample) = sample.filter(|s| !s.frames.is_empty()) else {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            message,
            FontId::proportional(13.0),
            palette::TEXT_DIM,
        );
        return;
    };

    let duration = sample.seconds();
    let x_of =
        |seconds: f64| rect.left() + (seconds / duration).clamp(0.0, 1.0) as f32 * rect.width();
    let seconds_at = |x: f32| ((x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * duration;
    let start = zone.start.clamp(0.0, duration);
    let end = zone.end.unwrap_or(duration).clamp(start, duration);

    if let Some(l) = zone.loop_region {
        let span = Rect::from_x_y_ranges(x_of(l.start)..=x_of(l.end), rect.y_range());
        painter.rect_filled(span, 0.0, LOOP.gamma_multiply(0.12));
    }
    let middle = rect.center().y;
    let half = rect.height() / 2.0 - 4.0;
    let columns = rect.width().max(1.0) as usize;
    for column in 0..columns {
        let from = column as f64 / columns as f64;
        let to = (column + 1) as f64 / columns as f64;
        let (lo, hi) = sample.peaks.range(from, to);
        let inside = (from * duration) < end && (to * duration) > start;
        let colour = if inside {
            palette::ACCENT
        } else {
            palette::TEXT_DIM.gamma_multiply(0.5)
        };
        let x = rect.left() + column as f32 + 0.5;
        let top = middle - hi.clamp(-1.0, 1.0) * half;
        let bottom = (middle - lo.clamp(-1.0, 1.0) * half).max(top + 1.0);
        painter.line_segment(
            [pos2(x, top), pos2(x, bottom)],
            Stroke::new(1.0_f32, colour),
        );
    }

    let mut markers = vec![(Marker::Start, start, START), (Marker::End, end, END)];
    if let Some(l) = zone.loop_region {
        markers.push((Marker::LoopStart, l.start, LOOP));
        markers.push((Marker::LoopEnd, l.end, LOOP));
    }
    for &(marker, seconds, colour) in &markers {
        let x = x_of(seconds);
        painter.line_segment(
            [pos2(x, rect.top()), pos2(x, rect.bottom())],
            Stroke::new(1.5_f32, colour),
        );
        let (label, anchor, y) = match marker {
            Marker::Start => ("S", Align2::LEFT_TOP, rect.top() + 1.0),
            Marker::End => ("E", Align2::RIGHT_TOP, rect.top() + 1.0),
            Marker::LoopStart => ("L", Align2::LEFT_BOTTOM, rect.bottom() - 1.0),
            Marker::LoopEnd => ("L", Align2::RIGHT_BOTTOM, rect.bottom() - 1.0),
        };
        let offset = if anchor.x() == egui::Align::Min {
            3.0
        } else {
            -3.0
        };
        painter.text(
            pos2(x + offset, y),
            anchor,
            label,
            FontId::proportional(11.0),
            colour,
        );
    }

    let placed: Vec<(Marker, f32)> = markers
        .iter()
        .map(|&(marker, seconds, _)| (marker, x_of(seconds)))
        .collect();
    let nearest = |pointer: Pos2| grab(&placed, pointer, rect.center().y);
    if let Some(pointer) = response.hover_pos()
        && nearest(pointer).is_some()
    {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    let id = response.id;
    if response.drag_started()
        && let Some(pointer) = response.interact_pointer_pos()
        && let Some(marker) = nearest(pointer)
    {
        ui.data_mut(|data| data.insert_temp(id, marker));
    }
    if response.drag_stopped() {
        ui.data_mut(|data| data.remove::<Marker>(id));
    }
    let dragging = ui.data(|data| data.get_temp::<Marker>(id));
    if let (Some(marker), Some(pointer)) = (dragging, response.interact_pointer_pos())
        && response.dragged()
    {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        let at = seconds_at(pointer.x);
        move_marker(zone, marker, at, duration, pointer.x >= rect.right() - 1.0);
    }
    response.on_hover_text(
        "Drag S and E in the top half to set start and end, the L markers in the bottom half \
         to set the loop",
    );
}

/// The marker a press at `pointer` takes hold of: the nearest within reach. With a loop, the
/// top half holds S and E and the bottom half the L markers, so markers in the same place can
/// all be reached.
fn grab(markers: &[(Marker, f32)], pointer: Pos2, middle: f32) -> Option<Marker> {
    let looped = markers.iter().any(|(marker, _)| marker.is_loop());
    let in_reach = |marker: Marker| !looped || marker.is_loop() == (pointer.y >= middle);
    markers
        .iter()
        .filter(|&&(marker, _)| in_reach(marker))
        .map(|&(marker, x)| (marker, (x - pointer.x).abs()))
        .filter(|&(_, distance)| distance <= GRAB_DISTANCE)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(marker, _)| marker)
}

/// Moves one marker, keeping each pair in order and the loop inside the end. Dragging the end
/// to the far right means "to the end of the file".
fn move_marker(zone: &mut Zone, marker: Marker, at: f64, duration: f64, at_far_end: bool) {
    let end = zone.end.unwrap_or(duration);
    match marker {
        Marker::Start => zone.start = round(at.min(end - SHORTEST).max(0.0)),
        Marker::End => {
            zone.end = (!at_far_end).then(|| round(at.max(zone.start + SHORTEST)));
            fit_loop_to_end(zone);
        }
        Marker::LoopStart => {
            if let Some(l) = &mut zone.loop_region {
                l.start = round(at.min(l.end - SHORTEST).max(0.0));
            }
        }
        Marker::LoopEnd => {
            if let Some(l) = &mut zone.loop_region {
                l.end = round(at.max(l.start + SHORTEST).min(end));
            }
        }
    }
}

/// Playback never passes the end, so neither may the loop: an end moved into the loop takes
/// the loop's end along, and stops just after the loop's start.
pub fn fit_loop_to_end(zone: &mut Zone) {
    if let (Some(end), Some(l)) = (zone.end, zone.loop_region) {
        let end = round(end.max(l.start + SHORTEST));
        zone.end = Some(end);
        zone.loop_region = Some(LoopRegion {
            end: l.end.min(end),
            ..l
        });
    }
}

/// Marker positions to the tenth of a millisecond keep the stored kit readable.
fn round(seconds: f64) -> f64 {
    (seconds * 10_000.0).round() / 10_000.0
}
