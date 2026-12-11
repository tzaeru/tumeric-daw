//! Envelope outlines for the synth editors, in the shape of fm-core's envelopes.

use nih_plug::prelude::FloatParam;

use crate::egui::{CornerRadius, RichText, Sense, Stroke, Ui, pos2, vec2};
use crate::theme::palette;

const PREVIEW_HEIGHT: f32 = 40.0;

/// The outline of an envelope with these attack, decay and release times in milliseconds,
/// under a caption. Times are drawn on a log scale so 2 ms and 5 s both read.
pub fn preview(ui: &mut Ui, width: f32, times: [&FloatParam; 3], sustain: f32) {
    ui.spacing_mut().item_spacing.y = 3.0;
    ui.label(RichText::new("Envelope").small().color(palette::TEXT_DIM));
    let (rect, _) = ui.allocate_exact_size(vec2(width, PREVIEW_HEIGHT), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);

    let area = rect.shrink(4.0);
    let span = |ms: f32| (1.0 + ms).log10() / 4.0; // 10 s is one unit
    let [attack, decay, release] = times.map(|param| span(param.value()));
    let segments = [attack, decay, 0.6, release];
    let scale = area.width() / segments.iter().sum::<f32>().max(1.6);
    let point = |x: f32, level: f32| {
        pos2(
            area.left() + x * scale,
            area.bottom() - level * area.height(),
        )
    };

    let mut points = vec![point(0.0, 0.0)];
    let mut x = segments[0];
    points.push(point(x, 1.0));
    points.extend(exponential(1.0, sustain, x, segments[1]).map(|(x, y)| point(x, y)));
    x += segments[1];
    x += segments[2];
    points.push(point(x, sustain));
    points.extend(exponential(sustain, 0.0, x, segments[3]).map(|(x, y)| point(x, y)));
    painter.line(points, Stroke::new(1.5_f32, palette::ACCENT));
}

/// Points along fm-core's exponential segment from `from` to `to` (60 dB, landing exactly),
/// `width` long from `start`.
pub fn exponential(from: f32, to: f32, start: f32, width: f32) -> impl Iterator<Item = (f32, f32)> {
    const STEPS: usize = 16;
    let overshoot = to - 0.001 * (from - to);
    (1..=STEPS).map(move |step| {
        let u = step as f32 / STEPS as f32;
        let level = overshoot + (from - overshoot) * (-(1001f32.ln()) * u).exp();
        (start + u * width, level.max(to.min(from)))
    })
}
