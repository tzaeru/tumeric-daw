//! The tempo strip under the arrangement ruler: the starting tempo at the left, then a
//! marker labelled with its BPM at each tempo change.
//!
//! Double-click empty space to open a BPM field for a new change at the snapped position; it
//! is added once its tempo differs from the one already playing there. Drag a marker to move
//! it; right-click it to remove it; click it, or the starting tempo, to type its BPM.

use super::{Timeline, colors, number_text, primary_pointer};
use crate::edit::tempo;
use crate::grid;
use crate::playback::PlayMode;
use crate::studio::Studio;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, pos2,
};
use song::Tick;

pub const HEIGHT: f32 = 18.0;
/// Pixels left of a marker's line that still grab it.
const GRAB: f32 = 4.0;
/// How far the pointer moves before a press on a marker becomes a drag.
const DRAG_START: f32 = 3.0;

/// What the BPM field under the strip edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TempoField {
    /// The starting tempo, the song's `bpm`.
    Start,
    /// Tempo change `index`.
    Change(usize),
    /// A change not made yet at this tick: it is added once its BPM differs from the tempo
    /// playing there.
    New(Tick),
}

pub struct TempoStripState {
    drag: Option<Drag>,
    /// The open BPM field.
    pub editing: Option<TempoField>,
    /// The field was just opened: it takes the keyboard on its first frame.
    focus: bool,
    /// The field has the keyboard, so a click elsewhere commits what was typed and closes it.
    focused: bool,
    /// Where the strip was drawn last frame.
    pub rect: Rect,
}

impl Default for TempoStripState {
    fn default() -> Self {
        Self {
            drag: None,
            editing: None,
            focus: false,
            focused: false,
            rect: Rect::NOTHING,
        }
    }
}

impl TempoStripState {
    /// Opens the BPM field for `field`, ready for typing.
    pub fn open(&mut self, field: TempoField) {
        self.editing = Some(field);
        self.focus = true;
    }

    /// Closes the field if it edits a change that is gone.
    pub fn forget_missing(&mut self, changes: usize) {
        if matches!(self.editing, Some(TempoField::Change(i)) if i >= changes) {
            self.editing = None;
        }
    }

    /// Keeps a marker drag on its change after change `index` was removed.
    fn removed(&mut self, index: usize) {
        self.drag = self.drag.and_then(|drag| match drag.index {
            i if i == index => None,
            i if i > index => Some(Drag {
                index: i - 1,
                ..drag
            }),
            _ => Some(drag),
        });
    }

    /// The screen position of `tick` in the middle of the strip, last frame.
    pub fn pos(&self, timeline: &Timeline, tick: f64) -> Pos2 {
        pos2(timeline.x(self.rect.left(), tick), self.rect.center().y)
    }
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    index: usize,
    /// Ticks from the change to where it was grabbed.
    grab: f64,
    press_x: f32,
    moved: bool,
}

/// Draws the strip in `strip` and its label in `label` (left of it, under the corner), and
/// handles its input. `step` is the arrangement's snap in ticks.
pub fn show(ui: &mut egui::Ui, studio: &mut Studio, strip: Rect, label: Rect, step: Tick) {
    let response = ui.interact(strip, Id::new("tempo-strip"), Sense::click_and_drag());
    let painter = ui.painter_at(strip);
    let timeline = studio.views.arrangement.timeline;
    studio.views.arrangement.tempo.rect = strip;
    painter.rect_filled(strip, CornerRadius::ZERO, Color32::from_gray(20));
    ui.painter().text(
        pos2(label.right() - 6.0, label.center().y),
        Align2::RIGHT_CENTER,
        "Tempo",
        FontId::proportional(11.0),
        Color32::from_gray(140),
    );

    // The field first: what it commits (or removes) is what the markers below show.
    bpm_field(ui, studio, strip);
    let editing = studio.views.arrangement.tempo.editing;
    let start = Label::new(&painter, studio.song().bpm, timeline.x(strip.left(), 0.0));
    let start_color = if editing == Some(TempoField::Start) {
        colors::SELECTED
    } else {
        Color32::from_gray(150)
    };
    painter.galley(start.pos(strip), start.galley.clone(), start_color);
    let start_grab = Rect::from_x_y_ranges(start.x..=start.end(), strip.y_range()).intersect(strip);
    let markers = markers(&painter, studio, strip, &timeline, start.end());
    for (index, marker) in markers.iter().enumerate() {
        let color = if editing == Some(TempoField::Change(index)) {
            colors::SELECTED
        } else {
            colors::TEMPO
        };
        if marker.visible {
            painter.vline(marker.x, strip.y_range(), Stroke::new(1.5, color));
        }
        if let Some(label) = &marker.label {
            painter.galley(label.pos(strip), label.galley.clone(), color);
        }
    }
    if let Some(TempoField::New(tick)) = editing {
        let x = timeline.x(strip.left(), tick as f64);
        painter.vline(x, strip.y_range(), Stroke::new(1.0, colors::SELECTED));
    }

    if studio.playback.mode == PlayMode::Song {
        let x = timeline.x(strip.left(), studio.engine.playhead().tick);
        painter.vline(x, strip.y_range(), Stroke::new(1.5, colors::PLAYHEAD));
    }

    let grabs: Vec<Rect> = markers.iter().map(|m| m.grab).collect();
    strip_input(ui, studio, &response, strip, start_grab, &grabs, step);
    response.on_hover_text_at_pointer(
        "Tempo changes: double-click to add one, drag to move, right-click to remove; click \
         one, or the starting tempo at the left, to type its BPM.",
    );
}

/// A BPM text at a marker's line.
struct Label {
    x: f32,
    galley: std::sync::Arc<egui::Galley>,
}

impl Label {
    fn new(painter: &egui::Painter, bpm: f64, x: f32) -> Self {
        let font = FontId::monospace(11.0);
        let galley = painter.layout_no_wrap(number_text(bpm, 2), font, Color32::PLACEHOLDER);
        Self { x, galley }
    }

    fn pos(&self, strip: Rect) -> Pos2 {
        pos2(self.x + 3.0, strip.center().y - self.galley.size().y / 2.0)
    }

    /// Where the text ends, with a little space after it.
    fn end(&self) -> f32 {
        self.x + 3.0 + self.galley.size().x + 4.0
    }
}

struct Marker {
    x: f32,
    visible: bool,
    /// Left out where it would overlap the label before it.
    label: Option<Label>,
    /// What a press grabs: the line, and the label if shown.
    grab: Rect,
}

/// Every tempo change's marker, in order. Only those in view are laid out.
fn markers(
    painter: &egui::Painter,
    studio: &Studio,
    strip: Rect,
    timeline: &Timeline,
    mut free_from: f32,
) -> Vec<Marker> {
    let changes = &studio.song().tempo_changes;
    let mut markers = Vec::with_capacity(changes.len());
    for change in changes {
        let x = timeline.x(strip.left(), change.tick as f64);
        let visible = (strip.left() - GRAB..=strip.right() + GRAB).contains(&x);
        let label = (visible && x >= free_from).then(|| Label::new(painter, change.bpm, x));
        let right = label.as_ref().map_or(x + GRAB, Label::end);
        free_from = free_from.max(right);
        let grab = if visible {
            Rect::from_x_y_ranges(x - GRAB..=right, strip.y_range())
        } else {
            Rect::NOTHING
        };
        markers.push(Marker {
            x,
            visible,
            label,
            grab,
        });
    }
    markers
}

fn strip_input(
    ui: &egui::Ui,
    studio: &mut Studio,
    response: &egui::Response,
    strip: Rect,
    start_grab: Rect,
    grabs: &[Rect],
    step: Tick,
) {
    let (pressed, down, pointer) = primary_pointer(ui);
    let (secondary, alt) = ui.input(|i| (i.pointer.secondary_pressed(), i.modifiers.alt));
    let Some(pointer) = pointer else { return };
    let step = if alt { 1 } else { step.max(1) };
    let tick = studio
        .views
        .arrangement
        .timeline
        .tick(strip.left(), pointer.x);
    // The last drawn marker is on top.
    let hit = grabs.iter().rposition(|m| m.contains(pointer));
    let on_start = start_grab.contains(pointer);

    if response.hovered() && secondary {
        if let Some(index) = hit {
            studio.edit(|song| tempo::remove_tempo_change(song, index));
            studio.views.arrangement.tempo.editing = None;
        }
        return;
    }
    if response.clicked() && on_start && hit.is_none() {
        studio.views.arrangement.tempo.open(TempoField::Start);
        return;
    }
    if response.double_clicked() && hit.is_none() && !on_start {
        let at = grid::round(tick, step).max(step);
        let changes = &studio.song().tempo_changes;
        let field = match changes.binary_search_by_key(&at, |c| c.tick) {
            Ok(index) => TempoField::Change(index),
            Err(_) => TempoField::New(at),
        };
        studio.views.arrangement.tempo.open(field);
        return;
    }
    if response.hovered() && pressed {
        let state = &mut studio.views.arrangement.tempo;
        match hit {
            Some(index) => {
                let change = studio.session.song().tempo_changes[index];
                state.drag = Some(Drag {
                    index,
                    grab: tick - change.tick as f64,
                    press_x: pointer.x,
                    moved: false,
                });
            }
            // The starting tempo opens on release, as a marker does.
            None if on_start => {}
            // A click on empty space closes the field (one with the keyboard closes as the
            // click takes it away); a double-click opens a new one.
            None if !state.focused => state.editing = None,
            None => {}
        }
        return;
    }

    let Some(drag) = studio.views.arrangement.tempo.drag else {
        return;
    };
    let state = &mut studio.views.arrangement.tempo;
    if !down {
        state.drag = None;
        if !drag.moved {
            state.open(TempoField::Change(drag.index));
        }
        return;
    }
    if !drag.moved && (pointer.x - drag.press_x).abs() < DRAG_START {
        return;
    }
    state.drag = Some(Drag {
        moved: true,
        ..drag
    });
    let target = grid::round(tick - drag.grab, step).max(step);
    if !tempo::can_move_tempo_change(studio.song(), drag.index, target) {
        return;
    }
    if let Some(index) = studio.change(|song| tempo::move_tempo_change(song, drag.index, target)) {
        let state = &mut studio.views.arrangement.tempo;
        state.drag = Some(Drag {
            index,
            moved: true,
            ..drag
        });
        if state.editing == Some(TempoField::Change(drag.index)) {
            state.editing = Some(TempoField::Change(index));
        }
    }
}

/// The open BPM field, under what it edits. A tempo typed into it is set on Enter or a
/// click elsewhere, which also close it; Escape closes it unchanged.
fn bpm_field(ui: &egui::Ui, studio: &mut Studio, strip: Rect) {
    studio.views.arrangement.tempo.focused = false;
    let Some(field) = studio.views.arrangement.tempo.editing else {
        return;
    };
    let song = studio.song();
    let (tick, bpm) = match field {
        TempoField::Start => (0, song.bpm),
        TempoField::Change(index) => match song.tempo_changes.get(index) {
            Some(change) => (change.tick, change.bpm),
            None => {
                studio.views.arrangement.tempo.editing = None;
                return;
            }
        },
        TempoField::New(tick) => (tick, song.timing().bpm_at(tick as f64)),
    };
    let timeline = studio.views.arrangement.timeline;
    let x = timeline
        .x(strip.left(), tick as f64)
        .clamp(strip.left(), (strip.right() - 160.0).max(strip.left()));
    let focus = std::mem::take(&mut studio.views.arrangement.tempo.focus);
    let mut close = false;
    let area = egui::Area::new(Id::new("tempo-bpm-field"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(x, strip.bottom() + 2.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    if field == TempoField::Start {
                        ui.label("Start");
                    }
                    let mut value = bpm;
                    let response = ui.add(
                        egui::DragValue::new(&mut value)
                            .range(song::limits::BPM)
                            .speed(0.2)
                            .max_decimals(2)
                            .suffix(" BPM")
                            .update_while_editing(false),
                    );
                    if focus {
                        response.request_focus();
                        select_all(ui.ctx(), response.id);
                    }
                    studio.views.arrangement.tempo.focused = response.has_focus();
                    // Enter, Tab or a click elsewhere (Escape too, without changing it).
                    let typed = response.lost_focus();
                    if value != bpm {
                        close |= set_bpm(studio, field, value, typed);
                    }
                    close |= typed;
                    if let TempoField::Change(index) = field
                        && ui
                            .small_button("x")
                            .on_hover_text("Remove this tempo change")
                            .clicked()
                    {
                        studio.edit(|song| tempo::remove_tempo_change(song, index));
                        close = true;
                    }
                });
            });
        });
    let (escape, pressed, pointer) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Escape),
            i.pointer.any_pressed(),
            i.pointer.interact_pos(),
        )
    });
    let elsewhere = |p: Pos2| !area.response.rect.contains(p) && !strip.contains(p);
    let state = &mut studio.views.arrangement.tempo;
    let unfocused_press = pressed && !state.focused && pointer.is_some_and(elsewhere);
    if close || escape || unfocused_press {
        state.editing = None;
        state.focused = false;
    }
}

/// Selects all of a `DragValue`'s text for when it takes the keyboard, so typing replaces
/// it (as a click into it does).
fn select_all(ctx: &egui::Context, id: Id) {
    use egui::text::{CCursor, CCursorRange};
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    // Past the end is clamped to the text.
    let all = CCursorRange::two(CCursor::default(), CCursor::new(64));
    state.cursor.set_char_range(Some(all));
    state.store(ctx, id);
}

/// Sets the tempo `field` edits. A new change is made only for a tempo that differs from the
/// one playing there; a typed tempo equal to the one before a change removes the change.
/// Returns whether the field has nothing left to edit.
fn set_bpm(studio: &mut Studio, field: TempoField, bpm: f64, typed: bool) -> bool {
    match field {
        TempoField::Start => {
            studio.change(|song| song.bpm = bpm);
            false
        }
        TempoField::Change(index) => {
            if typed && tempo::tempo_before(studio.song(), index) == Some(bpm) {
                studio.change(|song| tempo::remove_tempo_change(song, index));
                studio.views.arrangement.tempo.removed(index);
                return true;
            }
            studio.change(|song| tempo::set_tempo_change_bpm(song, index, bpm));
            false
        }
        TempoField::New(tick) => {
            if studio.song().timing().bpm_at(tick as f64) == bpm {
                return false;
            }
            match studio.change(|song| tempo::add_tempo_change(song, tick, bpm)) {
                Some(index) => {
                    studio.views.arrangement.tempo.editing = Some(TempoField::Change(index));
                    false
                }
                None => {
                    studio
                        .log
                        .warn("the song already holds as many tempo changes as it can");
                    true
                }
            }
        }
    }
}
