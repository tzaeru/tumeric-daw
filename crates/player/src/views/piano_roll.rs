//! The pattern editor: toolbar, piano roll with a playable keyboard, velocity lane, and the
//! automation lanes underneath, all on one shared timeline.
//!
//! In the grid: click to draw a note (drag right to lengthen it), drag a note to move it,
//! drag its right edge to resize, right-click a note or right-drag to erase, Shift- or
//! Ctrl-drag to select. Right-click empty space for a menu that pastes the copied notes there,
//! inserts a chord or a scale on that key, highlights one's notes in every octave, or shows
//! the keys as a piano or as even semitones (also on a right-click on the keyboard). Keys:
//! Delete, Ctrl+A, Ctrl+X, Ctrl+C, Ctrl+V (paste after the last note), Ctrl+D (duplicate),
//! arrows (move; Shift+Up/Down by octave), Escape. A middle-button drag pans time and keys;
//! Ctrl+wheel zooms, Shift+wheel scrolls sideways.

use super::{
    Focus, Timeline, colors, number_text, outline, primary_pointer, rename_field, shade_after,
    song_value, timeline_scroll, toggle,
};
use crate::edit::insert::{self, Direction, highlight_label, pitch_class};
use crate::edit::{arrangement, automation, notes, patterns};
use crate::grid::{self, Snap};
use crate::playback::PlayMode;
use crate::studio::{NoteSource, Studio};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Key, Pos2, Rect, Sense, Stroke,
    StrokeKind, Vec2, pos2,
};
use song::keys::{KeyLayout, is_black};
use song::{Highlight, HighlightKind, Note, PatternId, Tick, TrackId, note_name};
use std::collections::BTreeMap;

/// Width of the keyboard, and of the headers of the lanes below it.
pub const GUTTER: f32 = 110.0;
const RULER: f32 = 20.0;
const VELOCITY: f32 = 54.0;
const MIN_ROLL: f32 = 120.0;
/// Pixels at a note's right end that grab it for resizing.
const EDGE: f32 = 6.0;
/// How far the pointer may move during a right-click that opens the insert menu.
const CLICK_SLOP: f32 = 3.0;
/// How far the pointer moves before a press on the pattern's end marker becomes a drag.
const DRAG_START: f32 = 3.0;

pub struct RollState {
    pub timeline: Timeline,
    /// The pitch at the top edge of the grid; key `k` fills pitches `k..k + 1`.
    pub top: f32,
    pub row_height: f32,
    /// How the keyboard and the rows look; the app loads the user's choice at start.
    pub layout: KeyLayout,
    pub snap: Snap,
    /// Length of newly drawn notes: the last drawn or resized length.
    pub note_length: Tick,
    /// Where the grid menu pastes or inserts: the spot right-clicked last.
    menu_at: Option<MenuSpot>,
    fitted: Option<(TrackId, PatternId, Tick)>,
    drag: Option<Drag>,
    mouse_key: Option<u8>,
    name: Option<((TrackId, PatternId), String)>,
    /// Where the playhead was in the pattern last frame, for following it.
    followed: Option<f64>,
    /// The grid's height when the view was centred on the pattern's notes, and the top key it
    /// gave: until the user scrolls, the notes stay in view as the grid changes its height.
    centred: Option<(f32, f32)>,
    /// Where the grid was drawn last frame.
    pub grid: Rect,
}

/// A right-clicked spot in the grid: the snapped tick and the key.
#[derive(Clone, Copy, Debug)]
struct MenuSpot {
    tick: Tick,
    key: u8,
    /// Inside the pattern's length, where chords and scales go; pastes go anywhere.
    in_pattern: bool,
}

impl Default for RollState {
    fn default() -> Self {
        Self {
            timeline: Timeline::new(2.0),
            top: 84.0,
            row_height: 12.0,
            layout: KeyLayout::Piano,
            snap: Snap::Sixteenth,
            note_length: 48,
            menu_at: None,
            fitted: None,
            drag: None,
            mouse_key: None,
            name: None,
            followed: None,
            centred: None,
            grid: Rect::NOTHING,
        }
    }
}

impl RollState {
    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }

    /// Goes to the playhead on the next frame that follows it, wherever the view is now.
    pub fn catch_up(&mut self) {
        self.followed = Some(self.timeline.scroll);
    }

    /// Scrolls to `notes` in a grid `height` high: all of them if they fit, else where most
    /// are, else middle C.
    fn centre(&mut self, notes: &[Note], height: f32) {
        // A grid squeezed to nothing still has a row to put in the middle.
        let rows = (height / self.row_height).max(1.0);
        let mut keys: Vec<f32> = notes.iter().map(|n| n.key as f32 + 0.5).collect();
        keys.sort_by(f32::total_cmp);
        let fitting = |low: usize| {
            let end = keys.partition_point(|key| *key <= keys[low] + rows - 1.0);
            (end - low, (keys[low] + keys[end - 1]) / 2.0)
        };
        let fullest = (0..keys.len())
            .map(fitting)
            .max_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        let centre = fullest.map_or(60.5, |(_, centre)| centre);
        self.top = (centre + rows / 2.0).clamp(rows.min(128.0), 128.0);
        self.centred = Some((height, self.top));
    }

    fn pitch(&self, top: f32, y: f32) -> f32 {
        self.top - (y - top) / self.row_height
    }

    fn key_at(&self, top: f32, y: f32) -> u8 {
        self.pitch(top, y).floor().clamp(0.0, 127.0) as u8
    }

    /// The vertical span of `key`'s row.
    fn row(&self, top: f32, key: u8) -> (f32, f32) {
        let y0 = top + (self.top - (key as f32 + 1.0)) * self.row_height;
        (y0, y0 + self.row_height)
    }

    /// The screen position of `tick` on `key`'s row in last frame's grid (row centre).
    pub fn grid_pos(&self, tick: f64, key: u8) -> Pos2 {
        let (y0, y1) = self.row(self.grid.top(), key);
        pos2(self.timeline.x(self.grid.left(), tick), (y0 + y1) / 2.0)
    }
}

#[derive(Clone, Debug)]
enum Drag {
    Move {
        origin: notes::Origin,
        anchor_tick: f64,
        anchor_key: i32,
    },
    Resize {
        origin: notes::Origin,
        anchor_tick: f64,
    },
    Create {
        index: usize,
        start: Tick,
        default_length: Tick,
    },
    Select {
        from: Pos2,
        base: Vec<usize>,
    },
    /// A right-click: it erases the notes it touches, and opens the insert menu if it was a
    /// click on empty space.
    Erase {
        from: Pos2,
        erased: bool,
    },
    Velocity {
        last_x: f32,
    },
    /// The pattern's end marker.
    Length {
        press_x: f32,
        moved: bool,
    },
    Seek,
}

pub fn show(ui: &mut egui::Ui, studio: &mut Studio) {
    let Some(track) = studio.sel.track else {
        ui.weak("Add a track to write patterns for it: + Add track, above.");
        return;
    };
    // The toolbar must not widen the editor: what is right of the panel is not seen.
    let right = ui.max_rect().right();
    toolbar(ui, studio, track);
    // The toolbar may have opened a pattern on another track.
    let Some(track) = studio.sel.track else {
        return;
    };
    let Some(pattern_id) = studio.pattern_of(track) else {
        ui.weak("This track has no pattern yet: New makes one.");
        return;
    };
    studio.select_pattern(track, pattern_id);
    let mut area = ui.available_rect_before_wrap();
    area.max.x = right;
    ui.allocate_rect(area, Sense::hover());

    let lanes_height =
        super::automation::height(studio, area.height() - RULER - VELOCITY - MIN_ROLL);
    let roll_bottom = area.bottom() - VELOCITY - lanes_height;
    let ruler = Rect::from_min_max(
        pos2(area.left() + GUTTER, area.top()),
        pos2(area.right(), area.top() + RULER),
    );
    let grid = Rect::from_min_max(
        pos2(area.left() + GUTTER, ruler.bottom()),
        pos2(area.right(), roll_bottom),
    );
    let keyboard = Rect::from_min_max(
        pos2(area.left(), ruler.bottom()),
        pos2(grid.left(), roll_bottom),
    );
    let velocity = Rect::from_min_max(
        pos2(grid.left(), roll_bottom),
        pos2(area.right(), roll_bottom + VELOCITY),
    );
    let lanes = Rect::from_min_max(pos2(area.left(), velocity.bottom()), area.max);

    studio.views.roll.grid = grid;
    let names = studio.key_names(track).unwrap_or_default();
    let names = KeyLabels(&names);
    fit_on_switch(studio, track, pattern_id, grid);
    ruler_ui(ui, studio, track, pattern_id, ruler);
    grid_ui(ui, studio, track, grid, names);
    keyboard_ui(ui, studio, track, keyboard, names);
    velocity_ui(ui, studio, velocity);
    let painter = ui.painter_at(Rect::from_min_max(
        pos2(area.left(), velocity.top()),
        pos2(grid.left(), velocity.bottom()),
    ));
    painter.text(
        pos2(area.left() + 6.0, velocity.center().y),
        Align2::LEFT_CENTER,
        "Velocity",
        FontId::proportional(12.0),
        Color32::from_gray(160),
    );
    super::automation::show(ui, studio, lanes);
    keyboard_shortcuts(ui, studio);
    clipboard_keys(ui, studio);
}

/// What the keys are called: the zone names of a Tumeric Sampler kit where it has them, note
/// names elsewhere.
#[derive(Clone, Copy)]
struct KeyLabels<'a>(&'a BTreeMap<u8, String>);

impl KeyLabels<'_> {
    fn zone(&self, key: u8) -> Option<&str> {
        self.0.get(&key).map(String::as_str)
    }

    /// The zone's name, or the note name.
    fn short(&self, key: u8) -> String {
        self.zone(key).map_or_else(|| note_name(key), str::to_owned)
    }

    /// The zone's name with the note name, or the note name.
    fn long(&self, key: u8) -> String {
        match self.zone(key) {
            Some(zone) => format!("{zone} ({})", note_name(key)),
            None => note_name(key),
        }
    }
}

fn fit_on_switch(studio: &mut Studio, track: TrackId, pattern: PatternId, grid: Rect) {
    let Some(p) = studio.pattern().cloned() else {
        return;
    };
    let key = (track, pattern, p.length);
    let dragging_length = matches!(studio.views.roll.drag, Some(Drag::Length { .. }));
    let roll = &mut studio.views.roll;
    let resized = roll
        .centred
        .is_some_and(|(height, top)| height != grid.height() && top == roll.top);
    if resized {
        roll.centre(&p.notes, grid.height());
    }
    if roll.fitted == Some(key) {
        return;
    }
    let switched = roll
        .fitted
        .is_none_or(|(t, id, _)| t != track || id != pattern);
    roll.fitted = Some(key);
    // Refitting while the end marker is dragged would move it under the pointer.
    if !dragging_length || switched {
        roll.timeline.fit(p.length as f64 * 1.02, grid.width());
    }
    if switched {
        roll.centre(&p.notes, grid.height());
    }
}

/// Make unique, while the selected clip plays the open pattern and other clips play it too.
fn make_unique_button(ui: &mut egui::Ui, studio: &mut Studio, track: TrackId, pattern: PatternId) {
    let song = studio.song();
    let Some(index) = studio.sel.clip.filter(|&i| {
        song.arrangement
            .get(i)
            .is_some_and(|c| c.track == track && c.pattern == pattern)
    }) else {
        return;
    };
    let others = match arrangement::clips_sharing(song, index) {
        0 => return,
        1 => "the other clip".to_owned(),
        n => format!("the other {n} clips"),
    };
    let hover = format!(
        "Give the selected clip a copy of this pattern of its own, so editing it leaves \
         {others} as they are"
    );
    if ui.button("Make unique").on_hover_text(hover).clicked() {
        studio.make_clip_unique();
    }
}

fn toolbar(ui: &mut egui::Ui, studio: &mut Studio, track: TrackId) {
    let Some(t) = studio.song().track(track) else {
        return;
    };
    let list: Vec<(PatternId, String)> =
        t.patterns.iter().map(|p| (p.id, p.name.clone())).collect();
    let current = studio.pattern_of(track);
    let timing = studio.song().timing();
    ui.horizontal_wrapped(|ui| {
        ui.label("Pattern");
        let name = current
            .and_then(|id| list.iter().find(|(p, _)| *p == id))
            .map_or("none".to_owned(), |(_, n)| n.clone());
        egui::ComboBox::from_id_salt(("pattern-picker", track))
            .selected_text(name)
            .width(120.0)
            .show_ui(ui, |ui| {
                for (id, name) in &list {
                    if ui.selectable_label(current == Some(*id), name).clicked() {
                        studio.select_pattern(track, *id);
                    }
                }
            });
        if ui
            .button("New")
            .on_hover_text("A new empty one-bar pattern")
            .clicked()
        {
            let bar = timing.ticks_per_bar();
            if let Some(id) = studio.edit(|song| patterns::add_pattern(song, track, bar)) {
                studio.select_pattern(track, id);
            }
        }
        if ui
            .button("Propose...")
            .on_hover_text("Ask Claude for a new pattern: say what it is about and how long it is")
            .clicked()
        {
            studio.open_propose(track, None);
        }
        if let Some(pattern) = current {
            if ui
                .button("Duplicate")
                .on_hover_text("A copy of this pattern, for a variation")
                .clicked()
                && let Some(id) =
                    studio.edit(|song| patterns::duplicate_pattern(song, track, pattern))
            {
                studio.select_pattern(track, id);
            }
            make_unique_button(ui, studio, track, pattern);
            let mut removed = false;
            ui.menu_button("More", |ui| {
                removed = more_menu(ui, studio, track, pattern);
            })
            .response
            .on_hover_text("Copy this pattern to another track, or delete it");
            if removed {
                return;
            }
            pattern_fields(ui, studio, track, pattern);
        }
        ui.separator();
        ui.label("Snap");
        let snap = &mut studio.views.roll.snap;
        egui::ComboBox::from_id_salt("roll-snap")
            .selected_text(snap.label())
            .width(60.0)
            .show_ui(ui, |ui| {
                for option in Snap::ALL {
                    ui.selectable_value(snap, option, option.label());
                }
            });
        let selected = studio.sel.notes.clone();
        let step = studio.views.roll.snap.step(&timing);
        if ui
            .add_enabled(!selected.is_empty(), egui::Button::new("Quantize"))
            .on_hover_text("Move the selected notes' starts to the nearest grid line")
            .on_disabled_hover_text("Select notes to move their starts onto the grid")
            .clicked()
        {
            studio.edit_pattern(|p| notes::quantize_starts(p, &selected, step));
        }
        if ui
            .button("Fit")
            .on_hover_text("Show the whole pattern")
            .clicked()
        {
            studio.views.roll.fitted = None;
        }
        let mut alone = studio.playback.mode == PlayMode::Pattern;
        if toggle(ui, &mut alone, "Loop pattern")
            .on_hover_text("Play this pattern alone, looped (Ctrl+P)")
            .changed()
        {
            studio.set_mode(if alone {
                PlayMode::Pattern
            } else {
                PlayMode::Song
            });
        }
        if let Some(highlight) = studio.pattern().and_then(|p| p.highlight.clone()) {
            ui.separator();
            ui.label(format!("Highlight: {}", highlight_label(&highlight)))
                .on_hover_text("Right-click the grid to change it");
            if ui
                .small_button("x")
                .on_hover_text("Turn highlighting off")
                .clicked()
            {
                studio.edit_pattern(|p| insert::set_highlight(p, None));
            }
        }
    });
}

/// What the toolbar offers less often. Returns whether the pattern was deleted.
fn more_menu(ui: &mut egui::Ui, studio: &mut Studio, track: TrackId, pattern: PatternId) -> bool {
    let others: Vec<(TrackId, String)> = studio
        .song()
        .tracks
        .iter()
        .filter(|t| t.id != track)
        .map(|t| (t.id, t.name.clone()))
        .collect();
    let mut copy_to = None;
    ui.add_enabled_ui(!others.is_empty(), |ui| {
        ui.menu_button("Copy to track", |ui| {
            for (id, name) in &others {
                if ui.button(name).clicked() {
                    copy_to = Some(*id);
                }
            }
        })
        .response
        .on_hover_text(
            "Copy this pattern's notes to another track and open the copy there; plugin \
             automation stays behind",
        )
        .on_disabled_hover_text("There is no other track");
    });
    if let Some(to) = copy_to
        && let Some(id) = studio.edit(|song| patterns::copy_pattern_to(song, track, pattern, to))
    {
        studio.select_pattern(to, id);
    }
    let delete = ui
        .button("Delete pattern")
        .on_hover_text("Also removes its clips")
        .clicked();
    if delete {
        studio.remove_pattern(track, pattern);
    }
    delete
}

fn pattern_fields(ui: &mut egui::Ui, studio: &mut Studio, track: TrackId, pattern: PatternId) {
    let Some(p) = studio.song().track(track).and_then(|t| t.pattern(pattern)) else {
        return;
    };
    let (stored_name, length) = (p.name.clone(), p.length);
    let typing = &mut studio.views.roll.name;
    if let Some(name) = rename_field(ui, typing, (track, pattern), &stored_name, 100.0) {
        studio.edit(|song| patterns::rename(song, track, pattern, &name));
    }
    let timing = studio.song().timing();
    let bar = timing.ticks_per_bar();
    let beat = timing.ticks_per_beat as Tick;
    let mut bars = length / bar;
    // Beats with fractions, for lengths that are not whole beats (a half-beat pattern).
    let mut beats = (length % bar) as f64 / beat as f64;
    ui.label("Length");
    let bars_text = if bars == 1 { " bar" } else { " bars" };
    let a = ui.add(song_value(&mut bars, 0..=patterns::MAX_LENGTH / bar.max(1)).suffix(bars_text));
    let b = ui.add(
        song_value(&mut beats, 0.0..=timing.beats_per_bar as f64)
            .speed(0.05)
            .custom_formatter(|beats, _| number_text(beats, 3))
            .suffix(" beats"),
    );
    let b = b.on_hover_text("Fractions are parts of a beat: 0.5 is an eighth note");
    if a.changed() || b.changed() {
        let mut ticks = (beats * beat as f64).round() as Tick;
        if b.dragged() {
            ticks = grid::round(ticks as f64, (beat / 4).max(1));
        }
        let new = (bars * bar + ticks).max(1);
        studio.change(|song| patterns::set_length(song, track, pattern, new));
    }
}

fn ruler_ui(
    ui: &mut egui::Ui,
    studio: &mut Studio,
    track: TrackId,
    pattern: PatternId,
    ruler: Rect,
) {
    let response = ui.interact(ruler, Id::new("roll-ruler"), Sense::click_and_drag());
    timeline_scroll(ui, &response, &mut studio.views.roll.timeline, ruler.left());
    let Some(length) = studio.pattern().map(|p| p.length) else {
        return;
    };
    let timing = studio.song().timing();
    let timeline = studio.views.roll.timeline;
    let painter = ui.painter_at(ruler);
    painter.rect_filled(ruler, CornerRadius::ZERO, Color32::from_gray(24));
    let beat = timing.ticks_per_beat as Tick;
    let (from, to) = timeline.visible(ruler.width());
    let beat_px = beat as f32 * timeline.px_per_tick;
    let mut index = (from / beat as f64).floor() as u64;
    while (index * beat) as f64 <= to {
        let tick = index * beat;
        let x = timeline.x(ruler.left(), tick as f64);
        let position = timing.position(tick);
        let label = if position.beat == 0 {
            Some(format!("{}", position.bar + 1))
        } else if beat_px > 28.0 {
            Some(format!("{}.{}", position.bar + 1, position.beat + 1))
        } else {
            None
        };
        if let Some(label) = label {
            painter.vline(
                x,
                ruler.center().y..=ruler.bottom(),
                Stroke::new(1.0, colors::GRID_BAR),
            );
            painter.text(
                pos2(x + 3.0, ruler.bottom() - 1.0),
                Align2::LEFT_BOTTOM,
                label,
                FontId::monospace(10.0),
                Color32::from_gray(180),
            );
        }
        index += 1;
    }
    let end = timeline.x(ruler.left(), length as f64);
    let handle = [
        pos2(end - 6.0, ruler.top()),
        pos2(end + 6.0, ruler.top()),
        pos2(end, ruler.bottom()),
    ];
    painter.add(egui::Shape::convex_polygon(
        handle.to_vec(),
        colors::ACCENT,
        Stroke::NONE,
    ));

    let (pressed, down, pointer) = primary_pointer(ui);
    let Some(pointer) = pointer else { return };
    let tick = timeline.tick(ruler.left(), pointer.x);
    let step = studio.views.roll.snap.step(&timing);
    let on_end = (pointer.x - end).abs() < 8.0;
    let resizing = matches!(studio.views.roll.drag, Some(Drag::Length { .. }));
    if resizing || (response.hovered() && on_end) {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if response.hovered() && pressed && !super::menu_open(ui.ctx()) {
        studio.views.roll.drag = Some(if on_end {
            Drag::Length {
                press_x: pointer.x,
                moved: false,
            }
        } else {
            Drag::Seek
        });
    }
    if !down {
        if matches!(
            studio.views.roll.drag,
            Some(Drag::Length { .. } | Drag::Seek)
        ) {
            studio.views.roll.drag = None;
        }
        return;
    }
    match studio.views.roll.drag {
        // A click leaves a length off the grid as it is.
        Some(Drag::Length { press_x, moved })
            if moved || (pointer.x - press_x).abs() >= DRAG_START =>
        {
            studio.views.roll.drag = Some(Drag::Length {
                press_x,
                moved: true,
            });
            let new = grid::round(tick, step).max(step);
            if new != length {
                studio.change(|song| patterns::set_length(song, track, pattern, new));
            }
        }
        Some(Drag::Seek) if response.is_pointer_button_down_on() || response.dragged() => {
            let at = grid::floor(tick, step).min(length.saturating_sub(1));
            seek_in_pattern(studio, track, pattern, at);
        }
        _ => {}
    }
    response.on_hover_text_at_pointer("Click to seek here; drag the marker to change the length");
}

/// Seeks to `tick` of the pattern: in song mode at its first clip, otherwise in pattern
/// mode.
fn seek_in_pattern(studio: &mut Studio, track: TrackId, pattern: PatternId, tick: Tick) {
    if studio.playback.mode == PlayMode::Song {
        let clip = studio
            .song()
            .arrangement
            .iter()
            .filter(|c| c.track == track && c.pattern == pattern)
            .map(|c| c.start)
            .min();
        match clip {
            Some(start) => return studio.seek(start + tick),
            None => studio.set_mode(PlayMode::Pattern),
        }
    }
    studio.seek(tick);
}

fn grid_ui(ui: &mut egui::Ui, studio: &mut Studio, track: TrackId, grid: Rect, names: KeyLabels) {
    let response = ui.interact(grid, Id::new("roll-grid"), Sense::click_and_drag());
    let dy = timeline_scroll(ui, &response, &mut studio.views.roll.timeline, grid.left());
    {
        let roll = &mut studio.views.roll;
        let rows = grid.height() / roll.row_height;
        roll.top = (roll.top + dy / roll.row_height).clamp(rows.min(128.0), 128.0);
    }
    let Some(pattern) = studio.pattern().cloned() else {
        return;
    };
    follow_playhead(ui, studio, track, pattern.id, grid);
    let timing = studio.song().timing();
    let roll = &studio.views.roll;
    let timeline = roll.timeline;
    let painter = ui.painter_at(grid);

    // Rows.
    let low = roll.key_at(grid.top(), grid.bottom());
    let high = roll.key_at(grid.top(), grid.top());
    let highlight = pattern
        .highlight
        .as_ref()
        .and_then(|h| Some((insert::highlighted_classes(h)?, h.root)));
    for key in low..=high {
        let (y0, y1) = roll.row(grid.top(), key);
        // Keys that play a sampler zone stand out.
        let zone = if names.zone(key).is_some() { 6 } else { 0 };
        let gray = match roll.layout {
            KeyLayout::Piano if is_black(key) => 24 + zone,
            KeyLayout::Piano => 31 + zone,
            KeyLayout::Semitones => 28 + zone,
        };
        // Highlighted notes are warmer, their root more so.
        let fill = match highlight {
            Some((_, root)) if key % 12 == root => colors::warm(gray, 44),
            Some((classes, _)) if classes & 1 << (key % 12) != 0 => colors::warm(gray, 24),
            _ => Color32::from_gray(gray),
        };
        painter.rect_filled(
            Rect::from_x_y_ranges(grid.x_range(), y0..=y1),
            CornerRadius::ZERO,
            fill,
        );
        if key % 12 == 0 {
            painter.hline(grid.x_range(), y1, Stroke::new(1.0, Color32::from_gray(60)));
        } else if roll.layout == KeyLayout::Semitones && roll.row_height >= 6.0 {
            // Even rows have no black and white to tell them apart.
            painter.hline(grid.x_range(), y1, Stroke::new(1.0, Color32::from_gray(21)));
        }
    }
    super::draw_grid(&painter, grid, &timeline, &timing, roll.snap.step(&timing));
    shade_after(
        &painter,
        grid,
        timeline.x(grid.left(), pattern.length as f64),
    );

    // Notes.
    for (index, note) in pattern.notes.iter().enumerate() {
        let (y0, y1) = roll.row(grid.top(), note.key);
        let x0 = timeline.x(grid.left(), note.start as f64);
        let x1 = timeline.x(grid.left(), (note.start + note.length) as f64);
        let rect = Rect::from_x_y_ranges(x0..=x1.max(x0 + 3.0), (y0 + 1.0)..=(y1 - 1.0));
        if !rect.intersects(grid) {
            continue;
        }
        let selected = studio.sel.notes.contains(&index);
        let outside = note.start >= pattern.length;
        let base = colors::ACCENT.gamma_multiply(0.45 + 0.55 * note.velocity);
        let fill = if outside {
            base.gamma_multiply(0.3)
        } else {
            base
        };
        painter.rect_filled(rect, CornerRadius::same(2), fill);
        let stroke = if selected {
            colors::SELECTED
        } else {
            Color32::from_black_alpha(140)
        };
        painter.rect_stroke(
            rect,
            CornerRadius::same(2),
            Stroke::new(if selected { 1.5 } else { 1.0 }, stroke),
            StrokeKind::Inside,
        );
        // Where a timing lane moves the note: a tick at its sounding start, joined to the
        // drawn one.
        let offset_ms = automation::timing_offset_ms(&pattern, note.start);
        if offset_ms.abs() >= 0.5 {
            let beats = offset_ms / 1000.0 * timing.bpm_at(note.start as f64) / 60.0;
            let sounds = note.start as f64 + beats * timing.ticks_per_beat as f64;
            let x = timeline.x(grid.left(), sounds);
            let mark = Stroke::new(1.5, Color32::from_white_alpha(170));
            painter.vline(x, (y0 + 1.0)..=(y1 - 1.0), mark);
            painter.hline(
                x0.min(x)..=x0.max(x),
                (y0 + y1) / 2.0,
                Stroke::new(1.0, mark.color),
            );
        }
        if rect.width() > 30.0 && roll.row_height >= 10.0 {
            painter.with_clip_rect(rect.intersect(grid)).text(
                rect.left_center() + Vec2::new(3.0, 0.0),
                Align2::LEFT_CENTER,
                names.short(note.key),
                FontId::proportional(9.0),
                Color32::from_black_alpha(200),
            );
        }
    }
    draw_take(&painter, studio, grid, pattern.id);
    if pattern.notes.is_empty() && studio.take.is_none() {
        super::empty_hint(
            &painter,
            grid,
            "Click to draw a note, drag right for a longer one",
        );
    }
    if studio.views.roll.drag.is_none()
        && let Some(pos) = response.hover_pos()
    {
        let tick = timeline.tick(grid.left(), pos.x);
        let key = roll.key_at(grid.top(), pos.y);
        if let Some(index) = notes::note_at(&pattern, tick, key) {
            let note = pattern.notes[index];
            let velocity = (note.velocity * 100.0).round();
            response.clone().on_hover_text_at_pointer(format!(
                "{}, velocity {velocity:.0}%",
                names.long(note.key)
            ));
        }
    }

    // Playhead.
    let playhead = studio.engine.playhead();
    let position = studio.pattern_position(track, pattern.id, playhead.tick);
    if let Some(tick) = position.filter(|_| playhead.playing || playhead.tick > 0.0) {
        let x = timeline.x(grid.left(), tick);
        painter.vline(x, grid.y_range(), Stroke::new(1.5, colors::PLAYHEAD));
    }

    if let (Some(Drag::Select { from, .. }), Some(now)) = (
        &studio.views.roll.drag,
        ui.input(|i| i.pointer.interact_pos()),
    ) {
        let band = Rect::from_two_pos(*from, now);
        painter.rect_filled(
            band,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(255, 241, 208, 25),
        );
        outline(&painter, band, 0, colors::SELECTED);
    }

    let open_menu = grid_input(ui, studio, &response, grid);
    grid_menu(studio, &response, open_menu);
}

/// Keeps the playhead in view while the pattern plays, unless a mouse button is held.
fn follow_playhead(
    ui: &egui::Ui,
    studio: &mut Studio,
    track: TrackId,
    pattern: PatternId,
    grid: Rect,
) {
    let playhead = studio.engine.playhead();
    let now = studio
        .pattern_position(track, pattern, playhead.tick)
        .filter(|_| playhead.playing);
    let last = std::mem::replace(&mut studio.views.roll.followed, now);
    if let (Some(last), Some(now)) = (last, now)
        && studio.views.follow
        && !ui.input(|i| i.pointer.any_down())
    {
        let timeline = &mut studio.views.roll.timeline;
        timeline.follow(last, now, grid.width());
    }
}

/// The notes of the take being recorded into `pattern`, outlined until the take ends and they
/// join it; held ones reach the playhead.
fn draw_take(painter: &egui::Painter, studio: &Studio, grid: Rect, pattern: PatternId) {
    let Some(take) = studio.take.as_ref().filter(|t| t.pattern == pattern) else {
        return;
    };
    let roll = &studio.views.roll;
    let playhead = studio.engine.playhead();
    let held = take.held().iter().map(|h| {
        let length = (playhead.elapsed - h.elapsed).max(1.0);
        (h.key, h.start as f64, length)
    });
    let notes = take
        .notes
        .iter()
        .map(|n| (n.key, n.start as f64, n.length as f64));
    for (key, start, length) in notes.chain(held) {
        let (y0, y1) = roll.row(grid.top(), key);
        let x0 = roll.timeline.x(grid.left(), start);
        let x1 = roll.timeline.x(grid.left(), start + length).max(x0 + 3.0);
        let rect = Rect::from_x_y_ranges(x0..=x1, (y0 + 1.0)..=(y1 - 1.0));
        painter.rect_filled(
            rect,
            CornerRadius::same(2),
            colors::RECORD.gamma_multiply(0.35),
        );
        painter.rect_stroke(
            rect,
            CornerRadius::same(2),
            Stroke::new(1.5, colors::RECORD),
            StrokeKind::Inside,
        );
    }
}

/// The menu a right-click on empty grid space opens: the copied notes pasted with the first
/// on the clicked spot, a chord on the clicked key, as long as the last drawn note, or a scale
/// from it, a grid step per note.
fn grid_menu(studio: &mut Studio, response: &egui::Response, open: bool) {
    let Some(spot) = studio.views.roll.menu_at else {
        return;
    };
    let (start, root) = (spot.tick, spot.key);
    let copied = studio.note_clipboard.len();
    let roll = &studio.views.roll;
    let length = roll.note_length.max(1);
    let step = match roll.snap {
        Snap::Off => length,
        snap => snap.step(&studio.song().timing()),
    };
    let velocity = studio.velocity;
    let current = studio.pattern().and_then(|p| p.highlight.clone());
    let layout = roll.layout;
    let mut chosen = None;
    let mut paste = false;
    let mut highlight = None;
    let mut new_layout = None;
    egui::Popup::menu(response)
        .open_memory(open.then_some(egui::SetOpenCommand::Bool(true)))
        .at_pointer_fixed()
        .show(|ui| {
            ui.label(egui::RichText::new(format!("On {}", note_name(root))).weak());
            if copied > 0 {
                let label = match copied {
                    1 => "Paste note here".to_owned(),
                    n => format!("Paste {n} notes here"),
                };
                paste = ui
                    .button(label)
                    .on_hover_text(
                        "The first copied note goes here, and the others keep their distance \
                         from it in time and pitch",
                    )
                    .clicked();
            }
            if spot.in_pattern {
                ui.menu_button("Insert chord", |ui| {
                    for chord in &insert::CHORDS {
                        if ui.button(chord_label(chord, root)).clicked() {
                            chosen = Some(chord.notes(root, start, length, velocity));
                        }
                    }
                });
                for (label, direction) in [
                    ("Insert scale up", Direction::Up),
                    ("Insert scale down", Direction::Down),
                ] {
                    ui.menu_button(label, |ui| {
                        for scale in &insert::SCALES {
                            if ui.button(scale.name).clicked() {
                                chosen = Some(scale.notes(root, direction, start, step, velocity));
                            }
                        }
                    });
                }
            }
            ui.separator();
            let class = root % 12;
            let item = |kind, name: &str| Highlight {
                root: class,
                kind,
                name: name.into(),
            };
            ui.menu_button(format!("Highlight {} scale", pitch_class(root)), |ui| {
                for scale in &insert::SCALES {
                    let this = item(HighlightKind::Scale, scale.name);
                    if ui
                        .selectable_label(current.as_ref() == Some(&this), scale.name)
                        .clicked()
                    {
                        highlight = Some(Some(this));
                    }
                }
            });
            ui.menu_button(format!("Highlight {} chord", pitch_class(root)), |ui| {
                for chord in &insert::CHORDS {
                    let this = item(HighlightKind::Chord, chord.name);
                    if ui
                        .selectable_label(current.as_ref() == Some(&this), chord_label(chord, root))
                        .clicked()
                    {
                        highlight = Some(Some(this));
                    }
                }
            });
            if current.is_some() && ui.button("Highlighting off").clicked() {
                highlight = Some(None);
            }
            ui.separator();
            ui.menu_button("Show keys as", |ui| new_layout = layout_choice(ui, layout));
        });
    if let Some(new) = chosen
        && let Some(indices) = studio.edit_pattern(|p| insert::insert_notes(p, &new))
    {
        studio.sel.notes = indices;
    }
    if paste {
        studio.paste_notes(Some((start, root)), step);
    }
    if let Some(highlight) = highlight {
        studio.edit_pattern(|p| insert::set_highlight(p, highlight));
    }
    if let Some(layout) = new_layout {
        set_layout(studio, layout);
    }
}

/// The key layouts as radio items; the one clicked, if any.
fn layout_choice(ui: &mut egui::Ui, current: KeyLayout) -> Option<KeyLayout> {
    let mut chosen = None;
    for layout in KeyLayout::ALL {
        if ui.radio(current == layout, layout.label()).clicked() {
            chosen = Some(layout);
        }
    }
    chosen
}

fn set_layout(studio: &mut Studio, layout: KeyLayout) {
    studio.views.roll.layout = layout;
    if let Err(e) = layout.save() {
        studio
            .log
            .error(format!("The key layout was not remembered: {e}"));
    }
}

/// "Minor  (A C E)": the chord on `root` with its notes.
fn chord_label(chord: &insert::Chord, root: u8) -> String {
    let keys: Vec<String> = chord.keys(root).into_iter().map(pitch_class).collect();
    format!("{}  ({})", chord.name, keys.join(" "))
}

fn audition(studio: &mut Studio, key: Option<u8>) {
    studio.release(NoteSource::Audition);
    if let Some(key) = key
        && !studio.is_playing()
    {
        let velocity = studio.velocity;
        studio.note_on(NoteSource::Audition, key, velocity);
    }
}

/// Handles the grid's pointer input; returns whether a right-click asks for the insert menu.
fn grid_input(ui: &egui::Ui, studio: &mut Studio, response: &egui::Response, grid: Rect) -> bool {
    let (pressed, secondary_pressed, down, secondary_down, pointer, modifiers) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.secondary_pressed(),
            i.pointer.primary_down(),
            i.pointer.secondary_down(),
            i.pointer.interact_pos(),
            i.modifiers,
        )
    });
    let Some(pos) = pointer else { return false };
    let Some(pattern) = studio.pattern().cloned() else {
        return false;
    };
    let timing = studio.song().timing();
    let roll = &studio.views.roll;
    let timeline = roll.timeline;
    let tick = timeline.tick(grid.left(), pos.x);
    let key = roll.key_at(grid.top(), pos.y);
    let step = if modifiers.alt {
        1
    } else {
        roll.snap.step(&timing)
    };

    let on_edge = |note: &Note| {
        let x0 = timeline.x(grid.left(), note.start as f64);
        let x1 = timeline.x(grid.left(), (note.start + note.length) as f64);
        pos.x >= x1 - EDGE && x1 - x0 > 2.0 * EDGE
    };
    let under = notes::note_at(&pattern, tick, key);
    let resizing = matches!(studio.views.roll.drag, Some(Drag::Resize { .. }));
    let selecting = modifiers.shift || modifiers.command;
    let over_edge = response.hovered()
        && !selecting
        && studio.views.roll.drag.is_none()
        && under.is_some_and(|index| on_edge(&pattern.notes[index]));
    if resizing || over_edge {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    let menu_open = super::menu_open(ui.ctx());

    if response.hovered() && pressed && !menu_open {
        studio.views.focus = Focus::Roll;
        let drag = if selecting {
            let base = if modifiers.shift {
                studio.sel.notes.clone()
            } else {
                Vec::new()
            };
            Some(Drag::Select { from: pos, base })
        } else if let Some(index) = under {
            let note = pattern.notes[index];
            if !studio.sel.notes.contains(&index) {
                studio.sel.notes = vec![index];
            }
            let origin = notes::origin(&pattern, &studio.sel.notes);
            if on_edge(&note) {
                Some(Drag::Resize {
                    origin,
                    anchor_tick: tick,
                })
            } else {
                audition(studio, Some(note.key));
                Some(Drag::Move {
                    origin,
                    anchor_tick: tick,
                    anchor_key: key as i32,
                })
            }
        } else if tick >= 0.0 && tick < pattern.length as f64 {
            let start = grid::floor(tick, step);
            let default_length = studio.views.roll.note_length.max(1);
            let note = Note {
                start,
                length: default_length,
                key,
                velocity: studio.velocity,
            };
            let index = studio.change_pattern(|p| notes::add_note(p, note));
            studio.sel.notes = index.into_iter().collect();
            audition(studio, Some(key));
            index.map(|index| Drag::Create {
                index,
                start,
                default_length,
            })
        } else {
            studio.sel.notes.clear();
            None
        };
        studio.views.roll.drag = drag;
    }
    if response.hovered() && secondary_pressed && !(menu_open && under.is_some()) {
        studio.views.focus = Focus::Roll;
        studio.views.roll.menu_at = (tick >= 0.0).then(|| MenuSpot {
            tick: grid::floor(tick, step),
            key,
            in_pattern: tick < pattern.length as f64,
        });
        studio.views.roll.drag = Some(Drag::Erase {
            from: pos,
            erased: false,
        });
    }

    let drag = studio.views.roll.drag.clone();
    if !down && !secondary_down {
        // A drawn or resized note sets the length of the next one.
        let sized = match &drag {
            Some(Drag::Create { index, .. }) => Some(*index),
            Some(Drag::Resize { origin, .. }) => origin.first().map(|(index, _)| *index),
            _ => None,
        };
        if let Some(note) = sized.and_then(|index| studio.pattern()?.notes.get(index)) {
            studio.views.roll.note_length = note.length;
        }
        if matches!(
            drag,
            Some(
                Drag::Create { .. }
                    | Drag::Resize { .. }
                    | Drag::Move { .. }
                    | Drag::Select { .. }
                    | Drag::Erase { .. }
            )
        ) {
            studio.views.roll.drag = None;
        }
        studio.release(NoteSource::Audition);
        return matches!(drag, Some(Drag::Erase { from, erased: false })
            if from.distance(pos) <= CLICK_SLOP && studio.views.roll.menu_at.is_some());
    }
    match drag {
        Some(Drag::Move {
            origin,
            anchor_tick,
            anchor_key,
        }) => {
            let ticks = grid::round_delta(tick - anchor_tick, step);
            let keys = key as i32 - anchor_key;
            let first_key = |studio: &Studio| {
                let (index, _) = origin.first()?;
                Some(studio.pattern()?.notes.get(*index)?.key)
            };
            let before = first_key(studio);
            studio.update_pattern(|p| notes::move_notes(p, &origin, ticks, keys));
            let after = first_key(studio);
            if before != after {
                audition(studio, after);
            }
        }
        Some(Drag::Resize {
            origin,
            anchor_tick,
        }) => {
            let ticks = grid::round_delta(tick - anchor_tick, step);
            studio.update_pattern(|p| notes::resize_notes(p, &origin, ticks, step));
        }
        Some(Drag::Create {
            index,
            start,
            default_length,
        }) => {
            let end = grid::round(tick, step);
            let length = if end > start + default_length {
                end - start
            } else {
                default_length
            };
            studio.update_pattern(|p| p.notes.get_mut(index).map(|n| n.length = length).is_some());
        }
        Some(Drag::Select { from, base }) => {
            let (t0, t1) = (timeline.tick(grid.left(), from.x), tick);
            let roll = &studio.views.roll;
            let (k0, k1) = (roll.key_at(grid.top(), from.y), key);
            let mut selection = base;
            for index in notes::notes_in(&pattern, t0, t1, k0.min(k1), k0.max(k1)) {
                if !selection.contains(&index) {
                    selection.push(index);
                }
            }
            studio.sel.notes = selection;
        }
        Some(Drag::Erase { from, .. }) if secondary_down => {
            if let Some(index) = notes::note_at(&pattern, tick, key) {
                studio.change_pattern(|p| notes::remove_notes(p, &[index]));
                studio.sel.notes.clear();
                studio.views.roll.drag = Some(Drag::Erase { from, erased: true });
            }
        }
        _ => {}
    }
    false
}

fn keyboard_ui(
    ui: &mut egui::Ui,
    studio: &mut Studio,
    track: TrackId,
    rect: Rect,
    names: KeyLabels,
) {
    let response = ui.interact(rect, Id::new("roll-keys"), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let roll = &studio.views.roll;
    let held: Vec<u8> = studio.held_keys(track).collect();
    let low = roll.key_at(rect.top(), rect.bottom());
    let high = roll.key_at(rect.top(), rect.top());
    painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_gray(200));
    match roll.layout {
        KeyLayout::Piano => draw_piano_keys(&painter, roll, rect, low..=high, &held, &names),
        KeyLayout::Semitones => draw_semitone_keys(&painter, roll, rect, low..=high, &held, &names),
    }
    if roll.row_height >= 8.0 {
        for key in low..=high {
            if let Some(name) = names.zone(key) {
                draw_key_name(&painter, rect, roll.row(rect.top(), key), name);
            }
        }
    }

    // Mouse playing with the left button; the right one opens the layout menu.
    let (down, pointer) = ui.input(|i| (i.pointer.primary_down(), i.pointer.interact_pos()));
    let pressed_here =
        down && (response.is_pointer_button_down_on() || studio.views.roll.mouse_key.is_some());
    let wanted = match pointer {
        Some(pos) if pressed_here && rect.contains(pos) => Some(match roll.layout {
            KeyLayout::Piano => piano_key_at(roll, rect, pos),
            KeyLayout::Semitones => roll.key_at(rect.top(), pos.y),
        }),
        _ => None,
    };
    if wanted != studio.views.roll.mouse_key {
        if let Some(old) = studio.views.roll.mouse_key {
            studio.note_off(NoteSource::Mouse, old);
        }
        if let Some(key) = wanted {
            let velocity = studio.velocity;
            studio.note_on(NoteSource::Mouse, key, velocity);
        }
        studio.views.roll.mouse_key = wanted;
    }
    let mut new_layout = None;
    response.context_menu(|ui| {
        ui.label(egui::RichText::new("Show keys as").weak());
        new_layout = layout_choice(ui, studio.views.roll.layout);
    });
    if let Some(layout) = new_layout {
        set_layout(studio, layout);
    }
    let hovered = response
        .hover_pos()
        .map(|pos| studio.views.roll.key_at(rect.top(), pos.y));
    let hint = "Click to play the track's instrument; right-click to show the keys differently";
    match hovered.filter(|key| names.zone(*key).is_some()) {
        Some(key) => response.on_hover_text_at_pointer(format!("{}\n{hint}", names.long(key))),
        None => response.on_hover_text_at_pointer(hint),
    };
}

/// White keys across the full width, widened into the gaps between black keys, and the black
/// keys over them.
fn draw_piano_keys(
    painter: &egui::Painter,
    roll: &RollState,
    rect: Rect,
    keys: std::ops::RangeInclusive<u8>,
    held: &[u8],
    names: &KeyLabels,
) {
    for key in keys.clone().filter(|k| !is_black(*k)) {
        let (y0, y1) = roll.row(rect.top(), key);
        // White keys widen into the gaps the black keys leave.
        let up = if key < 127 && is_black(key + 1) {
            roll.row_height / 2.0
        } else {
            0.0
        };
        let down = if key > 0 && is_black(key - 1) {
            roll.row_height / 2.0
        } else {
            0.0
        };
        let key_rect = Rect::from_x_y_ranges(rect.x_range(), (y0 - up)..=(y1 + down));
        let fill = if held.contains(&key) {
            colors::ACCENT
        } else {
            Color32::from_gray(225)
        };
        painter.rect_filled(
            key_rect.shrink2(Vec2::new(0.0, 0.5)),
            CornerRadius::ZERO,
            fill,
        );
        painter.hline(
            rect.x_range(),
            y1 + down,
            Stroke::new(1.0, Color32::from_gray(140)),
        );
        if key % 12 == 0 && names.zone(key).is_none() {
            painter.text(
                pos2(rect.right() - 4.0, (y0 + y1) / 2.0),
                Align2::RIGHT_CENTER,
                note_name(key),
                FontId::proportional(10.0),
                Color32::from_gray(60),
            );
        }
    }
    for key in keys.filter(|k| is_black(*k)) {
        let (y0, y1) = roll.row(rect.top(), key);
        let key_rect = Rect::from_min_max(
            pos2(rect.left(), y0),
            pos2(rect.left() + rect.width() * 0.6, y1),
        );
        let fill = if held.contains(&key) {
            colors::ACCENT.gamma_multiply(0.8)
        } else {
            Color32::from_gray(35)
        };
        painter.rect_filled(key_rect, CornerRadius::same(1), fill);
    }
}

/// One even key per row, each named when there is room, with a firmer line under every C.
fn draw_semitone_keys(
    painter: &egui::Painter,
    roll: &RollState,
    rect: Rect,
    keys: std::ops::RangeInclusive<u8>,
    held: &[u8],
    names: &KeyLabels,
) {
    for key in keys {
        let (y0, y1) = roll.row(rect.top(), key);
        let fill = if held.contains(&key) {
            colors::ACCENT
        } else {
            Color32::from_gray(215)
        };
        painter.rect_filled(
            Rect::from_x_y_ranges(rect.x_range(), y0..=y1).shrink2(Vec2::new(0.0, 0.5)),
            CornerRadius::ZERO,
            fill,
        );
        let octave = key % 12 == 0;
        let edge = if octave {
            Stroke::new(1.5, Color32::from_gray(80))
        } else {
            Stroke::new(1.0, Color32::from_gray(150))
        };
        painter.hline(rect.x_range(), y1, edge);
        if names.zone(key).is_none() && (octave || roll.row_height >= 10.0) {
            let (text, color) = if octave {
                (note_name(key), Color32::from_gray(60))
            } else {
                (pitch_class(key), Color32::from_gray(115))
            };
            painter.text(
                pos2(rect.right() - 4.0, (y0 + y1) / 2.0),
                Align2::RIGHT_CENTER,
                text,
                FontId::proportional(if octave { 10.0 } else { 9.0 }),
                color,
            );
        }
    }
}

/// The piano key under `pos`. Right of the black keys, the white keys either side reach
/// halfway into a black key's row.
fn piano_key_at(roll: &RollState, rect: Rect, pos: Pos2) -> u8 {
    let key = roll.key_at(rect.top(), pos.y);
    if !is_black(key) || pos.x < rect.left() + rect.width() * 0.6 {
        return key;
    }
    let (y0, y1) = roll.row(rect.top(), key);
    // Black keys are never 0 or 127.
    if pos.y < (y0 + y1) / 2.0 {
        key + 1
    } else {
        key - 1
    }
}

/// A sampler zone's name on its key's row, right-aligned on a light label, cut short to fit.
fn draw_key_name(painter: &egui::Painter, keys: Rect, (y0, y1): (f32, f32), name: &str) {
    let size = ((y1 - y0) - 2.0).clamp(8.0, 11.0);
    let mut job = egui::text::LayoutJob::simple_singleline(
        name.to_owned(),
        FontId::proportional(size),
        Color32::from_gray(20),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(keys.width() - 10.0);
    let galley = painter.layout_job(job);
    let width = galley.size().x;
    let label = Rect::from_min_max(
        pos2(keys.right() - width - 6.0, y0 + 0.5),
        pos2(keys.right() - 1.0, y1 - 0.5),
    );
    painter.rect_filled(
        label,
        CornerRadius::same(2),
        Color32::from_rgb(0xf3, 0xe2, 0xbf),
    );
    let top = (y0 + y1) / 2.0 - galley.size().y / 2.0;
    painter.galley(
        pos2(label.left() + 3.0, top),
        galley,
        Color32::from_gray(20),
    );
}

fn velocity_ui(ui: &mut egui::Ui, studio: &mut Studio, rect: Rect) {
    let response = ui.interact(rect, Id::new("roll-velocity"), Sense::click_and_drag());
    timeline_scroll(ui, &response, &mut studio.views.roll.timeline, rect.left());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_gray(22));
    let Some(pattern) = studio.pattern().cloned() else {
        return;
    };
    let timeline = studio.views.roll.timeline;
    let inner = rect.shrink2(Vec2::new(0.0, 4.0));
    for (index, note) in pattern.notes.iter().enumerate() {
        let x = timeline.x(rect.left(), note.start as f64);
        let y = inner.bottom() - note.velocity * inner.height();
        let color = if studio.sel.notes.contains(&index) {
            colors::SELECTED
        } else {
            colors::ACCENT
        };
        painter.vline(x, inner.bottom()..=y, Stroke::new(2.0, color));
        painter.circle_filled(pos2(x, y), 3.0, color);
    }

    let (pressed, down, pointer) = primary_pointer(ui);
    let Some(pos) = pointer else { return };
    if response.hovered() && pressed && !super::menu_open(ui.ctx()) {
        studio.views.focus = Focus::Roll;
        studio.views.roll.drag = Some(Drag::Velocity { last_x: pos.x });
    }
    let Some(Drag::Velocity { last_x }) = studio.views.roll.drag else {
        return;
    };
    if !down {
        studio.views.roll.drag = None;
        return;
    }
    let velocity = ((inner.bottom() - pos.y) / inner.height()).clamp(0.0, 1.0);
    let (from, to) = (last_x.min(pos.x) - 4.0, last_x.max(pos.x) + 4.0);
    // A single selected note is usually just the last one drawn.
    let only_selected = studio.sel.notes.len() > 1;
    let hit: Vec<usize> = pattern
        .notes
        .iter()
        .enumerate()
        .filter(|(i, n)| {
            let x = timeline.x(rect.left(), n.start as f64);
            x >= from && x <= to && (!only_selected || studio.sel.notes.contains(i))
        })
        .map(|(i, _)| i)
        .collect();
    if !hit.is_empty() {
        studio.update_pattern(|p| notes::set_velocity(p, &hit, velocity));
    }
    studio.views.roll.drag = Some(Drag::Velocity { last_x: pos.x });
}

/// Ctrl+C copies the selected notes, Ctrl+X also removes them; Ctrl+V pastes them after the pattern's last note.
fn clipboard_keys(ui: &egui::Ui, studio: &mut Studio) {
    if !takes_keys(ui, studio) {
        return;
    }
    let keys = super::clipboard_keys(ui);
    if keys.copy || keys.cut {
        let count = studio.copy_notes();
        if count > 0 {
            // Text on the clipboard, so the desktop sends the paste.
            ui.ctx().copy_text(format!("Music Maker notes: {count}"));
        }
        if keys.cut && count > 0 {
            let selected = std::mem::take(&mut studio.sel.notes);
            studio.edit_pattern(|p| notes::remove_notes(p, &selected));
        }
    }
    if keys.paste {
        let step = studio.views.roll.snap.step(&studio.song().timing());
        studio.paste_notes(None, step);
    }
}

/// Whether the keys are the piano roll's now. Not during a drag, which holds notes by their
/// place in the pattern.
fn takes_keys(ui: &egui::Ui, studio: &Studio) -> bool {
    studio.views.focus == Focus::Roll
        && studio.views.roll.drag.is_none()
        && !super::keys_taken(ui.ctx())
}

fn keyboard_shortcuts(ui: &egui::Ui, studio: &mut Studio) {
    if !takes_keys(ui, studio) {
        return;
    }
    let timing = studio.song().timing();
    let step = studio.views.roll.snap.step(&timing);
    let (delete, all, duplicate, escape, up, down, left, right, shift) = ui.input_mut(|i| {
        let shift = i.modifiers.shift;
        (
            i.consume_key(egui::Modifiers::NONE, Key::Delete)
                || i.consume_key(egui::Modifiers::NONE, Key::Backspace),
            i.consume_key(egui::Modifiers::COMMAND, Key::A),
            i.consume_key(egui::Modifiers::COMMAND, Key::D),
            i.consume_key(egui::Modifiers::NONE, Key::Escape),
            i.key_pressed(Key::ArrowUp),
            i.key_pressed(Key::ArrowDown),
            i.key_pressed(Key::ArrowLeft),
            i.key_pressed(Key::ArrowRight),
            shift,
        )
    });
    let selected = studio.sel.notes.clone();
    if all && let Some(p) = studio.pattern() {
        studio.sel.notes = (0..p.notes.len()).collect();
    }
    if escape {
        studio.sel.notes.clear();
    }
    if selected.is_empty() {
        return;
    }
    if delete {
        studio.edit_pattern(|p| notes::remove_notes(p, &selected));
        studio.sel.notes.clear();
    }
    if duplicate
        && let Some((start, end)) = studio.pattern().and_then(|p| notes::span(p, &selected))
    {
        let shift_by = (end - start).div_ceil(step) * step;
        if let Some(copies) =
            studio.edit_pattern(|p| notes::duplicate_notes(p, &selected, shift_by))
        {
            studio.sel.notes = copies;
        }
    }
    let semitones = if shift { 12 } else { 1 };
    let keys = match (up, down) {
        (true, false) => semitones,
        (false, true) => -semitones,
        _ => 0,
    };
    let ticks = match (left, right) {
        (true, false) => -(step as i64),
        (false, true) => step as i64,
        _ => 0,
    };
    if keys != 0 || ticks != 0 {
        let origin = studio
            .pattern()
            .map(|p| notes::origin(p, &selected))
            .unwrap_or_default();
        studio.end_gesture();
        studio.update_pattern(|p| notes::move_notes(p, &origin, ticks, keys));
        studio.end_gesture();
    }
}
