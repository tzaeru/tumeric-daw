//! A warm, wooden theme for plugin editors.
//!
//! Colours are hand-picked from the Tumeric 256 palette; each constant names the
//! palette entry it copies. This is tool UI, not game art, so the values are simply hardcoded.

use crate::egui::{self, Color32, CornerRadius, FontId, Stroke, TextStyle, Visuals, vec2};

/// Named colours used by the widgets. Use these for any custom painting so it matches.
pub mod palette {
    use super::Color32;

    /// Dark Timber Deep: the window background.
    pub const BACKGROUND: Color32 = Color32::from_rgb(55, 35, 24);
    /// Dark Timber Shade: section panels.
    pub const PANEL: Color32 = Color32::from_rgb(78, 49, 29);
    /// Tavern Wood Shade: panel borders and header rules.
    pub const PANEL_EDGE: Color32 = Color32::from_rgb(112, 74, 42);
    /// Rich Earth Deep: insets such as knob tracks, switch wells and text fields.
    pub const WELL: Color32 = Color32::from_rgb(38, 23, 18);
    /// Tavern Wood: knob caps and unselected buttons.
    pub const CONTROL: Color32 = Color32::from_rgb(132, 88, 48);
    /// Light Oak: hovered knob caps and buttons.
    pub const CONTROL_HOVER: Color32 = Color32::from_rgb(168, 122, 72);
    /// Tavern Wood Light: the rim around knob caps.
    pub const CONTROL_EDGE: Color32 = Color32::from_rgb(149, 111, 75);
    /// Warm Amber: values, selections and switches that are on.
    pub const ACCENT: Color32 = Color32::from_rgb(218, 155, 52);
    /// Treasure Gold Bright: the accent while hovered or dragged.
    pub const ACCENT_BRIGHT: Color32 = Color32::from_rgb(242, 212, 117);
    /// Sunset Orange Shade: text selection highlight.
    pub const SELECTION: Color32 = Color32::from_rgb(169, 97, 37);
    /// Parchment: body text and values.
    pub const TEXT: Color32 = Color32::from_rgb(240, 220, 185);
    /// Sandy Tan Shade: control labels.
    pub const TEXT_DIM: Color32 = Color32::from_rgb(162, 137, 96);
    /// Warm Amber Bright: section titles.
    pub const TITLE: Color32 = Color32::from_rgb(231, 189, 118);
    /// Candle Glow: knob pointers and text on hovered controls.
    pub const HIGHLIGHT: Color32 = Color32::from_rgb(255, 225, 155);
    /// Warm Stone Light: the thumb of a switch that is off.
    pub const OFF: Color32 = Color32::from_rgb(141, 132, 124);
}

/// Gap between neighbouring widgets and sections, horizontally and vertically.
pub const SPACING: f32 = 8.0;
/// Between a button's edge and its text.
pub const BUTTON_PADDING: egui::Vec2 = vec2(6.0, 3.0);

/// Opacity of controls that currently do nothing, such as a switched-off section's.
pub const DIMMED_OPACITY: f32 = 0.45;

/// Installs the theme. Call it once from the editor's build closure.
pub fn apply(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.visuals = visuals();
        style.spacing.item_spacing = vec2(SPACING, SPACING);
        style.spacing.button_padding = BUTTON_PADDING;
        style.spacing.window_margin = egui::Margin::same(SPACING as i8);
        style.spacing.interact_size.y = 20.0;
        for (text_style, size) in [
            (TextStyle::Small, 11.0),
            (TextStyle::Body, 13.0),
            (TextStyle::Button, 13.0),
            (TextStyle::Heading, 15.0),
            (TextStyle::Monospace, 12.0),
        ] {
            let family = if text_style == TextStyle::Monospace {
                egui::FontFamily::Monospace
            } else {
                egui::FontFamily::Proportional
            };
            style
                .text_styles
                .insert(text_style, FontId::new(size, family));
        }
    });
}

fn visuals() -> Visuals {
    use palette::*;

    let mut visuals = Visuals::dark();
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = PANEL;
    visuals.window_stroke = Stroke::new(1.0_f32, PANEL_EDGE);
    visuals.extreme_bg_color = WELL;
    visuals.faint_bg_color = PANEL;
    visuals.code_bg_color = WELL;
    visuals.selection.bg_fill = SELECTION;
    visuals.selection.stroke = Stroke::new(1.0_f32, HIGHLIGHT);
    visuals.hyperlink_color = ACCENT_BRIGHT;

    let radius = CornerRadius::same(3);
    let widgets = &mut visuals.widgets;
    for (state, fill, text) in [
        (&mut widgets.noninteractive, PANEL, TEXT),
        (&mut widgets.inactive, CONTROL, TEXT),
        (&mut widgets.hovered, CONTROL_HOVER, HIGHLIGHT),
        (&mut widgets.active, ACCENT, WELL),
        (&mut widgets.open, CONTROL_HOVER, HIGHLIGHT),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.fg_stroke = Stroke::new(1.0_f32, text);
        state.corner_radius = radius;
    }
    widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, PANEL_EDGE);
    widgets.inactive.bg_stroke = Stroke::new(1.0_f32, CONTROL_EDGE);
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_BRIGHT);
    widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_BRIGHT);
    widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals
}
