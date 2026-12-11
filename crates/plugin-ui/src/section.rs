use nih_plug::prelude::{BoolParam, ParamSetter};

use crate::egui::{Frame, InnerResponse, RichText, Stroke, Ui, Vec2};
use crate::theme::{DIMMED_OPACITY, SPACING, palette};
use crate::toggle::Toggle;

const BORDER: f32 = 1.0;
const MARGIN: f32 = SPACING;

/// A titled panel that groups related controls.
///
/// Sizes are outer sizes, frame included, so a grid is simple arithmetic: two stacked sections
/// of height `h` span `2.0 * h + theme::SPACING`, which is the height to give a section beside
/// them. Contents are laid out top to bottom; use `ui.horizontal` inside for rows of knobs.
#[must_use = "call `show` to draw the section"]
pub struct Section<'a> {
    title: &'a str,
    switch: Option<(&'a BoolParam, &'a ParamSetter<'a>)>,
    min_size: Vec2,
}

impl<'a> Section<'a> {
    pub fn new(title: &'a str) -> Self {
        Self {
            title,
            switch: None,
            min_size: Vec2::ZERO,
        }
    }

    /// An on/off switch before the title. The contents dim while it is off, but stay
    /// editable.
    pub fn switch(mut self, param: &'a BoolParam, setter: &'a ParamSetter<'a>) -> Self {
        self.switch = Some((param, setter));
        self
    }

    /// Smallest outer size, frame included. Give sections in one row the same height and
    /// sections in one column the same width so they line up.
    pub fn min_size(mut self, size: Vec2) -> Self {
        self.min_size = size;
        self
    }

    pub fn show<R>(self, ui: &mut Ui, add_contents: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
        let frame_thickness = 2.0 * (BORDER + MARGIN);
        Frame::new()
            .fill(palette::PANEL)
            .stroke(Stroke::new(BORDER, palette::PANEL_EDGE))
            .corner_radius(4)
            .inner_margin(MARGIN as i8)
            .show(ui, |ui| {
                ui.set_min_size((self.min_size - Vec2::splat(frame_thickness)).max(Vec2::ZERO));
                let (rule_y, inner) = ui
                    .vertical(|ui| {
                        let header = ui.horizontal(|ui| {
                            if let Some((param, setter)) = self.switch {
                                ui.add(Toggle::new(param, setter).label(""));
                            }
                            ui.label(RichText::new(self.title).heading().color(palette::TITLE));
                        });
                        let rule_y =
                            header.response.rect.bottom() + ui.spacing().item_spacing.y / 2.0;
                        if self.switch.is_some_and(|(param, _)| !param.value()) {
                            ui.multiply_opacity(DIMMED_OPACITY);
                        }
                        (rule_y, add_contents(ui))
                    })
                    .inner;
                let rule = ui.min_rect().x_range().expand(MARGIN);
                ui.painter()
                    .hline(rule, rule_y, Stroke::new(BORDER, palette::PANEL_EDGE));
                inner
            })
    }
}
