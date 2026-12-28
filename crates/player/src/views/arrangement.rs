//! The arrangement: track headers with mixer controls, and pattern clips along a bar
//! timeline with the loop region and the playhead. The master bus's row stays at the bottom.
//!
//! Click an empty lane to put the cursor there (snapped); double-click it to make a new
//! one-bar pattern with a clip there; right-click it for a menu that makes or proposes a
//! pattern, places one of the track's, or pastes the copied one there. Click a clip to select
//! it and open its pattern, drag it to move it, drag its right edge to set its repeats;
//! right-click it to remove it. Where clips overlap, clicking the selected one again selects
//! the next one under the pointer; the selected clip is drawn on top. With the
//! arrangement focused, Ctrl+C copies the selected clip's pattern (Ctrl+X removes the clip
//! too), Ctrl+V pastes it at the cursor (or after the selected clip), moving the cursor past
//! it, and Ctrl+D repeats the selected clip after itself. Click the ruler to seek. Its top strip
//! holds the loop region's two markers: drag one to move that end, or the bar between them to
//! move the whole loop, snapped to the piano roll's grid; a click there toggles looping. Under
//! the ruler, the [tempo strip](super::tempo_strip) holds the tempo changes.

use super::effect_moves::{self, Target};
use super::tempo_strip::{self, TempoStripState};
use super::{
    Focus, Timeline, colors, draw_meter, mixer_slider, outline, primary_pointer, timeline_scroll,
    toggle, toggle_lit,
};
use crate::edit::arrangement::{self as clips, LoopEdge};
use crate::edit::chains::Chain;
use crate::grid::{self, Snap};
use crate::playback::PlayMode;
use crate::studio::Studio;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Pos2, Rect, Sense, Stroke,
    UiBuilder, Vec2, pos2,
};
use song::{Song, Tick, TrackId};
use std::collections::HashSet;

const HEADER_WIDTH: f32 = 220.0;
const RULER_HEIGHT: f32 = 29.0;
const LOOP_STRIP: f32 = 12.0;
/// Pixels either side of a loop marker that still grab it.
const LOOP_GRAB: f32 = 5.0;
/// How far the pointer moves before a press on a clip or in the loop strip becomes a drag.
const DRAG_START: f32 = 3.0;
pub const LANE_HEIGHT: f32 = 50.0;
/// Pixels at a clip's right end that grab its repeat count.
const EDGE: f32 = 8.0;
/// Height of the strip along a lane's bottom that shows clips which only automate.
const STRIP: f32 = 7.0;
/// Height of the master bus's row along the bottom.
pub const MASTER_HEIGHT: f32 = 40.0;

pub struct ArrangementState {
    pub timeline: Timeline,
    pub scroll_y: f32,
    pub snap: Snap,
    drag: Option<Drag>,
    /// Where the clip lanes were drawn last frame.
    pub lanes: Rect,
    pub tempo: TempoStripState,
    /// Show the whole song in the next frame: set when a song opens, and by Fit.
    pub fit_pending: bool,
    /// The panel height the arrangement asks for, to show every track; the app applies it.
    pub height_request: Option<f32>,
    /// Where a click on an empty lane put the cursor: Ctrl+V pastes there.
    pub cursor: Option<(TrackId, Tick)>,
    /// Where the open lane menu (a right-click on empty lane space) acts.
    menu_at: Option<(TrackId, Tick)>,
    /// The right button's press removed a clip, so its release opens no menu.
    removed_clip: bool,
    /// A press on the clip that was already selected, with its start: released without
    /// moving the clip, the click selects the next clip under the pointer.
    cycle: Option<(usize, Tick)>,
    /// Where the playhead was last frame, for following it.
    followed: f64,
}

impl Default for ArrangementState {
    fn default() -> Self {
        Self {
            // A bar is 120 px.
            timeline: Timeline::new(120.0 / 384.0),
            scroll_y: 0.0,
            snap: Snap::Bar,
            drag: None,
            lanes: Rect::NOTHING,
            tempo: TempoStripState::default(),
            fit_pending: true,
            height_request: None,
            cursor: None,
            menu_at: None,
            removed_clip: false,
            cycle: None,
            followed: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    /// A press on a clip; it moves once the pointer has. `grab` is the pointer's offset in
    /// ticks from the clip's start.
    Clip {
        index: usize,
        grab: f64,
        press_x: f32,
        moved: bool,
    },
    /// `grab` is the pointer's offset in ticks from the clip's end.
    Repeats {
        index: usize,
        grab: f64,
    },
    Seek {
        last: Tick,
    },
    /// A press in the loop strip; one that never moves toggles looping. `grab` is the
    /// pointer's offset in ticks from the marker or region start it holds.
    Loop {
        grip: Option<LoopGrip>,
        grab: f64,
        press_x: f32,
        moved: bool,
    },
}

/// What a press in the loop strip holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoopGrip {
    Edge(LoopEdge),
    /// The bar between the markers: the whole region moves.
    Region,
}

pub fn show(ui: &mut egui::Ui, studio: &mut Studio) {
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    let left = rect.left() + HEADER_WIDTH;
    let ruler_bottom = rect.top() + RULER_HEIGHT;
    let strip_bottom = ruler_bottom + tempo_strip::HEIGHT;
    let corner = Rect::from_min_max(rect.min, pos2(left, ruler_bottom));
    let ruler = Rect::from_min_max(pos2(left, rect.top()), pos2(rect.right(), ruler_bottom));
    let strip = Rect::from_min_max(pos2(left, ruler_bottom), pos2(rect.right(), strip_bottom));
    let strip_label = Rect::from_min_max(pos2(rect.left(), ruler_bottom), pos2(left, strip_bottom));
    let master_top = (rect.bottom() - MASTER_HEIGHT).max(strip_bottom);
    let lanes = Rect::from_min_max(pos2(left, strip_bottom), pos2(rect.right(), master_top));
    let headers = Rect::from_min_max(pos2(rect.left(), lanes.top()), pos2(left, master_top));
    let master_header =
        Rect::from_min_max(pos2(rect.left(), master_top), pos2(left, rect.bottom()));
    let master_lane = Rect::from_min_max(pos2(left, master_top), rect.max);

    let content = (studio.song().tracks.len() as f32 + 1.0) * LANE_HEIGHT;
    let max_scroll = (content - lanes.height()).max(0.0);
    studio.views.arrangement.scroll_y = studio.views.arrangement.scroll_y.clamp(0.0, max_scroll);

    studio.views.arrangement.lanes = lanes;
    corner_ui(ui, studio, corner);
    if std::mem::take(&mut studio.views.arrangement.fit_pending) {
        fit_song(studio, rect, lanes);
    }
    lanes_ui(ui, studio, lanes);
    ruler_ui(ui, studio, ruler);
    let step = studio.views.arrangement.snap.step(&studio.song().timing());
    tempo_strip::show(ui, studio, strip, strip_label, step);
    headers_ui(ui, studio, headers);
    master_ui(ui, studio, master_header, master_lane);
    effect_targets(ui, studio, headers, lanes, master_header.union(master_lane));
    clipboard_keys(ui, studio);
}

/// While an effect is dragged from the track panel, each track's row (header and lane) and
/// the master's take it, to the end of their chain: outlined, and filled under the pointer.
fn effect_targets(ui: &egui::Ui, studio: &mut Studio, headers: Rect, lanes: Rect, master: Rect) {
    if studio.views.effect_moves.dragged().is_none() {
        return;
    }
    let scroll_y = studio.views.arrangement.scroll_y;
    let area = headers.union(lanes);
    let mut rows = Vec::new();
    for (index, track) in studio.song().tracks.iter().enumerate() {
        let row = lane_rect(headers, scroll_y, index).union(lane_rect(lanes, scroll_y, index));
        let row = row.intersect(area);
        if row.height() > 0.0 {
            rows.push((row, Target::end(Chain::Track(track.id))));
        }
    }
    if master.height() >= 1.0 {
        rows.push((master, Target::end(Chain::Master)));
    }
    for (row, target) in rows {
        let spot = effect_moves::offer(ui, studio, row, target);
        effect_moves::paint_spot(ui.painter(), row, spot);
    }
}

/// Ctrl+C copies the selected clip's pattern, Ctrl+X removes the clip too; Ctrl+V pastes it at
/// the cursor, or after the selected clip; Ctrl+D repeats the selected clip after itself. Only
/// while the arrangement has the focus and no text field has the keyboard.
fn clipboard_keys(ui: &egui::Ui, studio: &mut Studio) {
    if studio.views.focus != Focus::Arrangement
        || studio.views.arrangement.drag.is_some()
        || super::keys_taken(ui.ctx())
    {
        return;
    }
    let keys = super::clipboard_keys(ui);
    if (keys.copy || keys.cut)
        && let Some(name) = studio.copy_clip()
    {
        // Text on the clipboard, so the desktop sends the paste.
        ui.ctx().copy_text(format!("Music Maker pattern: {name}"));
        if keys.cut
            && let Some(index) = studio.sel.clip
        {
            studio.remove_clip(index);
        }
    }
    if keys.paste {
        studio.paste_clip();
    }
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::D)) {
        studio.duplicate_clip();
    }
}

/// The master bus's row: a header with its fader and meter, and its chain along the lane.
/// A click anywhere on it shows the master in the track panel.
fn master_ui(ui: &mut egui::Ui, studio: &mut Studio, header: Rect, lane: Rect) {
    if header.height() < 1.0 {
        return;
    }
    let selected = studio.sel.master;
    let row = header.union(lane);
    let background = ui.interact(row, Id::new("master-row"), Sense::click());
    if background.clicked() {
        studio.select_master();
    }
    let painter = ui.painter_at(row);
    painter.rect_filled(row, CornerRadius::ZERO, Color32::from_gray(20));
    painter.hline(
        row.x_range(),
        row.top(),
        Stroke::new(1.0, Color32::from_gray(60)),
    );
    paint_header(&painter, header, selected, colors::ACCENT);
    // Both channels, after the master's effects and fader.
    let [left, right] = studio.meters.master;
    for (channel, level) in [left, right].iter().enumerate() {
        let y = header.bottom() - 8.0 + channel as f32 * 3.0;
        draw_meter(
            &painter,
            Rect::from_min_max(
                pos2(header.left() + 8.0, y),
                pos2(header.right() - 6.0, y + 2.0),
            ),
            level,
        );
    }
    let master = &studio.song().master;
    let chain: Vec<String> = master
        .effects
        .iter()
        .map(|slot| {
            let name = studio.slot_name(slot);
            if slot.bypass {
                format!("({name})")
            } else {
                name
            }
        })
        .collect();
    let summary = if chain.is_empty() {
        "Master bus: no effects".to_owned()
    } else {
        format!("Master bus: {}", chain.join(" > "))
    };
    painter.with_clip_rect(lane).text(
        lane.left_center() + Vec2::new(8.0, 0.0),
        Align2::LEFT_CENTER,
        summary,
        FontId::proportional(12.0),
        Color32::from_gray(if chain.is_empty() { 120 } else { 190 }),
    );

    let volume = master.volume_db;
    let inner = Rect::from_min_max(
        header.min + Vec2::new(9.0, 3.0),
        header.max - Vec2::new(6.0, 9.0),
    );
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt("master-header"));
    child.set_clip_rect(header);
    child.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
    child.horizontal(|ui| {
        let text = egui::RichText::new("Master").strong();
        if ui
            .add(egui::Label::new(text).sense(Sense::click()))
            .on_hover_text("The bus every track is summed into: show its effects")
            .clicked()
        {
            studio.select_master();
        }
        ui.spacing_mut().slider_width = (inner.width() - 140.0).max(40.0);
        if let Some(v) = mixer_slider(ui, volume, -60.0..=12.0, 1, " dB") {
            studio.change(|song| song.master.volume_db = v);
        }
    });
}

/// A row header's background, lighter when selected, with a strip of `color` along its left.
fn paint_header(painter: &egui::Painter, rect: Rect, selected: bool, color: Color32) {
    let fill = Color32::from_gray(if selected { 44 } else { 30 });
    painter.rect_filled(rect.shrink(1.0), CornerRadius::same(2), fill);
    let strip = Rect::from_min_size(
        rect.min + Vec2::new(1.0, 1.0),
        Vec2::new(4.0, rect.height() - 2.0),
    );
    painter.rect_filled(strip, CornerRadius::ZERO, color);
}

fn corner_ui(ui: &mut egui::Ui, studio: &mut Studio, rect: Rect) {
    ui.scope_builder(
        UiBuilder::new().max_rect(rect.shrink2(Vec2::new(4.0, 2.0))),
        |ui| {
            ui.horizontal_centered(|ui| {
                ui.label("Snap");
                let snap = &mut studio.views.arrangement.snap;
                egui::ComboBox::from_id_salt("arrangement-snap")
                    .selected_text(snap.label())
                    .width(56.0)
                    .show_ui(ui, |ui| {
                        for option in [Snap::Bar, Snap::Beat, Snap::Sixteenth, Snap::Off] {
                            ui.selectable_value(snap, option, option.label());
                        }
                    });
                if ui
                    .small_button("Fit")
                    .on_hover_text("Show the whole song: every bar, and every track that fits")
                    .clicked()
                {
                    studio.views.arrangement.fit_pending = true;
                }
                let follow = toggle(ui, &mut studio.views.follow, "Follow")
                    .on_hover_text("Keep the playhead in view while playing");
                if follow.clicked() && studio.views.follow {
                    studio.views.arrangement.catch_up();
                    studio.views.roll.catch_up();
                }
            });
        },
    );
}

/// Fits every bar of the song (at least four) into the lanes, scrolls to the first track and
/// asks for a panel tall enough for every track; the app grows the panel as far as it allows.
fn fit_song(studio: &mut Studio, rect: Rect, lanes: Rect) {
    let song = studio.song();
    let length = song.length().max(song.timing().ticks_per_bar() * 4);
    // The "+ Add track" row counts as a lane.
    let tracks_height = (song.tracks.len() as f32 + 1.0) * LANE_HEIGHT;
    let state = &mut studio.views.arrangement;
    state
        .timeline
        .fit(length as f64 * 1.03, lanes.width().max(200.0));
    state.scroll_y = 0.0;
    let wanted = rect.height() - lanes.height() + tracks_height;
    if wanted > rect.height() + 1.0 {
        state.height_request = Some(wanted);
    }
}

/// The track lane at `pos`: its index and track, and whether `pos` is on its automation strip.
fn lane_at(song: &Song, lanes: Rect, scroll_y: f32, pos: Pos2) -> Option<(usize, TrackId, bool)> {
    let row = ((pos.y - lanes.top() + scroll_y) / LANE_HEIGHT).floor();
    let index = (row >= 0.0 && (row as usize) < song.tracks.len()).then_some(row as usize)?;
    let on_strip = pos.y >= strip_range(lane_rect(lanes, scroll_y, index)).min - 1.0;
    Some((index, song.tracks[index].id, on_strip))
}

impl ArrangementState {
    pub fn cancel_drag(&mut self) {
        self.drag = None;
        self.cycle = None;
    }

    /// Goes to the playhead on the next frame that follows it, wherever the view is now.
    pub fn catch_up(&mut self) {
        self.followed = self.timeline.scroll;
    }

    /// Keeps the playhead in view as it moves to `now`.
    fn follow(&mut self, now: f64) {
        self.timeline.follow(self.followed, now, self.lanes.width());
    }

    /// The screen position of the master row's name, last frame.
    pub fn master_pos(&self) -> Pos2 {
        pos2(
            self.lanes.left() - HEADER_WIDTH + 30.0,
            self.lanes.bottom() + MASTER_HEIGHT / 2.0 - 6.0,
        )
    }

    /// The screen position of `tick` in the middle of track `index`'s lane, last frame.
    pub fn lane_pos(&self, index: usize, tick: f64) -> Pos2 {
        let lane = lane_rect(self.lanes, self.scroll_y, index);
        pos2(self.timeline.x(self.lanes.left(), tick), lane.center().y)
    }

    /// The screen position of `tick` in the loop strip along the ruler's top, last frame.
    pub fn loop_pos(&self, tick: f64) -> Pos2 {
        let top = self.lanes.top() - tempo_strip::HEIGHT - RULER_HEIGHT;
        pos2(
            self.timeline.x(self.lanes.left(), tick),
            top + LOOP_STRIP / 2.0,
        )
    }

    /// The screen position of `tick` in the tempo strip, last frame.
    pub fn tempo_pos(&self, tick: f64) -> Pos2 {
        self.tempo.pos(&self.timeline, tick)
    }
}

fn lane_rect(lanes: Rect, scroll_y: f32, index: usize) -> Rect {
    let top = lanes.top() - scroll_y + index as f32 * LANE_HEIGHT;
    Rect::from_min_size(
        pos2(lanes.left(), top),
        Vec2::new(lanes.width(), LANE_HEIGHT),
    )
}

fn lanes_ui(ui: &mut egui::Ui, studio: &mut Studio, lanes: Rect) {
    let response = ui.interact(lanes, Id::new("arrangement-lanes"), Sense::click_and_drag());
    let painter = ui.painter_at(lanes);
    let timing = studio.song().timing();
    let playhead = studio.engine.playhead();
    let following = playhead.playing
        && studio.playback.mode == PlayMode::Song
        && studio.views.follow
        && !ui.input(|i| i.pointer.any_down());
    let state = &mut studio.views.arrangement;
    if following {
        state.follow(playhead.tick);
    }
    state.followed = playhead.tick;
    let dy = timeline_scroll(ui, &response, &mut state.timeline, lanes.left());
    state.scroll_y -= dy;
    let timeline = state.timeline;
    let scroll_y = state.scroll_y;
    let step = state.snap.step(&timing);

    painter.rect_filled(lanes, CornerRadius::ZERO, colors::LANE);
    let song = studio.session.song();
    for (index, track) in song.tracks.iter().enumerate() {
        let lane = lane_rect(lanes, scroll_y, index);
        let fill = if Some(track.id) == studio.sel.track {
            Color32::from_gray(38)
        } else if index % 2 == 1 {
            colors::LANE_ALT
        } else {
            colors::LANE
        };
        painter.rect_filled(lane, CornerRadius::ZERO, fill);
    }
    let beat = timing.ticks_per_bar().min(timing.ticks_per_beat as Tick);
    super::draw_grid(&painter, lanes, &timeline, &timing, beat);
    for index in 0..song.tracks.len() {
        let y = lane_rect(lanes, scroll_y, index).bottom();
        painter.hline(lanes.x_range(), y, Stroke::new(1.0, Color32::from_gray(20)));
    }
    if let Some(region) = song.loop_region {
        let x0 = timeline.x(lanes.left(), region.start as f64);
        let x1 = timeline.x(lanes.left(), region.end as f64);
        let (shade, edge) = if studio.loop_enabled {
            (18, 0.5)
        } else {
            (8, 0.2)
        };
        painter.rect_filled(
            Rect::from_x_y_ranges(x0..=x1, lanes.y_range()),
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(0x4f, 0x9d, 0x69, shade),
        );
        for x in [x0, x1] {
            painter.vline(
                x,
                lanes.y_range(),
                Stroke::new(1.0, colors::LOOP.gamma_multiply(edge)),
            );
        }
    }

    // Lanes with an automation strip keep their note clips above it.
    let strip_tracks: HashSet<TrackId> = song
        .arrangement
        .iter()
        .filter(|clip| clips::is_automation_only(song, clip))
        .map(|clip| clip.track)
        .collect();
    // The selected clip is drawn last, over any it overlaps, as presses take it first.
    let on_top = studio
        .sel
        .clip
        .filter(|&index| index < song.arrangement.len());
    let order = (0..song.arrangement.len())
        .filter(|&index| Some(index) != on_top)
        .chain(on_top);
    for index in order {
        let clip = &song.arrangement[index];
        let Some(track_index) = song.track_index(clip.track) else {
            continue;
        };
        let Some(pattern) = song.tracks[track_index].pattern(clip.pattern) else {
            continue;
        };
        let lane = lane_rect(lanes, scroll_y, track_index);
        let x0 = timeline.x(lanes.left(), clip.start as f64);
        let length = pattern.length * clip.repeats as Tick;
        let x1 = timeline.x(lanes.left(), (clip.start + length) as f64);
        let color = colors::track(track_index);
        let selected = studio.sel.clip == Some(index);
        if clips::is_automation_only(song, clip) {
            let rect = Rect::from_x_y_ranges(x0..=x1.max(x0 + 2.0), strip_range(lane));
            if rect.intersects(lanes) {
                draw_strip(
                    &painter, rect, clip, pattern, &timeline, lanes, color, selected,
                );
            }
            continue;
        }
        let mut body = lane.shrink2(Vec2::new(0.0, 4.0));
        if strip_tracks.contains(&clip.track) {
            body.max.y = strip_range(lane).min - 2.0;
        }
        let rect = Rect::from_x_y_ranges(x0..=x1.max(x0 + 2.0), body.y_range());
        if !rect.intersects(lanes) {
            continue;
        }
        painter.rect_filled(rect, CornerRadius::same(3), color.gamma_multiply(0.35));
        // A miniature of the notes in each repetition.
        let keys = pattern.notes.iter().map(|n| n.key);
        if let (Some(low), Some(high)) = (keys.clone().min(), keys.max()) {
            let span = (high - low).max(1) as f32;
            let body = rect
                .shrink2(Vec2::new(1.0, 12.0))
                .translate(Vec2::new(0.0, 5.0));
            for repeat in 0..clip.repeats {
                let base = clip.start + repeat as Tick * pattern.length;
                for note in &pattern.notes {
                    let nx0 = timeline.x(lanes.left(), (base + note.start) as f64);
                    let nx1 = timeline.x(
                        lanes.left(),
                        (base + (note.start + note.length).min(pattern.length)) as f64,
                    );
                    let y = body.bottom() - (note.key - low) as f32 / span * body.height();
                    painter.hline(nx0..=nx1.max(nx0 + 1.0), y, Stroke::new(2.0, color));
                }
            }
        }
        for repeat in 1..clip.repeats {
            let x = timeline.x(
                lanes.left(),
                (clip.start + repeat as Tick * pattern.length) as f64,
            );
            painter.vline(
                x,
                rect.top() + 2.0..=rect.bottom() - 2.0,
                Stroke::new(1.0, color.gamma_multiply(0.7)),
            );
        }
        outline(
            &painter,
            rect,
            3,
            if selected { colors::SELECTED } else { color },
        );
        let label = if clip.repeats > 1 {
            format!("{} x{}", pattern.name, clip.repeats)
        } else {
            pattern.name.clone()
        };
        painter.with_clip_rect(rect.intersect(lanes)).text(
            rect.left_top() + Vec2::new(4.0, 1.0),
            Align2::LEFT_TOP,
            label,
            FontId::proportional(11.0),
            Color32::from_gray(230),
        );
    }

    if song.arrangement.is_empty() {
        let hint = if song.tracks.is_empty() {
            "+ Add track, at the left, starts a song"
        } else {
            "Double-click a track's lane to make a pattern there"
        };
        super::empty_hint(&painter, lanes, hint);
    }

    // The cursor: a flag and a short line inside its lane.
    if let Some((track, tick)) = studio.views.arrangement.cursor
        && let Some(index) = song.track_index(track)
    {
        let lane = lane_rect(lanes, scroll_y, index);
        let x = timeline.x(lanes.left(), tick as f64);
        let (top, bottom) = (lane.top() + 3.0, lane.bottom() - 3.0);
        painter.vline(x, top..=bottom, Stroke::new(2.0, colors::ACCENT));
        painter.add(egui::Shape::convex_polygon(
            vec![pos2(x, top), pos2(x + 7.0, top), pos2(x, top + 7.0)],
            colors::ACCENT,
            Stroke::NONE,
        ));
    }

    if studio.playback.mode == PlayMode::Song {
        let x = timeline.x(lanes.left(), studio.engine.playhead().tick);
        painter.vline(x, lanes.y_range(), Stroke::new(1.5, colors::PLAYHEAD));
    }

    if let Some(name) = hovered_strip(song, &response, lanes, &timeline, scroll_y) {
        response.clone().on_hover_text_at_pointer(format!(
            "{name}: automation only. Click to open it, drag to move it"
        ));
    }
    let open_menu = lane_input(ui, studio, &response, lanes, step);
    lane_menu(studio, &response, open_menu);
}

#[derive(Clone, Copy)]
enum LaneAction {
    New,
    Propose,
    Place(song::PatternId),
    Paste,
}

/// The menu a right-click on empty lane space opens, for the snapped spot it was opened at:
/// a new pattern there, one proposed by Claude, any of the track's patterns (its current one
/// first), or the copied clip's pattern.
fn lane_menu(studio: &mut Studio, response: &egui::Response, open: bool) {
    let Some((track, tick)) = studio.views.arrangement.menu_at else {
        return;
    };
    let Some(t) = studio.song().track(track) else {
        return;
    };
    let current = studio.pattern_of(track);
    let mut patterns: Vec<(song::PatternId, String)> =
        t.patterns.iter().map(|p| (p.id, p.name.clone())).collect();
    if let Some(index) = patterns.iter().position(|(id, _)| Some(*id) == current) {
        let first = patterns.remove(index);
        patterns.insert(0, first);
    }
    let copied = studio.clipboard.as_ref().map(|c| c.pattern.name.clone());
    let mut action = None;
    egui::Popup::menu(response)
        .open_memory(open.then_some(egui::SetOpenCommand::Bool(true)))
        .at_pointer_fixed()
        .show(|ui| {
            if ui.button("New pattern here").clicked() {
                action = Some(LaneAction::New);
            }
            if ui
                .button("Propose pattern here...")
                .on_hover_text(
                    "Ask Claude for a new pattern with a clip here; it can be told what the \
                     other tracks play over these bars",
                )
                .clicked()
            {
                action = Some(LaneAction::Propose);
            }
            ui.menu_button("Place pattern", |ui| {
                for (id, name) in &patterns {
                    if ui.button(name).clicked() {
                        action = Some(LaneAction::Place(*id));
                    }
                }
            });
            if let Some(name) = &copied
                && ui.button(format!("Paste {name} here")).clicked()
            {
                action = Some(LaneAction::Paste);
            }
        });
    match action {
        Some(LaneAction::New) => {
            studio.new_pattern_clip(track, tick);
        }
        Some(LaneAction::Propose) => studio.open_propose(track, Some(tick)),
        Some(LaneAction::Place(pattern)) => {
            studio.place_pattern(track, pattern, tick);
        }
        Some(LaneAction::Paste) => {
            studio.views.arrangement.cursor = Some((track, tick));
            studio.paste_clip();
        }
        None => {}
    }
}

/// The pattern name of the automation strip under the pointer.
fn hovered_strip(
    song: &Song,
    response: &egui::Response,
    lanes: Rect,
    timeline: &Timeline,
    scroll_y: f32,
) -> Option<String> {
    let pos = response.hover_pos()?;
    let (_, track, on_strip) = lane_at(song, lanes, scroll_y, pos)?;
    if !on_strip {
        return None;
    }
    let tick = timeline.tick(lanes.left(), pos.x);
    let clip = song.arrangement[clips::clip_at(song, track, tick, true)?];
    if !clips::is_automation_only(song, &clip) {
        return None;
    }
    Some(song.clip_pattern(&clip)?.name.clone())
}

/// The automation strip along the bottom of `lane`.
fn strip_range(lane: Rect) -> egui::Rangef {
    egui::Rangef::new(lane.bottom() - STRIP - 2.0, lane.bottom() - 2.0)
}

/// A clip that only automates: a strip with a tick at each automation point.
#[allow(clippy::too_many_arguments)]
fn draw_strip(
    painter: &egui::Painter,
    rect: Rect,
    clip: &song::Clip,
    pattern: &song::Pattern,
    timeline: &Timeline,
    lanes: Rect,
    color: Color32,
    selected: bool,
) {
    painter.rect_filled(rect, CornerRadius::same(2), color.gamma_multiply(0.3));
    let (from, to) = (lanes.left() - 1.0, lanes.right() + 1.0);
    let visible = timeline.tick(lanes.left(), from)..=timeline.tick(lanes.left(), to);
    for repeat in 0..clip.repeats {
        let base = clip.start + repeat as Tick * pattern.length;
        if (base + pattern.length) as f64 <= *visible.start() || base as f64 > *visible.end() {
            continue;
        }
        let points = pattern.automation.iter().flat_map(|lane| &lane.points);
        for point in points.filter(|p| p.tick < pattern.length) {
            let x = timeline.x(lanes.left(), (base + point.tick) as f64);
            if x > from && x < to {
                painter.vline(
                    x,
                    rect.y_range(),
                    Stroke::new(1.0, color.gamma_multiply(0.8)),
                );
            }
        }
    }
    outline(
        painter,
        rect,
        2,
        if selected { colors::SELECTED } else { color },
    );
}

/// Clicks, drags and double-clicks in the lanes. Returns whether a right-click on empty space
/// asks for the lane menu.
fn lane_input(
    ui: &egui::Ui,
    studio: &mut Studio,
    response: &egui::Response,
    lanes: Rect,
    step: Tick,
) -> bool {
    let (pressed, secondary, down, pointer, alt, double) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.secondary_pressed(),
            i.pointer.primary_down(),
            i.pointer.interact_pos(),
            i.modifiers.alt,
            i.pointer
                .button_double_clicked(egui::PointerButton::Primary),
        )
    });
    let Some(pointer) = pointer else {
        return false;
    };
    let step = if alt { 1 } else { step };
    let timeline = studio.views.arrangement.timeline;
    let scroll_y = studio.views.arrangement.scroll_y;
    let tick = timeline.tick(lanes.left(), pointer.x);
    let lane = lane_at(studio.song(), lanes, scroll_y, pointer);
    // The track whose lane has empty space under the pointer.
    let empty = |song: &Song| {
        let (_, track, on_strip) = lane?;
        clips::clip_at(song, track, tick, on_strip)
            .is_none()
            .then_some(track)
    };

    // A right-click on empty space opens the lane menu there (on release, so the click does
    // not close it again); the cursor goes there too.
    if response.secondary_clicked()
        && !std::mem::take(&mut studio.views.arrangement.removed_clip)
        && let Some(track) = empty(studio.song())
    {
        let at = (track, grid::floor(tick, step));
        studio.select_track(track);
        studio.sel.clip = None;
        studio.views.arrangement.cursor = Some(at);
        studio.views.arrangement.menu_at = Some(at);
        return true;
    }

    // A double-click on empty space makes a new pattern there, as one undo step.
    if response.hovered()
        && double
        && let Some(track) = empty(studio.song())
    {
        studio.new_pattern_clip(track, grid::floor(tick, step));
        return false;
    }

    // The right edge sets the repeats, on a clip wide enough to have a middle too.
    let on_edge = |song: &Song, index: usize| {
        let clip = song.arrangement[index];
        let end = clip.start + song.clip_length(&clip).unwrap_or(0);
        let start_x = timeline.x(lanes.left(), clip.start as f64);
        let end_x = timeline.x(lanes.left(), end as f64);
        pointer.x > end_x - EDGE && end_x - start_x > 2.0 * EDGE
    };
    let resizing = match studio.views.arrangement.drag {
        Some(Drag::Repeats { .. }) => true,
        None if response.hovered() => lane
            .and_then(|(_, track, on_strip)| {
                clips::pressed_clip(studio.song(), track, tick, on_strip, studio.sel.clip)
            })
            .is_some_and(|index| on_edge(studio.song(), index)),
        _ => false,
    };
    if resizing {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    if response.hovered() && (pressed || secondary) && !super::menu_open(ui.ctx()) {
        studio.views.focus = Focus::Arrangement;
        let Some((_, track, on_strip)) = lane else {
            return false;
        };
        let selected = studio.sel.clip;
        let hit = clips::pressed_clip(studio.song(), track, tick, on_strip, selected);
        if secondary {
            studio.views.arrangement.removed_clip = hit.is_some();
            if let Some(index) = hit {
                studio.remove_clip(index);
            }
            return false;
        }
        match hit {
            Some(index) => {
                let clip = studio.song().arrangement[index];
                studio.views.arrangement.cycle =
                    (selected == Some(index)).then_some((index, clip.start));
                studio.select_track(track);
                studio.select_pattern(track, clip.pattern);
                studio.sel.clip = Some(index);
                studio.views.arrangement.cursor = None;
                studio.views.arrangement.drag = Some(if on_edge(studio.song(), index) {
                    let end = clip.start + studio.song().clip_length(&clip).unwrap_or(0);
                    Drag::Repeats {
                        index,
                        grab: tick - end as f64,
                    }
                } else {
                    Drag::Clip {
                        index,
                        grab: tick - clip.start as f64,
                        press_x: pointer.x,
                        moved: false,
                    }
                });
            }
            None => {
                // The cursor, where Ctrl+V pastes.
                studio.select_track(track);
                studio.sel.clip = None;
                studio.views.arrangement.cursor = Some((track, grid::floor(tick, step)));
            }
        }
    }

    // Another click on the selected clip, where clips overlap, selects the one beneath it.
    if response.clicked()
        && let Some((index, start)) = studio.views.arrangement.cycle.take()
        && studio
            .song()
            .arrangement
            .get(index)
            .is_some_and(|c| c.start == start)
        && let Some((_, track, on_strip)) = lane
        && let Some(next) = clips::next_clip_at(studio.song(), track, tick, on_strip, index)
    {
        let pattern = studio.song().arrangement[next].pattern;
        studio.select_pattern(track, pattern);
        studio.sel.clip = Some(next);
    }

    if !down {
        studio.views.arrangement.cycle = None;
        // The ruler ends its own drags, after this.
        if matches!(
            studio.views.arrangement.drag,
            Some(Drag::Clip { .. } | Drag::Repeats { .. })
        ) {
            studio.views.arrangement.drag = None;
        }
        return false;
    }
    match studio.views.arrangement.drag {
        // A click leaves a clip that is off the grid where it is.
        Some(Drag::Clip {
            index,
            grab,
            press_x,
            moved,
        }) if moved || (pointer.x - press_x).abs() >= DRAG_START => {
            studio.views.arrangement.drag = Some(Drag::Clip {
                index,
                grab,
                press_x,
                moved: true,
            });
            let start = grid::round(tick - grab, step);
            if studio
                .song()
                .arrangement
                .get(index)
                .is_some_and(|c| c.start != start)
            {
                studio.change(|song| clips::move_clip(song, index, start));
            }
        }
        Some(Drag::Repeats { index, grab }) => {
            let Some(clip) = studio.song().arrangement.get(index).copied() else {
                return false;
            };
            let Some(length) = studio.song().clip_pattern(&clip).map(|p| p.length) else {
                return false;
            };
            let repeats = ((tick - grab - clip.start as f64) / length as f64)
                .round()
                .max(1.0) as u32;
            if repeats != clip.repeats {
                studio.change(|song| clips::set_repeats(song, index, repeats));
            }
        }
        _ => {}
    }
    false
}

fn ruler_ui(ui: &mut egui::Ui, studio: &mut Studio, ruler: Rect) {
    let response = ui.interact(ruler, Id::new("arrangement-ruler"), Sense::click_and_drag());
    let painter = ui.painter_at(ruler);
    let timing = studio.song().timing();
    timeline_scroll(
        ui,
        &response,
        &mut studio.views.arrangement.timeline,
        ruler.left(),
    );
    let timeline = studio.views.arrangement.timeline;
    painter.rect_filled(ruler, CornerRadius::ZERO, Color32::from_gray(24));
    let loop_strip = Rect::from_min_max(ruler.min, pos2(ruler.right(), ruler.top() + LOOP_STRIP));
    painter.rect_filled(loop_strip, CornerRadius::ZERO, Color32::from_gray(30));

    let bar = timing.ticks_per_bar();
    let bar_px = bar as f32 * timeline.px_per_tick;
    let every = [1u64, 2, 4, 8, 16, 32, 64]
        .into_iter()
        .find(|n| *n as f32 * bar_px >= 32.0)
        .unwrap_or(128);
    let (from, to) = timeline.visible(ruler.width());
    let mut index = (from / bar as f64).floor() as u64;
    while (index * bar) as f64 <= to {
        let x = timeline.x(ruler.left(), (index * bar) as f64);
        if index.is_multiple_of(every) {
            painter.vline(
                x,
                loop_strip.bottom()..=ruler.bottom(),
                Stroke::new(1.0, colors::GRID_BAR),
            );
            painter.text(
                pos2(x + 3.0, ruler.bottom() - 2.0),
                Align2::LEFT_BOTTOM,
                (index + 1).to_string(),
                FontId::monospace(11.0),
                Color32::from_gray(190),
            );
        }
        index += 1;
    }
    // Without a region, grey markers stand where dragging one makes it.
    let region = clips::loop_or_default(studio.song());
    let has_region = studio.song().loop_region.is_some();
    let x0 = timeline.x(ruler.left(), region.start as f64);
    let x1 = timeline.x(ruler.left(), region.end as f64);
    let color = match (has_region, studio.loop_enabled) {
        (true, true) => colors::LOOP,
        (true, false) => colors::LOOP.gamma_multiply(0.45),
        (false, _) => Color32::from_gray(110),
    };
    if has_region {
        painter.rect_filled(
            Rect::from_x_y_ranges(x0..=x1, loop_strip.y_range().shrink(2.0)),
            CornerRadius::ZERO,
            color.gamma_multiply(0.6),
        );
    }
    draw_loop_marker(&painter, loop_strip, x0, LoopEdge::Start, color);
    draw_loop_marker(&painter, loop_strip, x1, LoopEdge::End, color);
    if studio.playback.mode == PlayMode::Song {
        let x = timeline.x(ruler.left(), studio.engine.playhead().tick);
        let tip = [
            pos2(x - 5.0, ruler.top() + LOOP_STRIP),
            pos2(x + 5.0, ruler.top() + LOOP_STRIP),
            pos2(x, ruler.bottom()),
        ];
        painter.add(egui::Shape::convex_polygon(
            tip.to_vec(),
            colors::PLAYHEAD,
            Stroke::NONE,
        ));
    }

    let (pressed, down, pointer) = primary_pointer(ui);
    let alt = ui.input(|i| i.modifiers.alt);
    let Some(pointer) = pointer else { return };
    let tick = timeline.tick(ruler.left(), pointer.x);
    // The loop is usually set around what the piano roll shows, so it snaps like the roll.
    let step = if alt {
        1
    } else {
        studio.views.roll.snap.step(&timing)
    };
    let in_strip = pointer.y < loop_strip.bottom();
    let hovered_grip = loop_grip(pointer.x, x0, x1).filter(|_| in_strip);
    if response.hovered() && pressed {
        studio.views.arrangement.drag = Some(if in_strip {
            Drag::Loop {
                grip: hovered_grip,
                grab: match hovered_grip {
                    Some(LoopGrip::Edge(LoopEdge::End)) => tick - region.end as f64,
                    Some(_) => tick - region.start as f64,
                    None => 0.0,
                },
                press_x: pointer.x,
                moved: false,
            }
        } else {
            Drag::Seek { last: u64::MAX }
        });
    }
    let drag = studio.views.arrangement.drag;
    let held_grip = match drag {
        Some(Drag::Loop { grip, .. }) if down => grip,
        _ => None,
    };
    match held_grip.or(hovered_grip.filter(|_| response.hovered())) {
        Some(LoopGrip::Edge(_)) => ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal),
        Some(LoopGrip::Region) if held_grip.is_some() => {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing)
        }
        Some(LoopGrip::Region) => ui.ctx().set_cursor_icon(CursorIcon::Grab),
        None => {}
    }
    match drag {
        Some(Drag::Seek { last }) if down => {
            let target = grid::floor(tick, timing.ticks_per_beat as Tick);
            if target != last {
                if studio.playback.mode == PlayMode::Pattern {
                    studio.set_mode(PlayMode::Song);
                }
                studio.seek(target);
                studio.views.arrangement.drag = Some(Drag::Seek { last: target });
            }
        }
        // Held over, the next press anywhere (as in the piano roll) would seek too.
        Some(Drag::Seek { .. }) => studio.views.arrangement.drag = None,
        Some(Drag::Loop {
            grip,
            grab,
            press_x,
            moved,
        }) => {
            if !down {
                if !moved {
                    let enabled = !studio.loop_enabled;
                    studio.set_loop_enabled(enabled);
                }
                studio.views.arrangement.drag = None;
            } else if moved || (pointer.x - press_x).abs() >= DRAG_START {
                let target = grid::round(tick - grab, step);
                match grip {
                    Some(LoopGrip::Edge(edge)) => {
                        studio.change(|song| clips::move_loop_edge(song, edge, target, step));
                    }
                    Some(LoopGrip::Region) => {
                        studio.change(|song| clips::move_loop(song, target));
                    }
                    None => {}
                }
                studio.views.arrangement.drag = Some(Drag::Loop {
                    grip,
                    grab,
                    press_x,
                    moved: true,
                });
            }
        }
        _ => {}
    }
    response.on_hover_text_at_pointer(if in_strip {
        "Drag a loop marker to move that end, or the bar between them to move the loop \
         (snapped; Alt for no snapping). Click to toggle looping"
    } else {
        "Click to seek"
    });
}

/// The loop marker or region under `x`, given the markers at `x0` and `x1`; the nearer marker
/// wins when both are in reach.
fn loop_grip(x: f32, x0: f32, x1: f32) -> Option<LoopGrip> {
    let (d0, d1) = ((x - x0).abs(), (x - x1).abs());
    if d0.min(d1) <= LOOP_GRAB {
        Some(LoopGrip::Edge(if d0 < d1 || (d0 == d1 && x < x0) {
            LoopEdge::Start
        } else {
            LoopEdge::End
        }))
    } else {
        (x > x0 && x < x1).then_some(LoopGrip::Region)
    }
}

/// A loop marker: a line across the strip with a flag pointing into the region.
fn draw_loop_marker(painter: &egui::Painter, strip: Rect, x: f32, edge: LoopEdge, color: Color32) {
    painter.vline(x, strip.y_range(), Stroke::new(2.0, color));
    let (top, tip) = (strip.top(), strip.bottom());
    // Clockwise, as egui's anti-aliasing expects.
    let flag = match edge {
        LoopEdge::Start => vec![pos2(x, top), pos2(x + 9.0, top), pos2(x, tip)],
        LoopEdge::End => vec![pos2(x - 9.0, top), pos2(x, top), pos2(x, tip)],
    };
    painter.add(egui::Shape::convex_polygon(flag, color, Stroke::NONE));
}

fn headers_ui(ui: &mut egui::Ui, studio: &mut Studio, headers: Rect) {
    let scroll_y = studio.views.arrangement.scroll_y;
    let painter = ui.painter_at(headers);
    painter.rect_filled(headers, CornerRadius::ZERO, Color32::from_gray(22));
    let tracks: Vec<(TrackId, String, bool, bool, f32)> = studio
        .song()
        .tracks
        .iter()
        .map(|t| (t.id, t.name.clone(), t.mute, t.solo, t.volume_db))
        .collect();
    for (index, (id, name, mute, solo, volume)) in tracks.into_iter().enumerate() {
        let rect = lane_rect(headers, scroll_y, index);
        if !rect.intersects(headers) {
            continue;
        }
        let selected = studio.sel.track == Some(id) && !studio.sel.master;
        let background = ui.interact(
            rect.intersect(headers),
            Id::new(("track-header", id)),
            Sense::click(),
        );
        if background.clicked() {
            studio.select_track(id);
        }
        paint_header(&painter, rect, selected, colors::track(index));
        let level = studio.meters.tracks.get(&id).copied().unwrap_or_default();
        draw_meter(
            &painter,
            Rect::from_min_max(
                pos2(rect.left() + 8.0, rect.bottom() - 6.0),
                pos2(rect.right() - 6.0, rect.bottom() - 2.0),
            ),
            &level,
        );
        let inner = Rect::from_min_max(
            rect.min + Vec2::new(9.0, 3.0),
            rect.max - Vec2::new(6.0, 8.0),
        );
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(("header", id)));
        child.set_clip_rect(headers);
        child.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
        child.horizontal(|ui| {
            let text = egui::RichText::new(&name).strong();
            if ui
                .add(egui::Label::new(text).truncate().sense(Sense::click()))
                .clicked()
            {
                studio.select_track(id);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut s = solo;
                if toggle_lit(ui, &mut s, "S", colors::SOLO)
                    .on_hover_text("Solo")
                    .changed()
                {
                    studio.edit(|song| song.track_mut(id).map(|t| t.solo = s));
                }
                let mut m = mute;
                if toggle_lit(ui, &mut m, "M", colors::MUTE)
                    .on_hover_text("Mute")
                    .changed()
                {
                    studio.edit(|song| song.track_mut(id).map(|t| t.mute = m));
                }
            });
        });
        child.horizontal(|ui| {
            ui.spacing_mut().slider_width = inner.width() - 70.0;
            if let Some(v) = mixer_slider(ui, volume, -60.0..=12.0, 1, " dB") {
                studio.change(|song| song.track_mut(id).map(|t| t.volume_db = v));
            }
        });
    }
    let count = studio.song().tracks.len();
    let add = Rect::from_min_size(
        pos2(
            headers.left() + 8.0,
            headers.top() - scroll_y + count as f32 * LANE_HEIGHT + 8.0,
        ),
        Vec2::new(headers.width() - 16.0, 24.0),
    );
    if add.intersects(headers) {
        let mut child = ui.new_child(UiBuilder::new().max_rect(add).id_salt("add-track"));
        child.set_clip_rect(headers);
        child.menu_button("+ Add track", |ui| {
            super::transport::add_track_menu(ui, studio)
        });
    }
}
