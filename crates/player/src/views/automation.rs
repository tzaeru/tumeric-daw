//! Automation lanes under the piano roll: note lanes (velocity and timing) and parameter values
//! over the pattern, drawn as step or linear segments between points.
//!
//! Click to add a point and drag to move it; right-click a point to remove it; double-click
//! (or Ctrl+click) a point to switch its segment between step and linear.

use super::piano_roll::GUTTER;
use super::{Focus, colors, shade_after, timeline_scroll};
use crate::edit::automation::{self, LaneKey};
use crate::grid;
use crate::studio::Studio;
use eframe::egui::{
    self, Color32, CornerRadius, Id, Pos2, Rect, Sense, Stroke, UiBuilder, Vec2, pos2,
};
use host::ParamInfo;
use song::{Curve, Lane, NoteTarget, ParamTarget};

const LANE: f32 = 64.0;
const ADD_ROW: f32 = 28.0;
const POINT: f32 = 4.0;

#[derive(Default)]
pub struct AutomationState {
    /// Curve of newly added points.
    pub new_curve: Curve,
    pub scroll_y: f32,
    drag: Option<(LaneKey, usize)>,
}

impl AutomationState {
    pub fn cancel_drag(&mut self) {
        self.drag = None;
    }
}

/// Height the lanes want, at most `max` (but always room for the add row).
pub fn height(studio: &Studio, max: f32) -> f32 {
    let lanes = studio
        .pattern()
        .map_or(0, |p| p.automation.len() + p.note_lanes.len()) as f32;
    (lanes * LANE + ADD_ROW).min(max.max(ADD_ROW + LANE.min(lanes * LANE)))
}

/// What a lane's values are: its name, range and whether they come in whole steps.
struct Described {
    name: String,
    min: f64,
    max: f64,
    stepped: bool,
    /// The value that changes nothing, for note lanes.
    neutral: Option<f64>,
}

/// A note lane's value as the header shows it: "120 %" or "-12.5 ms".
pub fn note_value_text(target: NoteTarget, value: f64) -> String {
    match target {
        NoteTarget::Velocity => format!("{:.0} %", value * 100.0),
        NoteTarget::Timing => format!("{value:+.1} ms"),
    }
}

/// A lane as the plugin describes its parameter, or as a note lane.
fn describe(studio: &Studio, key: LaneKey) -> Described {
    let target = match key {
        LaneKey::Note(target) => {
            let range = target.range();
            return Described {
                name: target.name().to_owned(),
                min: *range.start(),
                max: *range.end(),
                stepped: false,
                neutral: Some(target.neutral()),
            };
        }
        LaneKey::Param(target) => target,
    };
    let plugin_name = studio
        .song()
        .slot(target.slot)
        .map(|(_, s)| studio.slot_name(s))
        .unwrap_or_else(|| format!("slot {}", target.slot));
    let info: Option<ParamInfo> = studio
        .engine
        .plugin(target.slot)
        .and_then(|p| p.param(target.param_id))
        .cloned();
    let name = info
        .as_ref()
        .map_or_else(|| format!("param {}", target.param_id), |i| i.name.clone());
    let (min, max, stepped) = info
        .as_ref()
        .map_or((0.0, 1.0, false), |i| (i.min, i.max, i.stepped));
    Described {
        name: format!("{plugin_name}: {name}"),
        min,
        max,
        stepped,
        neutral: None,
    }
}

/// A value of the lane `key` as its header shows it.
fn value_text(studio: &mut Studio, key: LaneKey, value: f64) -> String {
    match key {
        LaneKey::Note(target) => note_value_text(target, value),
        LaneKey::Param(target) => studio.param_text(target.slot, target.param_id, value),
    }
}

pub fn show(ui: &mut egui::Ui, studio: &mut Studio, rect: Rect) {
    let Some(pattern) = studio.pattern().cloned() else {
        return;
    };
    let Some((track, _)) = studio.selected_pattern() else {
        return;
    };
    let lanes_area = Rect::from_min_max(rect.min, pos2(rect.right(), rect.bottom() - ADD_ROW));
    let lanes: Vec<Lane<LaneKey>> = automation::lanes(&pattern)
        .into_iter()
        .map(|(key, points)| Lane {
            target: key,
            points: points.to_vec(),
        })
        .collect();
    let content = lanes.len() as f32 * LANE;
    let state = &mut studio.views.automation;
    state.scroll_y = state
        .scroll_y
        .clamp(0.0, (content - lanes_area.height()).max(0.0));
    let scroll_y = state.scroll_y;

    for (index, lane) in lanes.iter().enumerate() {
        let top = lanes_area.top() - scroll_y + index as f32 * LANE;
        let lane_rect = Rect::from_min_size(pos2(rect.left(), top), Vec2::new(rect.width(), LANE));
        if !lane_rect.intersects(lanes_area) {
            continue;
        }
        let header = Rect::from_min_max(
            lane_rect.min,
            pos2(rect.left() + GUTTER, lane_rect.bottom()),
        );
        let body = Rect::from_min_max(pos2(header.right(), lane_rect.top()), lane_rect.max);
        lane_ui(ui, studio, lane, &pattern, track, header, body, lanes_area);
    }
    add_row(
        ui,
        studio,
        track,
        Rect::from_min_max(pos2(rect.left(), lanes_area.bottom()), rect.max),
    );
}

#[allow(clippy::too_many_arguments)]
fn lane_ui(
    ui: &mut egui::Ui,
    studio: &mut Studio,
    lane: &Lane<LaneKey>,
    pattern: &song::Pattern,
    track: song::TrackId,
    header: Rect,
    body: Rect,
    clip: Rect,
) {
    let key = lane.target;
    let Described {
        name,
        min,
        max,
        stepped,
        neutral,
    } = describe(studio, key);
    let span = (max - min).max(f64::EPSILON);
    let inner = body.shrink2(Vec2::new(0.0, 6.0));
    let to_y = |v: f64| inner.bottom() - ((v - min) / span).clamp(0.0, 1.0) as f32 * inner.height();
    let to_value = |y: f32| {
        let v = min + ((inner.bottom() - y) / inner.height()).clamp(0.0, 1.0) as f64 * span;
        if stepped { v.round() } else { v }
    };

    let response = ui.interact(
        body.intersect(clip),
        Id::new(("lane", key)),
        Sense::click_and_drag(),
    );
    let dy = timeline_scroll(ui, &response, &mut studio.views.roll.timeline, body.left());
    studio.views.automation.scroll_y -= dy;
    let timeline = studio.views.roll.timeline;
    let timing = studio.song().timing();
    let step = studio.views.roll.snap.step(&timing);

    let painter = ui.painter_at(body.intersect(clip));
    painter.rect_filled(body, CornerRadius::ZERO, Color32::from_gray(25));
    super::draw_grid(&painter, body, &timeline, &timing, step);
    painter.hline(
        body.x_range(),
        body.bottom(),
        Stroke::new(1.0, Color32::from_gray(15)),
    );
    let end = timeline.x(body.left(), pattern.length as f64);
    shade_after(&painter, body, end);
    // Where a note lane leaves the notes as drawn.
    if let Some(value) = neutral {
        painter.hline(
            body.x_range(),
            to_y(value),
            Stroke::new(1.0, Color32::from_gray(55)),
        );
    }

    // The value curve over the pattern.
    let points: Vec<_> = lane
        .points
        .iter()
        .filter(|p| p.tick < pattern.length)
        .copied()
        .collect();
    if let Some(first) = points.first() {
        let mut line: Vec<Pos2> = vec![pos2(timeline.x(body.left(), 0.0), to_y(first.value))];
        for (i, point) in points.iter().enumerate() {
            let x = timeline.x(body.left(), point.tick as f64);
            let y = to_y(point.value);
            let previous = line.last().copied().unwrap_or(pos2(x, y));
            let ramps_in = i > 0 && points[i - 1].curve == Curve::Linear;
            if !ramps_in {
                line.push(pos2(x, previous.y));
            }
            line.push(pos2(x, y));
        }
        let last = points.last().expect("not empty");
        line.push(pos2(end, to_y(last.value)));
        painter.add(egui::Shape::line(line, Stroke::new(1.5, colors::ACCENT)));
    }
    let pointer = ui.input(|i| i.pointer.interact_pos());
    let near = |p: &song::AutomationPoint, at: Pos2| {
        let x = timeline.x(body.left(), p.tick as f64);
        (pos2(x, to_y(p.value)) - at).length() <= POINT + 3.0
    };
    let hovered_point = pointer
        .filter(|p| body.contains(*p))
        .and_then(|at| lane.points.iter().rposition(|p| near(p, at)));
    for (i, point) in lane.points.iter().enumerate() {
        let center = pos2(
            timeline.x(body.left(), point.tick as f64),
            to_y(point.value),
        );
        let radius = if Some(i) == hovered_point {
            POINT + 1.5
        } else {
            POINT
        };
        match point.curve {
            Curve::Step => painter.circle_filled(center, radius, colors::ACCENT),
            Curve::Linear => painter.circle(
                center,
                radius,
                Color32::from_gray(25),
                Stroke::new(2.0, colors::ACCENT),
            ),
        };
    }

    // Playhead.
    let playhead = studio.engine.playhead();
    let position = studio.pattern_position(track, pattern.id, playhead.tick);
    if let Some(tick) = position.filter(|_| playhead.playing) {
        let x = timeline.x(body.left(), tick);
        painter.vline(x, body.y_range(), Stroke::new(1.5, colors::PLAYHEAD));
    }

    // Header: name, the value under the pointer (or at the playhead), remove.
    let readout = match (hovered_point, pointer.filter(|p| body.contains(*p))) {
        (Some(i), _) => Some(lane.points[i].value),
        (None, Some(at)) => lane.value_at(timeline.tick(body.left(), at.x)),
        _ => position
            .and_then(|t| lane.value_at(t))
            .or(lane.points.first().map(|p| p.value)),
    };
    let readout = readout.map(|v| value_text(studio, key, v));
    let header_painter = ui.painter_at(header.intersect(clip));
    header_painter.rect_filled(header, CornerRadius::ZERO, Color32::from_gray(30));
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(header.shrink(4.0))
            .id_salt(("lane-header", key)),
    );
    child.set_clip_rect(header.intersect(clip));
    child.spacing_mut().item_spacing.y = 1.0;
    child.add(egui::Label::new(egui::RichText::new(&name).small()).truncate());
    if let Some(text) = readout {
        child.label(egui::RichText::new(text).monospace().color(colors::ACCENT));
    }
    if child.small_button("Remove").clicked() {
        studio.edit_pattern(|p| automation::remove(p, key));
        return;
    }

    // Input.
    let (pressed, secondary, down, double, command) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.secondary_pressed(),
            i.pointer.primary_down(),
            i.pointer
                .button_double_clicked(egui::PointerButton::Primary),
            i.modifiers.command,
        )
    });
    let Some(at) = pointer else { return };
    let tick =
        grid::round(timeline.tick(body.left(), at.x), step).min(pattern.length.saturating_sub(1));
    if response.hovered() && !super::menu_open(ui.ctx()) {
        if secondary && let Some(i) = hovered_point {
            studio.edit_pattern(|p| {
                automation::points_mut(p, key).is_some_and(|l| automation::remove_point(l, i))
            });
            return;
        }
        if (double || (pressed && command))
            && let Some(i) = hovered_point
        {
            studio.edit_pattern(|p| {
                automation::points_mut(p, key).is_some_and(|l| automation::toggle_curve(l, i))
            });
            studio.views.automation.drag = None;
            return;
        }
        if pressed {
            studio.views.focus = Focus::Roll;
            let index = match hovered_point {
                Some(i) => Some(i),
                None => {
                    let curve = studio.views.automation.new_curve;
                    let value = to_value(at.y);
                    studio
                        .change_pattern(|p| {
                            Some(automation::add_point(
                                automation::points_mut(p, key)?,
                                tick,
                                value,
                                curve,
                            ))
                        })
                        .flatten()
                }
            };
            studio.views.automation.drag = index.map(|i| (key, i));
        }
    }
    match studio.views.automation.drag {
        Some((dragged, index)) if dragged == key => {
            if !down {
                studio.views.automation.drag = None;
                return;
            }
            let value = to_value(at.y);
            let mut moved_to = index;
            studio.update_pattern(|p| {
                let Some(points) = automation::points_mut(p, key) else {
                    return false;
                };
                moved_to = automation::move_point(points, index, tick, value);
                true
            });
            studio.views.automation.drag = Some((key, moved_to));
        }
        _ => {}
    }
}

fn add_row(ui: &mut egui::Ui, studio: &mut Studio, track: song::TrackId, rect: Rect) {
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(4.0, 3.0)))
            .id_salt("lane-add"),
    );
    child.horizontal(|ui| {
        let Some(t) = studio.song().track(track) else {
            return;
        };
        let slots: Vec<_> = t.slots().map(|s| (s.id, studio.slot_name(s))).collect();
        let existing: Vec<LaneKey> = studio
            .pattern()
            .map(|p| automation::lanes(p).into_iter().map(|(k, _)| k).collect())
            .unwrap_or_default();
        let mut chosen = None;
        let mut chosen_note = None;
        // The row sits at the bottom of the window, so the menu opens upwards.
        let button = ui.button("+ Automate a parameter");
        egui::Popup::menu(&button)
            .align(egui::RectAlign::TOP_START)
            .show(|ui| {
                for target in NoteTarget::ALL {
                    let taken = existing.contains(&LaneKey::Note(target));
                    let hint = match target {
                        NoteTarget::Velocity => {
                            "Scales each note's velocity, 0-200 %, read at its start"
                        }
                        NoteTarget::Timing => {
                            "Moves each note earlier or later, up to 100 ms, read at its start"
                        }
                    };
                    if ui
                        .add_enabled(!taken, egui::Button::new(target.name()))
                        .on_hover_text(hint)
                        .clicked()
                    {
                        chosen_note = Some(target);
                    }
                }
                ui.separator();
                if slots.is_empty() {
                    ui.label("The track has no plugins.");
                }
                for (slot, plugin) in &slots {
                    let Some(instance) = studio.engine.plugin(*slot) else {
                        continue;
                    };
                    let params = instance
                        .params()
                        .iter()
                        .filter(|p| p.automatable && !p.hidden && !p.read_only);
                    let groups = super::by_module(params);
                    ui.menu_button(plugin, |ui| {
                        let mut item = |ui: &mut egui::Ui, param: &ParamInfo| {
                            let target = ParamTarget {
                                slot: *slot,
                                param_id: param.id,
                            };
                            let taken = existing.contains(&LaneKey::Param(target));
                            if ui
                                .add_enabled(!taken, egui::Button::new(&param.name))
                                .clicked()
                            {
                                chosen = Some(target);
                            }
                        };
                        for (module, list) in &groups {
                            if module.is_empty() {
                                list.iter().for_each(|p| item(ui, p));
                            } else {
                                ui.menu_button(*module, |ui| list.iter().for_each(|p| item(ui, p)));
                            }
                        }
                    });
                }
            });
        if let Some(target) = chosen {
            studio.automate(target.slot, target.param_id);
        }
        if let Some(target) = chosen_note {
            studio.automate_notes(target);
        }
        ui.label("New points");
        let curve = &mut studio.views.automation.new_curve;
        ui.selectable_value(curve, Curve::Step, "Step");
        ui.selectable_value(curve, Curve::Linear, "Linear");
        let hint = "click: add, drag: move, right-click: remove, double-click: step/linear";
        ui.add(egui::Label::new(egui::RichText::new(hint).weak()).truncate())
            .on_hover_text(hint);
    });
}
