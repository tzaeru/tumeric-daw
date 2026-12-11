use nih_plug::prelude::{Param, ParamSetter};

use crate::egui::{
    self, Align2, CornerRadius, Rect, Response, RichText, Sense, Stroke, TextStyle, Ui, Widget,
    pos2, vec2,
};
use crate::gesture;
use crate::theme::palette;

const SEGMENT_PADDING: [f32; 2] = [7.0, 3.0];

/// Picks one value of a stepped parameter, usually an `EnumParam` (any `IntParam` works too).
///
/// Draws a row of segmented buttons, or a drop-down with [`Selector::dropdown`] for long lists.
/// The label above it is the parameter's name unless set with [`Selector::label`].
#[must_use = "add the selector to a ui with `ui.add(selector)`"]
pub struct Selector<'a, P: Param> {
    param: &'a P,
    setter: &'a ParamSetter<'a>,
    label: Option<&'a str>,
    dropdown: bool,
}

impl<'a, P: Param> Selector<'a, P> {
    pub fn new(param: &'a P, setter: &'a ParamSetter<'a>) -> Self {
        Self {
            param,
            setter,
            label: None,
            dropdown: false,
        }
    }

    /// Text above the selector. An empty string hides the label.
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }

    /// Show a drop-down list instead of a row of buttons.
    pub fn dropdown(mut self) -> Self {
        self.dropdown = true;
        self
    }

    fn steps(&self) -> usize {
        self.param.step_count().unwrap_or(1).max(1)
    }

    fn option_value(&self, index: usize) -> f32 {
        index as f32 / self.steps() as f32
    }

    fn option_name(&self, index: usize) -> String {
        self.param
            .normalized_value_to_string(self.option_value(index), false)
    }

    fn selected(&self) -> usize {
        (self.param.unmodulated_normalized_value() * self.steps() as f32).round() as usize
    }

    fn select(&self, index: usize) -> bool {
        gesture::set_normalized_once(self.setter, self.param, self.option_value(index))
    }

    fn segmented(&self, ui: &mut Ui) -> Response {
        let font = TextStyle::Button.resolve(ui.style());
        let padding = vec2(SEGMENT_PADDING[0], SEGMENT_PADDING[1]);
        let galleys: Vec<_> = (0..=self.steps())
            .map(|i| {
                ui.painter()
                    .layout_no_wrap(self.option_name(i), font.clone(), palette::TEXT)
            })
            .collect();
        let height = galleys.iter().map(|g| g.size().y).fold(0.0, f32::max) + 2.0 * padding.y;
        let width: f32 = galleys.iter().map(|g| g.size().x + 2.0 * padding.x).sum();

        let (rect, mut response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let radius = CornerRadius::same(3);
        let painter = ui.painter();
        painter.rect(
            rect,
            radius,
            palette::WELL,
            Stroke::NONE,
            egui::StrokeKind::Inside,
        );

        let selected = self.selected();
        let mut left = rect.left();
        for (index, galley) in galleys.into_iter().enumerate() {
            let segment_width = galley.size().x + 2.0 * padding.x;
            let segment = Rect::from_min_size(pos2(left, rect.top()), vec2(segment_width, height));
            left += segment_width;

            let clicked = ui.interact(segment, response.id.with(index), Sense::click());
            if clicked.clicked() && self.select(index) {
                response.mark_changed();
            }
            let (fill, text) = if index == selected {
                (palette::ACCENT, palette::WELL)
            } else if clicked.hovered() {
                (palette::CONTROL, palette::HIGHLIGHT)
            } else {
                (palette::WELL, palette::TEXT)
            };
            if fill != palette::WELL {
                painter.rect_filled(segment.shrink(1.0), radius, fill);
            }
            let anchor = Align2::CENTER_CENTER.anchor_size(segment.center(), galley.size());
            painter.galley(anchor.min, galley, text);
        }
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, palette::CONTROL_EDGE),
            egui::StrokeKind::Inside,
        );
        response
    }

    fn dropdown_ui(&self, ui: &mut Ui) -> Response {
        let selected = self.selected();
        let inner = egui::ComboBox::from_id_salt(ui.next_auto_id())
            .selected_text(self.option_name(selected))
            .show_ui(ui, |ui| {
                let mut changed = false;
                for index in 0..=self.steps() {
                    if ui
                        .selectable_label(index == selected, self.option_name(index))
                        .clicked()
                    {
                        changed |= self.select(index);
                    }
                }
                changed
            });
        let mut response = inner.response;
        if inner.inner == Some(true) {
            response.mark_changed();
        }
        response
    }
}

impl<P: Param> Widget for Selector<'_, P> {
    fn ui(self, ui: &mut Ui) -> Response {
        let label = self.label.unwrap_or_else(|| self.param.name());
        let outer = ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            if !label.is_empty() {
                ui.label(RichText::new(label).small().color(palette::TEXT_DIM));
            }
            if self.dropdown {
                self.dropdown_ui(ui)
            } else {
                self.segmented(ui)
            }
        });
        // Report the whole widget, label included, with the control's change state.
        outer.inner | outer.response
    }
}
