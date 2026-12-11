//! Building blocks for the synth editors' grids of compact knobs: [`Controls`] binds each widget
//! to its parameter and remembers which parameters have a control, and a few layout helpers.

use std::cell::RefCell;

use nih_plug::prelude::{BoolParam, Param, ParamPtr, ParamSetter};

use crate::egui::{
    Align, CornerRadius, Layout, Rect, Response, Sense, Stroke, StrokeKind, TextStyle, Ui, vec2,
};
use crate::theme::{DIMMED_OPACITY, palette};
use crate::{Knob, Section, Selector, Toggle};

/// The diameter of the compact knobs [`Controls::knob`] draws.
pub const KNOB_DIAMETER: f32 = 26.0;

/// Builds the widgets and remembers which parameter each one controls.
pub struct Controls<'a> {
    pub setter: &'a ParamSetter<'a>,
    slot: f32,
    bound: RefCell<Vec<ParamPtr>>,
}

/// What one frame drew: the area used and every parameter a control was bound to, in order.
pub struct Drawn {
    pub rect: Rect,
    pub bound: Vec<ParamPtr>,
}

impl<'a> Controls<'a> {
    /// Knobs centred in slots `slot` wide, so knob columns line up across rows and sections.
    pub fn new(setter: &'a ParamSetter<'a>, slot: f32) -> Self {
        Self {
            setter,
            slot,
            bound: RefCell::new(Vec::new()),
        }
    }

    /// Records that a control drawn elsewhere controls `param`.
    pub fn bind(&self, param: &impl Param) {
        self.bound.borrow_mut().push(param.as_ptr());
    }

    /// A compact knob centred in a slot. `hint`, unless empty, shows on hover.
    pub fn knob(&self, ui: &mut Ui, param: &impl Param, label: &str, hint: &str) -> Response {
        self.knob_in(ui, self.slot, param, label, hint)
    }

    /// A compact knob centred in a slot `width` wide.
    pub fn knob_in(
        &self,
        ui: &mut Ui,
        width: f32,
        param: &impl Param,
        label: &str,
        hint: &str,
    ) -> Response {
        self.bind(param);
        let knob = Knob::new(param, self.setter)
            .label(label)
            .diameter(KNOB_DIAMETER);
        let response = fixed_width(ui, width, Align::Center, |ui| ui.add(knob));
        if hint.is_empty() {
            response
        } else {
            response.on_hover_text(hint)
        }
    }

    /// Segmented buttons, or a drop-down list.
    pub fn selector(
        &self,
        ui: &mut Ui,
        param: &impl Param,
        label: &str,
        dropdown: bool,
    ) -> Response {
        self.bind(param);
        let selector = Selector::new(param, self.setter).label(label);
        ui.add(if dropdown {
            selector.dropdown()
        } else {
            selector
        })
    }

    /// A section, with an on/off switch before its title if `switch` is given.
    pub fn section(&self, title: &'a str, switch: Option<&'a BoolParam>) -> Section<'a> {
        let section = Section::new(title);
        match switch {
            Some(param) => {
                self.bind(param);
                section.switch(param, self.setter)
            }
            None => section,
        }
    }

    pub fn toggle(&self, ui: &mut Ui, param: &BoolParam, label: &str, hint: &str) -> Response {
        self.bind(param);
        ui.add(Toggle::new(param, self.setter).label(label))
            .on_hover_text(hint)
    }

    /// A small on/off button labelled with a source's name, `padding` wider than its label.
    pub fn chip(
        &self,
        ui: &mut Ui,
        param: &BoolParam,
        label: &str,
        padding: f32,
        hint: &str,
    ) -> Response {
        self.bind(param);
        let on = param.value();
        let font = TextStyle::Button.resolve(ui.style());
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font, palette::TEXT);
        let size = galley.size() + vec2(padding, 6.0);
        let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
        if response.clicked() {
            self.setter.begin_set_parameter(param);
            self.setter.set_parameter(param, !on);
            self.setter.end_set_parameter(param);
            response.mark_changed();
        }
        let (fill, text) = if on {
            (palette::ACCENT, palette::WELL)
        } else {
            (palette::WELL, palette::TEXT_DIM)
        };
        let edge = if response.hovered() {
            palette::ACCENT_BRIGHT
        } else {
            palette::CONTROL_EDGE
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(9),
            fill,
            Stroke::new(1.0_f32, edge),
            StrokeKind::Inside,
        );
        painter.galley(rect.center() - galley.size() / 2.0, galley, text);
        response.on_hover_text(hint)
    }

    /// The frame's result: `rect` and the parameters bound so far.
    pub fn finish(self, rect: Rect) -> Drawn {
        Drawn {
            rect,
            bound: self.bound.into_inner(),
        }
    }
}

/// The height of a compact knob with its label and value.
pub fn knob_height(ui: &Ui) -> f32 {
    let small = ui.text_style_height(&TextStyle::Small);
    let body = ui.text_style_height(&TextStyle::Body);
    small + 3.0 + KNOB_DIAMETER + 3.0 + body
}

/// Draws `add` at reduced opacity if `dim`.
pub fn dimmed<R>(ui: &mut Ui, dim: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        if dim {
            ui.multiply_opacity(DIMMED_OPACITY);
        }
        add(ui)
    })
    .inner
}

/// A row of controls, dimmed if `dim`.
pub fn dimmed_if<R>(ui: &mut Ui, dim: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    dimmed(ui, dim, |ui| ui.horizontal_top(add).inner)
}

/// A column exactly `width` wide, its contents laid out top-down and aligned to `align`.
pub fn fixed_width<R>(ui: &mut Ui, width: f32, align: Align, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(align), |ui| {
        ui.set_width(width);
        add(ui)
    })
    .inner
}
