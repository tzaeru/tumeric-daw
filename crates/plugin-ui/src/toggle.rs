use nih_plug::prelude::{BoolParam, Param, ParamSetter};

use crate::egui::{self, Align2, Response, Sense, Stroke, TextStyle, Ui, Widget, pos2, vec2};
use crate::gesture;
use crate::theme::palette;

const TRACK_SIZE: [f32; 2] = [26.0, 14.0];
const LABEL_GAP: f32 = 5.0;

/// An on/off switch for a [`BoolParam`]; click anywhere on it to flip.
///
/// Shows the parameter's name to the right unless set with [`Toggle::label`].
#[must_use = "add the toggle to a ui with `ui.add(toggle)`"]
pub struct Toggle<'a> {
    param: &'a BoolParam,
    setter: &'a ParamSetter<'a>,
    label: Option<&'a str>,
}

impl<'a> Toggle<'a> {
    pub fn new(param: &'a BoolParam, setter: &'a ParamSetter<'a>) -> Self {
        Self {
            param,
            setter,
            label: None,
        }
    }

    /// Text beside the switch. An empty string hides the label.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }
}

impl Widget for Toggle<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let label = self.label.unwrap_or_else(|| self.param.name());
        let font = TextStyle::Body.resolve(ui.style());
        let galley = (!label.is_empty()).then(|| {
            ui.painter()
                .layout_no_wrap(label.to_owned(), font, palette::TEXT)
        });
        let track = vec2(TRACK_SIZE[0], TRACK_SIZE[1]);
        let label_width = galley.as_ref().map_or(0.0, |g| LABEL_GAP + g.size().x);
        let height = galley.as_ref().map_or(track.y, |g| g.size().y.max(track.y));

        let (rect, mut response) =
            ui.allocate_exact_size(vec2(track.x + label_width, height), Sense::click());
        let on = self.param.unmodulated_plain_value();
        if response.clicked() && gesture::set_once(self.setter, self.param, !on) {
            response.mark_changed();
        }

        if ui.is_rect_visible(rect) {
            let on = self.param.unmodulated_plain_value();
            let painter = ui.painter();
            let track_rect = egui::Rect::from_min_size(
                pos2(rect.left(), rect.center().y - track.y / 2.0),
                track,
            );
            let edge = if response.hovered() {
                palette::ACCENT_BRIGHT
            } else {
                palette::CONTROL_EDGE
            };
            painter.rect(
                track_rect,
                track.y / 2.0,
                palette::WELL,
                Stroke::new(1.0_f32, edge),
                egui::StrokeKind::Inside,
            );
            let thumb_radius = track.y / 2.0 - 3.0;
            let thumb_x = if on {
                track_rect.right() - track.y / 2.0
            } else {
                track_rect.left() + track.y / 2.0
            };
            let thumb = if on { palette::ACCENT } else { palette::OFF };
            painter.circle_filled(pos2(thumb_x, track_rect.center().y), thumb_radius, thumb);

            if let Some(galley) = galley {
                let text_pos = pos2(track_rect.right() + LABEL_GAP, rect.center().y);
                let colour = if on { palette::TEXT } else { palette::TEXT_DIM };
                let anchor = Align2::LEFT_CENTER.anchor_size(text_pos, galley.size());
                painter.galley(anchor.min, galley, colour);
            }
        }
        response
    }
}
