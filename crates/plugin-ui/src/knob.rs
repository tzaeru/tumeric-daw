use std::f32::consts::PI;

use nih_plug::prelude::{Param, ParamSetter};

use crate::egui::{
    self, Align2, CursorIcon, Pos2, Rect, Response, Sense, Shape, Stroke, TextStyle, Ui, Vec2,
    Widget, pos2, vec2,
};
use crate::gesture;
use crate::theme::palette;

/// Vertical drag distance, in points, that sweeps the whole range.
const DRAG_POINTS_PER_RANGE: f32 = 200.0;
/// Shift-drag is this many times finer.
const FINE_DRAG_FACTOR: f32 = 10.0;
/// The arc runs clockwise from bottom-left to bottom-right, leaving a gap at the bottom.
const START_ANGLE: f32 = 0.75 * PI;
const SWEEP: f32 = 1.5 * PI;
const DEFAULT_DIAMETER: f32 = 40.0;
const ARC_WIDTH: f32 = 3.0;

/// A rotary knob for any parameter: drag up/down to change it, Shift for fine control,
/// double-click (or Ctrl+click) to reset, mouse wheel to step.
///
/// The label sits above the knob (the parameter's name unless set with [`Knob::label`]) and the
/// formatted value below it.
#[must_use = "add the knob to a ui with `ui.add(knob)`"]
pub struct Knob<'a, P: Param> {
    param: &'a P,
    setter: &'a ParamSetter<'a>,
    label: Option<&'a str>,
    diameter: f32,
}

/// Unsnapped position of a knob being dragged, so stepped parameters and fine drags accumulate
/// smoothly instead of sticking to the last snapped value.
#[derive(Clone, Copy, Default)]
struct Drag {
    normalized: f32,
}

impl<'a, P: Param> Knob<'a, P> {
    pub fn new(param: &'a P, setter: &'a ParamSetter<'a>) -> Self {
        Self {
            param,
            setter,
            label: None,
            diameter: DEFAULT_DIAMETER,
        }
    }

    /// Text above the knob. An empty string hides the label.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }

    pub fn diameter(mut self, diameter: f32) -> Self {
        self.diameter = diameter.max(16.0);
        self
    }

    fn handle_input(&self, ui: &Ui, response: &mut Response) {
        let id = response.id;
        let fine = ui.input(|i| i.modifiers.shift);

        if response.drag_started() {
            self.setter.begin_set_parameter(self.param);
            let normalized = self.param.unmodulated_normalized_value();
            ui.data_mut(|data| data.insert_temp(id, Drag { normalized }));
        }
        if response.dragged() {
            if let Some(mut drag) = ui.data(|data| data.get_temp::<Drag>(id)) {
                let factor = if fine { FINE_DRAG_FACTOR } else { 1.0 };
                let delta = -response.drag_delta().y / (DRAG_POINTS_PER_RANGE * factor);
                drag.normalized = (drag.normalized + delta).clamp(0.0, 1.0);
                if gesture::set_normalized(self.setter, self.param, drag.normalized) {
                    response.mark_changed();
                }
                ui.data_mut(|data| data.insert_temp(id, drag));
            }
            ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical);
        }
        if response.drag_stopped() && ui.data_mut(|data| data.remove_temp::<Drag>(id)).is_some() {
            self.setter.end_set_parameter(self.param);
        }

        let command_click = response.clicked() && ui.input(|i| i.modifiers.command);
        if response.double_clicked() || command_click {
            let default = self.param.default_normalized_value();
            if gesture::set_normalized_once(self.setter, self.param, default) {
                response.mark_changed();
            }
        }

        if response.hovered() && !response.dragged() {
            // Shift turns vertical scrolling into horizontal, so count both axes.
            let scroll = ui.input(|i| i.raw_scroll_delta.x + i.raw_scroll_delta.y);
            if scroll != 0.0 {
                let current = self.param.unmodulated_normalized_value();
                let next = if scroll > 0.0 {
                    self.param.next_normalized_step(current, fine)
                } else {
                    self.param.previous_normalized_step(current, fine)
                };
                if gesture::set_normalized_once(self.setter, self.param, next) {
                    response.mark_changed();
                }
                ui.input_mut(|i| {
                    i.raw_scroll_delta = Vec2::ZERO;
                    i.smooth_scroll_delta = Vec2::ZERO;
                });
            }
        }
    }

    fn paint(&self, ui: &Ui, response: &Response, centre: Pos2, label_rect: Rect, value_y: f32) {
        let painter = ui.painter();
        let radius = self.diameter / 2.0;
        let normalized = self.param.unmodulated_normalized_value();
        let lively = response.hovered() || response.dragged();
        let accent = if lively {
            palette::ACCENT_BRIGHT
        } else {
            palette::ACCENT
        };

        let arc_radius = radius - ARC_WIDTH / 2.0;
        painter.add(arc(
            centre,
            arc_radius,
            1.0,
            Stroke::new(ARC_WIDTH, palette::WELL),
        ));
        if normalized > 0.0 {
            painter.add(arc(
                centre,
                arc_radius,
                normalized,
                Stroke::new(ARC_WIDTH, accent),
            ));
        }

        let cap_radius = radius - ARC_WIDTH - 2.0;
        let cap = if lively {
            palette::CONTROL_HOVER
        } else {
            palette::CONTROL
        };
        painter.circle(
            centre,
            cap_radius,
            cap,
            Stroke::new(1.0_f32, palette::CONTROL_EDGE),
        );
        let direction = Vec2::angled(START_ANGLE + SWEEP * normalized);
        painter.line_segment(
            [
                centre + direction * cap_radius * 0.25,
                centre + direction * (cap_radius - 2.0),
            ],
            Stroke::new(2.0_f32, palette::HIGHLIGHT),
        );

        let small = TextStyle::Small.resolve(ui.style());
        let body = TextStyle::Body.resolve(ui.style());
        let label = self.label_text();
        if !label.is_empty() {
            painter.text(
                label_rect.center_top(),
                Align2::CENTER_TOP,
                label,
                small,
                palette::TEXT_DIM,
            );
        }
        let value = self.param.normalized_value_to_string(normalized, true);
        painter.text(
            pos2(centre.x, value_y),
            Align2::CENTER_TOP,
            value,
            body,
            palette::TEXT,
        );
    }

    fn label_text(&self) -> &str {
        self.label.unwrap_or_else(|| self.param.name())
    }
}

impl<P: Param> Widget for Knob<'_, P> {
    fn ui(self, ui: &mut Ui) -> Response {
        let small = TextStyle::Small.resolve(ui.style());
        let label = self.label_text();
        let label_size = if label.is_empty() {
            Vec2::ZERO
        } else {
            ui.painter()
                .layout_no_wrap(label.to_owned(), small, palette::TEXT_DIM)
                .size()
        };
        let value_height = ui.text_style_height(&TextStyle::Body);
        let gap = 3.0;
        let width = (self.diameter + 20.0).max(label_size.x + 4.0);
        let height = label_size.y + gap + self.diameter + gap + value_height;

        let (rect, mut response) =
            ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
        self.handle_input(ui, &mut response);

        if ui.is_rect_visible(rect) {
            let label_rect = Rect::from_min_size(rect.min, vec2(width, label_size.y));
            let centre = pos2(
                rect.center().x,
                label_rect.bottom() + gap + self.diameter / 2.0,
            );
            let value_y = centre.y + self.diameter / 2.0 + gap;
            self.paint(ui, &response, centre, label_rect, value_y);
        }
        response.on_hover_cursor(CursorIcon::ResizeVertical)
    }
}

/// A polyline arc covering `fraction` of the knob's sweep.
fn arc(centre: Pos2, radius: f32, fraction: f32, stroke: Stroke) -> Shape {
    let segments = ((48.0 * fraction).ceil() as usize).max(1);
    let points = (0..=segments)
        .map(|i| {
            let angle = START_ANGLE + SWEEP * fraction * i as f32 / segments as f32;
            centre + Vec2::angled(angle) * radius
        })
        .collect();
    egui::Shape::line(points, stroke)
}
