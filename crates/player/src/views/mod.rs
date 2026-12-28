//! The egui views. Each takes the [`Studio`](crate::studio::Studio), draws, and turns input
//! into calls on it; the song changes themselves are the functions in [`crate::edit`].

pub mod arrangement;
pub mod automation;
pub mod effect_moves;
pub mod files;
pub mod help;
pub mod import;
pub mod piano_roll;
pub mod plugin_panel;
pub mod propose;
pub mod recovery;
pub mod review;
pub mod routing;
pub mod sidechain;
pub mod signal;
pub mod tempo_strip;
pub mod test_bench;
pub mod tracks;
pub mod transport;
pub mod wiring;

use crate::analyser::{Level, SILENCE_DB};
use eframe::egui::{
    self, Color32, CornerRadius, Pos2, Rect, RichText, Stroke, StrokeKind, Ui, Vec2,
};
use host::ParamInfo;
use std::ops::RangeInclusive;

pub use files::Dialogs;

/// Which tool fills the lower half of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BottomTab {
    #[default]
    Pattern,
    Wiring,
    Bench,
}

/// The parts of the window, for pointing at one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Menu,
    Transport,
    Tracks,
    Arrangement,
    /// The lower half: the pattern editor, or whatever its tab shows.
    Editor,
    /// The selected plugin's parameters.
    Plugin,
}

/// Which editor the last click went to, for keys like Delete.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    #[default]
    Roll,
    Arrangement,
}

/// Per-view state that is not part of the song.
#[derive(Default)]
pub struct ViewStates {
    pub bottom: BottomTab,
    pub focus: Focus,
    pub arrangement: arrangement::ArrangementState,
    pub roll: piano_roll::RollState,
    pub automation: automation::AutomationState,
    pub tracks: tracks::TracksState,
    /// An effect being dragged between chains, and the question before a move drops automation.
    pub effect_moves: effect_moves::EffectMoves,
    pub plugin: plugin_panel::PluginPanelState,
    pub wiring: wiring::WiringState,
    pub dialogs: Dialogs,
    /// Master volume in dB, applied in the audio callback.
    pub master_db: f32,
    /// Set by the menu; the app reconnects MIDI inputs.
    pub reconnect_midi: bool,
    /// Set by the menu or status bar; the app reopens the audio output.
    pub restart_audio: bool,
    pub show_log: bool,
    /// Help > Keys and mouse is open.
    pub show_help: bool,
    /// The timelines follow the playhead while the song plays.
    pub follow: bool,
    pub show_import_report: bool,
    /// Where each part of the window was last drawn.
    pub areas: Vec<(Area, Rect)>,
}

/// Whether the keys belong to something else: a text field has the keyboard, or a dialog is
/// open over the views.
pub fn keys_taken(ctx: &egui::Context) -> bool {
    ctx.egui_wants_keyboard_input() || ctx.memory(|m| m.top_modal_layer().is_some())
}

/// Whether a menu or drop-down is open: a click elsewhere closes it, and does nothing else.
pub fn menu_open(ctx: &egui::Context) -> bool {
    egui::Popup::is_any_open(ctx)
}

/// A switch that looks like a button when it is off too, so that it can be told from a label.
pub fn toggle(ui: &mut Ui, on: &mut bool, text: impl Into<RichText>) -> egui::Response {
    let button = egui::Button::selectable(*on, text.into());
    switch(ui, on, button)
}

/// A [`toggle`] in a colour of its own while it is on.
pub fn toggle_lit(ui: &mut Ui, on: &mut bool, text: &str, lit: Color32) -> egui::Response {
    let button = match *on {
        true => egui::Button::new(RichText::new(text).color(Color32::BLACK)).fill(lit),
        false => egui::Button::new(text),
    };
    switch(ui, on, button)
}

fn switch(ui: &mut Ui, on: &mut bool, button: egui::Button) -> egui::Response {
    let mut response = ui.add(button.frame_when_inactive(true));
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
}

/// The project's accent colour, and the other colours the views share.
pub mod colors {
    use eframe::egui::Color32;

    pub const ACCENT: Color32 = Color32::from_rgb(0xe8, 0xa3, 0x2e);
    pub const PRE: Color32 = Color32::from_rgb(0x6f, 0xa8, 0xdc);
    pub const POST: Color32 = ACCENT;
    pub const PLAYHEAD: Color32 = Color32::from_rgb(0xff, 0x5a, 0x4f);
    /// Record when armed, and the notes of the take being recorded.
    pub const RECORD: Color32 = PLAYHEAD;
    /// Mute and Solo when on.
    pub const MUTE: Color32 = Color32::from_rgb(0xe0, 0x7a, 0x4a);
    pub const SOLO: Color32 = Color32::from_rgb(0xe6, 0xc9, 0x4a);
    pub const LOOP: Color32 = Color32::from_rgb(0x4f, 0x9d, 0x69);
    pub const TEMPO: Color32 = Color32::from_rgb(0xb4, 0x8e, 0xe0);
    pub const GRID_BAR: Color32 = Color32::from_gray(80);
    pub const GRID_BEAT: Color32 = Color32::from_gray(55);
    pub const GRID_STEP: Color32 = Color32::from_gray(40);
    pub const LANE: Color32 = Color32::from_gray(28);
    pub const LANE_ALT: Color32 = Color32::from_gray(33);
    pub const SELECTED: Color32 = Color32::from_rgb(0xff, 0xf1, 0xd0);

    /// A row background of `gray` warmed towards amber by `amount`, for highlighted notes.
    pub fn warm(gray: u8, amount: u8) -> Color32 {
        Color32::from_rgb(
            gray.saturating_add(amount),
            gray.saturating_add(amount * 3 / 4),
            gray.saturating_sub(amount / 6),
        )
    }

    /// A colour per track, cycling.
    pub fn track(index: usize) -> Color32 {
        const PALETTE: [Color32; 6] = [
            Color32::from_rgb(0xe8, 0xa3, 0x2e),
            Color32::from_rgb(0x5f, 0xa8, 0xd3),
            Color32::from_rgb(0x8c, 0xc0, 0x5a),
            Color32::from_rgb(0xd0, 0x6c, 0xa8),
            Color32::from_rgb(0x9b, 0x8a, 0xe0),
            Color32::from_rgb(0xd8, 0x6a, 0x4f),
        ];
        PALETTE[index % PALETTE.len()]
    }
}

/// Horizontal mapping between ticks and screen x for timeline views.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    pub px_per_tick: f32,
    /// The tick at the left edge.
    pub scroll: f64,
}

impl Timeline {
    pub const MIN_PX_PER_TICK: f32 = 0.02;
    pub const MAX_PX_PER_TICK: f32 = 20.0;

    pub fn new(px_per_tick: f32) -> Self {
        Self {
            px_per_tick,
            scroll: 0.0,
        }
    }

    pub fn x(&self, left: f32, tick: f64) -> f32 {
        left + ((tick - self.scroll) * self.px_per_tick as f64) as f32
    }

    pub fn tick(&self, left: f32, x: f32) -> f64 {
        self.scroll + ((x - left) / self.px_per_tick) as f64
    }

    /// Zooms by `factor` keeping the tick under `anchor_x` in place.
    pub fn zoom(&mut self, factor: f32, left: f32, anchor_x: f32) {
        let anchor = self.tick(left, anchor_x);
        self.px_per_tick =
            (self.px_per_tick * factor).clamp(Self::MIN_PX_PER_TICK, Self::MAX_PX_PER_TICK);
        self.scroll = (anchor - ((anchor_x - left) / self.px_per_tick) as f64).max(0.0);
    }

    pub fn pan(&mut self, pixels: f32) {
        self.scroll = (self.scroll + (pixels / self.px_per_tick) as f64).max(0.0);
    }

    /// Fits `ticks` into `width` pixels from tick 0.
    pub fn fit(&mut self, ticks: f64, width: f32) {
        if ticks > 0.0 && width > 0.0 {
            self.px_per_tick =
                (width / ticks as f32).clamp(Self::MIN_PX_PER_TICK, Self::MAX_PX_PER_TICK);
            self.scroll = 0.0;
        }
    }

    /// Turns the page when the playhead leaves the `width` pixels in view, going from `last`
    /// to `now`. A view scrolled away from the playhead stays where it is.
    pub fn follow(&mut self, last: f64, now: f64, width: f32) {
        let (from, to) = self.visible(width);
        let shown = from..to;
        if shown.contains(&last) && !shown.contains(&now) {
            self.scroll = (now - (to - from) * 0.05).max(0.0);
        }
    }

    /// The tick range visible in `width` pixels.
    pub fn visible(&self, width: f32) -> (f64, f64) {
        (self.scroll, self.scroll + (width / self.px_per_tick) as f64)
    }
}

/// Applies scrolling over a timeline: a middle-button drag pans it, the wheel with Ctrl zooms
/// around the pointer, and Shift (or a horizontal wheel) pans. Returns the vertical scroll left
/// for the caller, in the wheel's sense: positive moves the content down.
pub fn timeline_scroll(
    ui: &Ui,
    response: &egui::Response,
    timeline: &mut Timeline,
    left: f32,
) -> f32 {
    if response.dragged_by(egui::PointerButton::Middle) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        let delta = response.drag_delta();
        timeline.pan(-delta.x);
        return delta.y;
    }
    if !response.hovered() {
        return 0.0;
    }
    // egui turns the wheel with Ctrl into a zoom factor and leaves the scroll delta at zero.
    let (delta, zoom, modifiers, pointer) = ui.input(|i| {
        (
            i.smooth_scroll_delta,
            i.zoom_delta(),
            i.modifiers,
            i.pointer.hover_pos(),
        )
    });
    if zoom != 1.0 {
        timeline.zoom(zoom, left, pointer.map_or(left, |p| p.x));
        return 0.0;
    }
    if delta == Vec2::ZERO {
        return 0.0;
    }
    if modifiers.shift {
        timeline.pan(-(delta.y + delta.x));
        0.0
    } else {
        timeline.pan(-delta.x);
        delta.y
    }
}

/// Draws bar, beat and grid lines across `rect` for a timeline.
pub fn draw_grid(
    painter: &egui::Painter,
    rect: Rect,
    timeline: &Timeline,
    timing: &song::Timing,
    step: song::Tick,
) {
    let (from, to) = timeline.visible(rect.width());
    let bar = timing.ticks_per_bar() as f64;
    let beat = timing.ticks_per_beat as f64;
    let step = step.max(1) as f64;
    // Only draw lines at least 6 px apart.
    let finest = [step, beat, bar]
        .into_iter()
        .find(|s| *s * timeline.px_per_tick as f64 >= 6.0)
        .unwrap_or(bar * 4.0);
    let mut tick = (from / finest).floor() * finest;
    while tick <= to {
        let x = timeline.x(rect.left(), tick);
        let color = if (tick % bar).abs() < 0.5 {
            colors::GRID_BAR
        } else if (tick % beat).abs() < 0.5 {
            colors::GRID_BEAT
        } else {
            colors::GRID_STEP
        };
        painter.vline(x, rect.y_range(), Stroke::new(1.0, color));
        tick += finest;
    }
}

/// Fraction of a meter's length for `db`, on a -60..+6 dB scale.
pub fn meter_fraction(db: f32) -> f32 {
    ((db + 60.0) / 66.0).clamp(0.0, 1.0)
}

fn meter_color(db: f32) -> Color32 {
    if db > -0.1 {
        Color32::from_rgb(0xe0, 0x40, 0x40)
    } else if db > -12.0 {
        Color32::from_rgb(0xd8, 0xc0, 0x40)
    } else {
        Color32::from_rgb(0x50, 0xb8, 0x60)
    }
}

/// A horizontal level meter: RMS as a bar, the falling peak as a line.
pub fn draw_meter(painter: &egui::Painter, rect: Rect, level: &Level) {
    painter.rect_filled(rect, CornerRadius::same(1), Color32::from_gray(18));
    if level.rms_db > SILENCE_DB {
        let width = rect.width() * meter_fraction(level.rms_db);
        let bar = Rect::from_min_size(rect.min, Vec2::new(width, rect.height()));
        painter.rect_filled(
            bar,
            CornerRadius::same(1),
            meter_color(level.peak_db).gamma_multiply(0.8),
        );
    }
    if level.peak_db > SILENCE_DB {
        let x = rect.left() + rect.width() * meter_fraction(level.peak_db);
        painter.vline(
            x,
            rect.y_range(),
            Stroke::new(2.0, meter_color(level.peak_db)),
        );
    }
    // 0 dBFS mark.
    let zero = rect.left() + rect.width() * meter_fraction(0.0);
    painter.vline(
        zero,
        rect.y_range(),
        Stroke::new(1.0, Color32::from_gray(90)),
    );
}

/// Allocates and draws a meter of `size`.
pub fn meter(ui: &mut Ui, level: &Level, size: Vec2) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    draw_meter(ui.painter(), rect, level);
    response
}

/// A dB readout that shows silence as "-inf".
pub fn db_text(db: f32) -> String {
    if db <= SILENCE_DB + 0.5 {
        "-inf".into()
    } else {
        format!("{db:.1}")
    }
}

/// The primary button's state this frame: pressed, held down, and where the pointer is.
pub fn primary_pointer(ui: &Ui) -> (bool, bool, Option<Pos2>) {
    ui.input(|i| {
        let pointer = &i.pointer;
        (
            pointer.primary_pressed(),
            pointer.primary_down(),
            pointer.interact_pos(),
        )
    })
}

/// A text field for renaming `key`. The text being typed is kept in `typing` until the field
/// loses focus; then this returns the new name, trimmed, if it is not empty and differs from
/// `current`.
pub fn rename_field<K: PartialEq>(
    ui: &mut Ui,
    typing: &mut Option<(K, String)>,
    key: K,
    current: &str,
    width: f32,
) -> Option<String> {
    let mut name = match typing {
        Some((typed, name)) if *typed == key => name.clone(),
        _ => current.to_owned(),
    };
    let response = ui.add(egui::TextEdit::singleline(&mut name).desired_width(width));
    if response.changed() {
        *typing = Some((key, name.clone()));
    }
    if !response.lost_focus() {
        return None;
    }
    *typing = None;
    (!name.trim().is_empty() && name != current).then(|| name.trim().to_owned())
}

/// A one-point outline of a rectangle inside its bounds.
pub fn outline(painter: &egui::Painter, rect: Rect, radius: u8, color: Color32) {
    painter.rect_stroke(
        rect,
        CornerRadius::same(radius),
        Stroke::new(1.0, color),
        StrokeKind::Inside,
    );
}

/// The clipboard keys pressed this frame.
pub struct ClipboardKeys {
    pub cut: bool,
    pub copy: bool,
    pub paste: bool,
}

/// Whether Ctrl+X, Ctrl+C and Ctrl+V were pressed this frame. The desktop turns them into cut,
/// copy and paste events (paste only while the clipboard holds text); other input arrives as
/// the keys.
pub fn clipboard_keys(ui: &egui::Ui) -> ClipboardKeys {
    ui.input(|i| {
        let key = |wanted: egui::Key| {
            i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { key, pressed: true, modifiers, .. }
                    if *key == wanted && modifiers.command)
            })
        };
        let event = |wanted: fn(&egui::Event) -> bool| i.events.iter().any(wanted);
        ClipboardKeys {
            cut: key(egui::Key::X) || event(|e| matches!(e, egui::Event::Cut)),
            copy: key(egui::Key::C) || event(|e| matches!(e, egui::Event::Copy)),
            paste: key(egui::Key::V) || event(|e| matches!(e, egui::Event::Paste(_))),
        }
    })
}

/// A line of help in the middle of an empty view.
pub fn empty_hint(painter: &egui::Painter, rect: Rect, text: &str) {
    let font = egui::FontId::proportional(14.0);
    let galley = painter.layout_no_wrap(text.to_owned(), font, Color32::from_gray(170));
    let place = Rect::from_center_size(rect.center(), galley.size());
    // Over the grid's lines, which would run through the words.
    let back = Color32::from_gray(28);
    painter.rect_filled(
        place.expand2(Vec2::new(10.0, 6.0)),
        CornerRadius::same(4),
        back,
    );
    painter.galley(place.min, galley, Color32::PLACEHOLDER);
}

/// Darkens `rect` right of `x`, e.g. past a pattern's end.
pub fn shade_after(painter: &egui::Painter, rect: Rect, x: f32) {
    if x < rect.right() {
        let shaded = Rect::from_x_y_ranges(x.max(rect.left())..=rect.right(), rect.y_range());
        painter.rect_filled(shaded, CornerRadius::ZERO, Color32::from_black_alpha(110));
    }
}

/// Parameters grouped by module, keeping the plugin's order.
pub fn by_module<'a>(
    params: impl IntoIterator<Item = &'a ParamInfo>,
) -> Vec<(&'a str, Vec<&'a ParamInfo>)> {
    let mut groups: Vec<(&str, Vec<&ParamInfo>)> = Vec::new();
    for param in params {
        match groups
            .iter_mut()
            .find(|(module, _)| *module == param.module)
        {
            Some((_, list)) => list.push(param),
            None => groups.push((&param.module, vec![param])),
        }
    }
    groups
}

/// `value` with at most `decimals` decimals and no trailing zeros: "3", "0.5", "102.25".
pub fn number_text(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A number field for a value of the song. Showing a song never changes it: a value loaded
/// from a file shows as it is, and only what is typed or dragged is clamped to `range`. Typing
/// applies on Enter, not at every keystroke.
pub fn song_value<N: egui::emath::Numeric>(
    value: &mut N,
    range: RangeInclusive<N>,
) -> egui::DragValue<'_> {
    egui::DragValue::new(value)
        .range(range)
        .clamp_existing_to_range(false)
        .update_while_editing(false)
}

/// A mixer slider (volume, pan) that a double-click sets to 0. Returns the new value when it
/// changed. Like [`song_value`], it clamps and rounds only what the user edits.
pub fn mixer_slider(
    ui: &mut Ui,
    value: f32,
    range: RangeInclusive<f32>,
    decimals: usize,
    suffix: &str,
) -> Option<f32> {
    let mut edited = value;
    let slider = egui::Slider::new(&mut edited, range)
        .suffix(suffix)
        .fixed_decimals(decimals)
        .clamping(egui::SliderClamping::Edits);
    if ui.add(slider).double_clicked() {
        edited = 0.0;
    }
    (edited != value).then_some(edited)
}
