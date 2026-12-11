//! Moving and copying effects between chains. An effect dragged from the track panel goes onto
//! the master row or a track's row in the arrangement (to the end of that chain), or into a gap
//! of the panel's own list; Ctrl at the drop copies it, Escape or a drop elsewhere cancels.
//! The effect's context menu moves it without a drag. A move into the master bus, which plays
//! no automation, asks first when the effect has some.
//!
//! The track panel starts a drag, the views with drop targets [`offer`] them while they
//! draw, and [`finish`] drops on the one under the pointer once every view has had its turn.

use super::colors;
use crate::edit::chains::{self, Chain};
use crate::studio::Studio;
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontId, Id, Key, LayerId, Modifiers, Order, Pos2,
    Rect, Stroke, StrokeKind, Vec2, pos2,
};
use song::{SlotId, TrackId};

/// What the track panel says about dragging an effect.
pub const DRAG_HINT: &str = "Drag onto the master row or a track in the arrangement to move \
                             it there, or up and down the list; hold Ctrl to copy it";

#[derive(Default)]
pub struct EffectMoves {
    drag: Option<Drag>,
    question: Option<Question>,
}

impl EffectMoves {
    /// The effect being dragged.
    pub fn dragged(&self) -> Option<SlotId> {
        self.drag.as_ref().map(|d| d.slot)
    }

    /// Where a release would have dropped the effect being dragged, last frame.
    pub fn target(&self) -> Option<Target> {
        self.drag.as_ref().and_then(|d| d.shown)
    }

    /// Whether the question about removing automation is open.
    pub fn asking(&self) -> bool {
        self.question.is_some()
    }
}

struct Drag {
    slot: SlotId,
    /// Where a release would drop it, found anew each frame by the view under the pointer.
    target: Option<Target>,
    /// The target last frame, as the ghost showed it.
    shown: Option<Target>,
}

/// Where an effect goes: into `chain` before the effect at `index` as the chain is now (the
/// end for `None`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub chain: Chain,
    pub index: Option<usize>,
}

impl Target {
    pub fn end(chain: Chain) -> Self {
        Self { chain, index: None }
    }
}

/// A move into the master bus that removes automation, waiting for an answer.
struct Question {
    slot: SlotId,
    target: Target,
    lanes: usize,
    /// Patterns that hold nothing else, which go too.
    patterns: usize,
}

/// How a drop target stands to the effect being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    /// Nothing is dragged, or a drop here would change nothing.
    None,
    /// The effect can be dropped here.
    Open,
    /// Under the pointer: a release drops it here.
    Hovered,
}

/// Starts dragging effect `slot`: a drag on its row in the track panel began.
pub fn start_drag(studio: &mut Studio, slot: SlotId) {
    studio.views.effect_moves.drag = Some(Drag {
        slot,
        target: None,
        shown: None,
    });
}

fn copying(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.modifiers.ctrl || i.modifiers.command)
}

/// Offers `target` to the effect being dragged, over `rect`. Under the pointer it becomes where
/// a release drops it.
pub fn offer(ui: &egui::Ui, studio: &mut Studio, rect: Rect, target: Target) -> Spot {
    let Some(slot) = studio.views.effect_moves.dragged() else {
        return Spot::None;
    };
    let song = studio.song();
    let takes = if copying(ui.ctx()) {
        chains::effects(song, target.chain).is_some()
    } else {
        chains::can_move(song, slot, target.chain, target.index)
    };
    if !takes {
        return Spot::None;
    }
    let over = ui
        .ctx()
        .pointer_hover_pos()
        .is_some_and(|p| rect.contains(p));
    if !over {
        return Spot::Open;
    }
    if let Some(drag) = &mut studio.views.effect_moves.drag {
        drag.target = Some(target);
    }
    Spot::Hovered
}

/// Marks a drop target: outlined while it can take the effect, filled under the pointer.
pub fn paint_spot(painter: &egui::Painter, rect: Rect, spot: Spot) {
    let rect = rect.shrink(1.0);
    match spot {
        Spot::None => {}
        Spot::Open => {
            let stroke = Stroke::new(1.0, colors::ACCENT.gamma_multiply(0.5));
            painter.rect_stroke(rect, CornerRadius::same(2), stroke, StrokeKind::Inside);
        }
        Spot::Hovered => {
            let fill = colors::ACCENT.gamma_multiply(0.16);
            let stroke = Stroke::new(2.0, colors::ACCENT);
            painter.rect(
                rect,
                CornerRadius::same(2),
                fill,
                stroke,
                StrokeKind::Inside,
            );
        }
    }
}

/// The track panel's list of `chain`'s effects, whose rows were drawn at `rows`, while an
/// effect is dragged: the gap under the pointer takes it, marked by a line, and the dragged
/// effect's row is shaded.
pub fn chain_rows(ui: &egui::Ui, studio: &mut Studio, chain: Chain, rows: &[Rect]) {
    let Some(slot) = studio.views.effect_moves.dragged() else {
        return;
    };
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
        return;
    };
    let painter = ui.painter();
    let dragged = chains::effects(studio.song(), chain)
        .and_then(|effects| effects.iter().position(|s| s.id == slot))
        .and_then(|index| rows.get(index));
    if let Some(row) = dragged {
        let shade = colors::ACCENT.gamma_multiply(0.12);
        painter.rect_filled(*row, CornerRadius::same(2), shade);
    }
    let x = ui.max_rect().x_range();
    let list =
        Rect::from_x_y_ranges(x, first.top() - 6.0..=last.bottom() + 6.0).intersect(ui.clip_rect());
    let Some(pointer) = ui.ctx().pointer_hover_pos().filter(|p| list.contains(*p)) else {
        return;
    };
    let index = rows.iter().filter(|row| row.center().y < pointer.y).count();
    let target = Target {
        chain,
        index: Some(index),
    };
    if offer(ui, studio, list, target) != Spot::Hovered {
        return;
    }
    let y = match index {
        0 => first.top() - 1.0,
        i if i == rows.len() => last.bottom() + 1.0,
        i => (rows[i - 1].bottom() + rows[i].top()) / 2.0,
    };
    painter.hline(x, y, Stroke::new(2.0, colors::ACCENT));
    for end in [x.min, x.max] {
        painter.circle_filled(pos2(end, y), 3.0, colors::ACCENT);
    }
}

/// The context menu's moves for effect `slot`: to the master bus, or to another track.
pub fn move_menu(ui: &mut egui::Ui, studio: &mut Studio, slot: SlotId) {
    let song = studio.song();
    let Some((chain, _)) = chains::chain_of(song, slot) else {
        return;
    };
    let tracks: Vec<(TrackId, String)> = song
        .tracks
        .iter()
        .filter(|t| Chain::Track(t.id) != chain)
        .map(|t| (t.id, t.name.clone()))
        .collect();
    if chain == Chain::Master && tracks.is_empty() {
        return;
    }
    ui.separator();
    if chain != Chain::Master && ui.button("Move to master bus").clicked() {
        move_or_copy(studio, slot, Target::end(Chain::Master), false);
    }
    if tracks.is_empty() {
        return;
    }
    ui.menu_button("Move to track", |ui| {
        for (id, name) in tracks {
            if ui.button(name).clicked() {
                move_or_copy(studio, slot, Target::end(Chain::Track(id)), false);
            }
        }
    });
}

/// Moves `slot` to `target`, or copies it there. A move into the master bus that would remove
/// automation asks first.
pub fn move_or_copy(studio: &mut Studio, slot: SlotId, target: Target, copy: bool) {
    if copy {
        studio.copy_effect(slot, target.chain, target.index);
        return;
    }
    let song = studio.song();
    let lanes = chains::automation_lanes(song, slot);
    if target.chain == Chain::Master && lanes > 0 {
        let patterns = chains::patterns_only_automating(song, slot);
        studio.views.effect_moves.question = Some(Question {
            slot,
            target,
            lanes,
            patterns,
        });
        return;
    }
    studio.move_effect(slot, target.chain, target.index);
}

/// Before the views: Escape cancels a drag, or answers Cancel to the question, and goes no
/// further (the pattern editor would take it to clear its selection).
pub fn escape(ctx: &egui::Context, studio: &mut Studio) {
    let moves = &mut studio.views.effect_moves;
    if (moves.drag.is_some() || moves.question.is_some())
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
    {
        *moves = EffectMoves::default();
    }
}

/// After every view has offered its targets: the drag's ghost under the pointer, and the drop
/// when the button is released (a copy with Ctrl held), or the cancel on a release over no
/// target. Then the question about automation, if one is open.
pub fn finish(ctx: &egui::Context, studio: &mut Studio) {
    drag(ctx, studio);
    question(ctx, studio);
}

fn drag(ctx: &egui::Context, studio: &mut Studio) {
    let Some(drag) = studio.views.effect_moves.drag.as_mut() else {
        return;
    };
    let (slot, target) = (drag.slot, drag.target.take());
    drag.shown = target;
    let (down, pointer) = ctx.input(|i| (i.pointer.primary_down(), i.pointer.hover_pos()));
    let copy = copying(ctx);
    if !down {
        studio.views.effect_moves.drag = None;
        if let Some(target) = target {
            move_or_copy(studio, slot, target, copy);
        }
        return;
    }
    ctx.set_cursor_icon(match (target, copy) {
        (Some(_), true) => CursorIcon::Copy,
        (Some(_), false) => CursorIcon::Grabbing,
        (None, _) => CursorIcon::NoDrop,
    });
    if let Some(pointer) = pointer {
        ghost(ctx, studio, slot, target, copy, pointer);
    }
}

/// The dragged effect's name beside the pointer, and what a release would do.
fn ghost(
    ctx: &egui::Context,
    studio: &Studio,
    slot: SlotId,
    target: Option<Target>,
    copy: bool,
    pointer: Pos2,
) {
    let Some(effect) = studio.song().plugin_slot(slot) else {
        return;
    };
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("effect-drag")));
    let name = painter.layout_no_wrap(
        studio.slot_name(effect),
        FontId::proportional(13.0),
        Color32::from_gray(235),
    );
    let action = painter.layout_no_wrap(
        action_text(studio, slot, target, copy),
        FontId::proportional(11.0),
        if target.is_some() {
            colors::ACCENT
        } else {
            Color32::from_gray(150)
        },
    );
    let padding = Vec2::new(8.0, 4.0);
    let size = Vec2::new(
        name.size().x.max(action.size().x),
        name.size().y + 2.0 + action.size().y,
    ) + 2.0 * padding;
    let rect = Rect::from_min_size(pointer + Vec2::new(14.0, 12.0), size);
    let fill = Color32::from_rgba_unmultiplied(36, 36, 36, 235);
    let stroke = Stroke::new(1.0, colors::ACCENT);
    painter.rect(
        rect,
        CornerRadius::same(4),
        fill,
        stroke,
        StrokeKind::Inside,
    );
    let below = rect.min + padding + Vec2::new(0.0, name.size().y + 2.0);
    painter.galley(rect.min + padding, name, Color32::WHITE);
    painter.galley(below, action, Color32::WHITE);
}

fn action_text(studio: &Studio, slot: SlotId, target: Option<Target>, copy: bool) -> String {
    let Some(target) = target else {
        return "Drop on the master row, a track or the list".to_owned();
    };
    let verb = if copy { "Copy" } else { "Move" };
    let from = chains::chain_of(studio.song(), slot).map(|(chain, _)| chain);
    if from == Some(target.chain) && target.index.is_some() {
        return format!("{verb} here");
    }
    format!("{verb} to {}", studio.chain_name(target.chain))
}

/// The question before a move into the master bus removes automation.
fn question(ctx: &egui::Context, studio: &mut Studio) {
    let Some(question) = &studio.views.effect_moves.question else {
        return;
    };
    let (slot, target) = (question.slot, question.target);
    let Some(effect) = studio.song().plugin_slot(slot) else {
        // Gone meanwhile (an undo).
        studio.views.effect_moves.question = None;
        return;
    };
    let name = studio.slot_name(effect);
    let (lanes, them) = match question.lanes {
        1 => ("1 lane".to_owned(), "it"),
        n => (format!("{n} lanes"), "them"),
    };
    let patterns = match question.patterns {
        0 => String::new(),
        1 => " The pattern that holds nothing else goes too, with its clips.".to_owned(),
        n => format!(" The {n} patterns that hold nothing else go too, with their clips."),
    };
    let mut answer = None;
    egui::Modal::new(Id::new("move-effect-automation")).show(ctx, |ui| {
        ui.set_max_width(420.0);
        ui.heading(format!("Move {name} to the master bus?"));
        ui.label(format!(
            "This effect has automation on {lanes}. The master bus can't play automation yet, \
             so moving it removes {them}.{patterns} Move anyway?"
        ));
        ui.weak("Undo brings the automation back.");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Move").clicked() {
                answer = Some(true);
            }
            if ui.button("Cancel").clicked() {
                answer = Some(false);
            }
        });
    });
    let Some(go) = answer else { return };
    studio.views.effect_moves.question = None;
    if go {
        studio.move_effect(slot, target.chain, target.index);
    }
}
