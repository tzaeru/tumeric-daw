//! The Wiring tab: every track as a box with sockets, and the cables between them. Sound and
//! notes leave on a box's right and arrive on another's left. Dragging from an outlet plugs a
//! cable in; dragging a cable pulls its plug, to put it elsewhere or drop it.

use super::routing::{self, OUTPUT_HINT, PLAYS_HINT, SEND_HINT};
use super::{colors, sidechain};
use crate::edit::{tracks, wiring};
use crate::studio::Studio;
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Id, Painter, Pos2, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use song::{SlotId, Song, Source, TrackId};
use std::collections::HashMap;

const WIDTH: f32 = 176.0;
const TITLE: f32 = 24.0;
const ROW: f32 = 18.0;
/// Between columns, where the cables show, and between the boxes of one.
const GAP: Vec2 = vec2(84.0, 14.0);
const MARGIN: f32 = 24.0;
const SOCKET: f32 = 5.0;
/// How near the pointer has to be to a cable to take it.
const REACH: f32 = 7.0;

#[derive(Default)]
pub struct WiringState {
    /// The cable being plugged in.
    drag: Option<Drag>,
    /// The cable whose menu is open, and where.
    menu: Option<(Cable, Pos2)>,
    /// The boxes as last drawn.
    pub boxes: Vec<TrackBox>,
}

/// Where a cable starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outlet {
    /// All of the track's sound.
    Output,
    /// A copy of it, also for a sidechain.
    Send,
    Notes,
}

/// Where a cable ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Socket {
    /// The sound input of a track, or the master bus (`None`).
    Sound(Option<TrackId>),
    Notes(TrackId),
    Sidechain(SlotId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cable {
    from: TrackId,
    outlet: Outlet,
    to: Socket,
}

struct Drag {
    from: TrackId,
    outlet: Outlet,
    /// The cable whose plug this was.
    pulled: Option<Cable>,
}

/// A track's box, or the master bus's (`track` is `None`).
#[derive(Clone, Debug)]
pub struct TrackBox {
    pub track: Option<TrackId>,
    pub rect: Rect,
    /// The plugins, and whether each listens to a sidechain.
    slots: Vec<(SlotId, Rect, bool)>,
}

impl TrackBox {
    fn foot(&self, row: f32) -> f32 {
        self.rect.bottom() - 4.0 - ROW * (1.5 - row)
    }

    pub fn outlet(&self, outlet: Outlet) -> Pos2 {
        let y = match outlet {
            Outlet::Notes => self.rect.top() + TITLE / 2.0,
            Outlet::Output => self.foot(0.0),
            Outlet::Send => self.foot(1.0),
        };
        pos2(self.rect.right(), y)
    }

    pub fn sound_in(&self) -> Pos2 {
        pos2(self.rect.left(), self.foot(0.0))
    }

    pub fn notes_in(&self) -> Pos2 {
        pos2(self.rect.left(), self.rect.top() + TITLE / 2.0)
    }

    fn sidechain_in(&self, slot: SlotId) -> Option<Pos2> {
        let (_, row, _) = self.slots.iter().find(|(id, ..)| *id == slot)?;
        Some(pos2(self.rect.left(), row.center().y))
    }
}

pub fn show(ui: &mut Ui, studio: &mut Studio) {
    toolbar(ui, studio);
    ui.add_space(2.0);
    egui::ScrollArea::both()
        .id_salt("wiring")
        .auto_shrink(false)
        .show_viewport(ui, |ui, view| board(ui, studio, view));
}

fn toolbar(ui: &mut Ui, studio: &mut Studio) {
    ui.horizontal(|ui| {
        let bus = ui.button("+ Bus").on_hover_text(
            "A track without a sound of its own: plug others into it and they share its effects",
        );
        if bus.clicked() {
            let track = studio.edit(wiring::add_bus);
            studio.select_track(track);
        }
        let notes = ui.button("+ Notes").on_hover_text(
            "A track without an instrument: its notes play the instruments you plug it into",
        );
        if notes.clicked() {
            let track = studio.edit(wiring::add_notes_track);
            studio.select_track(track);
        }
        ui.separator();
        for (outlet, name, hint) in [
            (Outlet::Output, "sound", OUTPUT_HINT),
            (Outlet::Send, "send, or sidechain", SEND_HINT),
            (Outlet::Notes, "notes", PLAYS_HINT),
        ] {
            let (rect, _) = ui.allocate_exact_size(vec2(26.0, 12.0), Sense::hover());
            let color = ui.visuals().text_color();
            let ends = [rect.left_center(), rect.right_center()];
            line(ui.painter(), &ends, outlet, color, 1.0);
            ui.weak(name).on_hover_text(hint);
        }
        ui.separator();
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Drag from a socket on the right to another box. Drag a cable to pull it out, \
                     right-click it for more",
                )
                .weak(),
            )
            .truncate(),
        );
    });
}

/// `view` is the part of the board that is scrolled into sight.
fn board(ui: &mut Ui, studio: &mut Studio, view: Rect) {
    let boxes = lay_out(studio, view);
    let far = boxes
        .iter()
        .fold(Pos2::ZERO, |far, b| far.max(b.rect.right_bottom()));
    let size = (far.to_vec2() + Vec2::splat(MARGIN)).max(ui.available_size());
    let (area, board) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let shift = area.min.to_vec2();
    let boxes: Vec<TrackBox> = boxes
        .into_iter()
        .map(|b| TrackBox {
            rect: b.rect.translate(shift),
            slots: (b.slots.into_iter())
                .map(|(id, rect, keyed)| (id, rect.translate(shift), keyed))
                .collect(),
            ..b
        })
        .collect();

    let cables = cables(studio.song());
    let pointer = ui.ctx().pointer_latest_pos();
    let over_box = |at: Pos2| boxes.iter().any(|b| b.rect.contains(at));
    let near = |at: Pos2| {
        let reached = cables.iter().filter_map(|cable| {
            let [from, to] = ends(&boxes, cable)?;
            Some((*cable, distance(&curve(from, to), at)))
        });
        reached
            .filter(|(_, distance)| *distance < REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(cable, _)| cable)
            .filter(|_| !over_box(at))
    };
    let dragging = studio.views.wiring.drag.is_some();
    let menu_open = studio.views.wiring.menu.map(|(cable, _)| cable);
    let hovered = match dragging {
        false => board.hover_pos().and_then(near).or(menu_open),
        true => None,
    };
    if hovered.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }

    // Pulled by its plug, a cable hangs from the pointer until it is let go.
    if board.drag_started_by(egui::PointerButton::Primary)
        && let Some(cable) = ui.input(|i| i.pointer.press_origin()).and_then(near)
    {
        studio.views.wiring.drag = Some(Drag {
            from: cable.from,
            outlet: cable.outlet,
            pulled: Some(cable),
        });
    }
    if (board.secondary_clicked() || board.clicked())
        && let Some(at) = board.interact_pointer_pos()
    {
        studio.views.wiring.menu = near(at).map(|cable| (cable, at));
    }

    let heard = studio.song().audibility();
    let pulled = studio.views.wiring.drag.as_ref().and_then(|d| d.pulled);
    for cable in cables.iter().filter(|c| Some(**c) != pulled) {
        let Some([from, to]) = ends(&boxes, cable) else {
            continue;
        };
        let open = match cable.to {
            Socket::Sound(to) => {
                heard.sound(cable.from, to) && has_sound(studio.song(), cable.from)
            }
            Socket::Notes(to) => heard.notes(cable.from, to),
            Socket::Sidechain(_) => true,
        };
        let strength = match (hovered == Some(*cable), open) {
            (true, _) => 1.3,
            (false, true) => 0.75,
            (false, false) => 0.25,
        };
        let color = track_color(studio.song(), cable.from);
        let points = curve(from, to);
        line(ui.painter(), &points, cable.outlet, color, strength);
    }
    let target = studio.views.wiring.drag.as_ref().and_then(|drag| {
        let at = pointer?;
        socket_at(studio.song(), &boxes, drag, at)
    });
    for track_box in &boxes {
        draw_box(ui, studio, track_box, target);
    }
    hang(ui, studio, &boxes, pointer, target);
    cable_menu(studio, &board);
    studio.views.wiring.boxes = boxes;
}

/// Draws the cable being dragged, and plugs it in where it is let go.
fn hang(
    ui: &mut Ui,
    studio: &mut Studio,
    boxes: &[TrackBox],
    pointer: Option<Pos2>,
    target: Option<Socket>,
) {
    let Some(drag) = &studio.views.wiring.drag else {
        return;
    };
    let from = boxes.iter().find(|b| b.track == Some(drag.from));
    let (Some(from), Some(pointer)) = (from, pointer) else {
        studio.views.wiring.drag = None;
        return;
    };
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    let end = target.and_then(|socket| socket_pos(boxes, socket));
    let points = curve(from.outlet(drag.outlet), end.unwrap_or(pointer));
    let color = track_color(studio.song(), drag.from);
    line(ui.painter(), &points, drag.outlet, color, 1.3);
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        studio.views.wiring.drag = None;
        return;
    }
    if ui.input(|i| i.pointer.any_down()) {
        return;
    }
    let Some(drag) = studio.views.wiring.drag.take() else {
        return;
    };
    let plugged = target.map(|to| Cable {
        from: drag.from,
        outlet: match to {
            // A sidechain takes a copy, whichever outlet it was dragged from.
            Socket::Sidechain(_) => Outlet::Send,
            _ => drag.outlet,
        },
        to,
    });
    if plugged.is_none() && drag.pulled.is_none() {
        if let Some(over) = boxes.iter().find(|b| b.rect.contains(pointer)) {
            explain(studio, &drag, over);
        }
        return;
    }
    if plugged != drag.pulled {
        studio.edit(|song| replug(song, drag.pulled, plugged));
    }
}

/// Says why the dragged cable does not go into `over`.
fn explain(studio: &mut Studio, drag: &Drag, over: &TrackBox) {
    let song = studio.song();
    let name = |id: TrackId| song.track(id).map_or("", |t| t.name.as_str());
    let from = name(drag.from);
    let why = match over.track {
        Some(to) if to == drag.from => return,
        None if drag.outlet == Outlet::Notes => "The master bus plays no notes".to_owned(),
        None => "Sends go to tracks; the output goes to the master bus".to_owned(),
        Some(to) if drag.outlet == Outlet::Notes => {
            format!("{} has no instrument to play", name(to))
        }
        Some(to) if song.can_feed(drag.from, to) => {
            format!("{from} goes to {} already", name(to))
        }
        Some(to) => format!("{from} already hears {}: that would be a loop", name(to)),
    };
    studio.log.warn(why);
}

/// Takes `pulled` out and plugs `plugged` in; a send that moves keeps its level.
fn replug(song: &mut Song, pulled: Option<Cable>, plugged: Option<Cable>) {
    let mut level_db = 0.0;
    if let Some(Cable { from, outlet, to }) = pulled {
        match (outlet, to) {
            (_, Socket::Sidechain(slot)) => {
                tracks::set_sidechain(song, slot, None);
            }
            (Outlet::Send, Socket::Sound(Some(to))) => {
                let sends = song.track(from).map(|t| t.sends.as_slice());
                let send = sends.unwrap_or_default().iter().find(|s| s.track == to);
                level_db = send.map_or(0.0, |s| s.level_db);
                wiring::remove_send(song, from, to);
            }
            (_, Socket::Sound(_)) => {
                wiring::set_output(song, from, None);
            }
            (_, Socket::Notes(to)) => {
                wiring::set_plays(song, from, to, false);
            }
        }
    }
    if let Some(Cable { from, outlet, to }) = plugged {
        match (outlet, to) {
            (_, Socket::Sidechain(slot)) => tracks::set_sidechain(song, slot, Some(from)),
            (Outlet::Send, Socket::Sound(Some(to))) => wiring::set_send(song, from, to, level_db),
            (_, Socket::Sound(to)) => wiring::set_output(song, from, to),
            (_, Socket::Notes(to)) => wiring::set_plays(song, from, to, true),
        };
    }
}

/// The socket the dragged cable would go into at `at`, if it may.
fn socket_at(song: &Song, boxes: &[TrackBox], drag: &Drag, at: Pos2) -> Option<Socket> {
    let over = boxes
        .iter()
        .find(|b| b.rect.expand2(vec2(3.0 * SOCKET, 4.0)).contains(at))?;
    let same = |socket: Socket| drag.pulled.is_some_and(|cable| cable.to == socket);
    if drag.outlet == Outlet::Notes {
        let to = over.track?;
        let plays = song.track(drag.from)?.plays.contains(&to);
        let free = same(Socket::Notes(to)) || !plays;
        return (free && takes_notes(song, to) && song.can_play(drag.from, to))
            .then_some(Socket::Notes(to));
    }
    // On a plugin that has a sidechain, near its socket or with a sidechain's own cable.
    let was_sidechain = matches!(drag.pulled, Some(c) if matches!(c.to, Socket::Sidechain(_)));
    let mut keyed = over.slots.iter().filter(|(_, _, keyed)| *keyed);
    let nearest = keyed.find(|(_, row, _)| row.expand2(vec2(3.0 * SOCKET, 0.0)).contains(at));
    if let Some((slot, ..)) = nearest {
        let allowed = song.can_listen(over.track, drag.from);
        return allowed.then_some(Socket::Sidechain(*slot));
    }
    if was_sidechain {
        return None;
    }
    let socket = Socket::Sound(over.track);
    let allowed = match (drag.outlet, over.track) {
        _ if same(socket) => true,
        (Outlet::Send, None) => false,
        (Outlet::Send, Some(to)) => {
            let sent = song.track(drag.from)?.sends.iter().any(|s| s.track == to);
            !sent && wiring::can_send(song, drag.from, to)
        }
        (_, None) => true,
        (_, Some(to)) => song.can_feed(drag.from, to),
    };
    allowed.then_some(socket)
}

/// Whether anything can come out of `track`: a source of its own, or what others send it.
fn has_sound(song: &Song, track: TrackId) -> bool {
    let own = song.track(track).is_some_and(|t| t.source != Source::None);
    own || song.fed_by(track).next().is_some()
}

/// Whether notes make `track` sound: it has an instrument, or a signal that waits for notes.
fn takes_notes(song: &Song, track: TrackId) -> bool {
    match song.track(track).map(|t| &t.source) {
        Some(Source::Instrument(_)) => true,
        Some(Source::TestSignal(signal)) => signal.gate == song::SignalGate::Notes,
        Some(Source::None) | None => false,
    }
}

/// The menu of the cable that was clicked: a send's level, and pulling it out.
fn cable_menu(studio: &mut Studio, board: &egui::Response) {
    let Some((cable, at)) = studio.views.wiring.menu else {
        return;
    };
    let mut open = true;
    let mut unplugged = false;
    let mut level = None;
    let song = studio.song();
    let name = |id: TrackId| song.track(id).map_or("", |t| t.name.as_str());
    let to = match cable.to {
        Socket::Sound(None) => "Master",
        Socket::Sound(Some(to)) | Socket::Notes(to) => name(to),
        Socket::Sidechain(slot) => song.slot(slot).map_or("Master", |(t, _)| t.name.as_str()),
    };
    let what = match (cable.outlet, cable.to) {
        (_, Socket::Sidechain(_)) => "Sidechain",
        (Outlet::Output, _) => "Sound",
        (Outlet::Send, _) => "Send",
        (Outlet::Notes, _) => "Notes",
    };
    let title = format!("{what}: {} to {to}", name(cable.from));
    let send = match (cable.outlet, cable.to) {
        (Outlet::Send, Socket::Sound(Some(to))) => song
            .track(cable.from)
            .and_then(|t| t.sends.iter().find(|s| s.track == to))
            .map(|s| (to, s.level_db)),
        _ => None,
    };
    let fixed = cable.to == Socket::Sound(None);
    egui::Popup::from_response(board)
        .id(Id::new("cable-menu"))
        .at_position(at)
        .open_bool(&mut open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.strong(title);
            if let Some((to, mut level_db)) = send {
                ui.horizontal(|ui| {
                    ui.label("Level");
                    if routing::level_field(ui, &mut level_db).changed() {
                        level = Some((to, level_db));
                    }
                });
            }
            unplugged = ui
                .add_enabled(!fixed, egui::Button::new("Pull it out"))
                .on_disabled_hover_text(
                    "A track's sound always goes somewhere: plug it into another track instead, \
                     or mute the track",
                )
                .clicked();
        });
    if let Some((to, level_db)) = level {
        studio.change(|song| wiring::set_send(song, cable.from, to, level_db));
    }
    if unplugged {
        studio.edit(|song| replug(song, Some(cable), None));
    }
    if unplugged || !open {
        studio.views.wiring.menu = None;
    }
}

/// Every cable of the song.
fn cables(song: &Song) -> Vec<Cable> {
    let mut cables = Vec::new();
    for track in &song.tracks {
        let mut add = |outlet, to| {
            cables.push(Cable {
                from: track.id,
                outlet,
                to,
            })
        };
        add(Outlet::Output, Socket::Sound(track.output));
        for send in &track.sends {
            add(Outlet::Send, Socket::Sound(Some(send.track)));
        }
        for to in &track.plays {
            add(Outlet::Notes, Socket::Notes(*to));
        }
    }
    for slot in song.all_slots() {
        if let Some(sidechain) = slot.sidechain {
            cables.push(Cable {
                from: sidechain.track,
                outlet: Outlet::Send,
                to: Socket::Sidechain(slot.id),
            });
        }
    }
    cables
}

/// The track whose box `socket` is on (`None`: the master bus).
fn owner(song: &Song, socket: Socket) -> Option<TrackId> {
    match socket {
        Socket::Sound(track) => track,
        Socket::Notes(track) => Some(track),
        Socket::Sidechain(slot) => song.slot(slot).map(|(track, _)| track.id),
    }
}

/// Boxes in columns, each to the right of everything it hears, the master bus last; within a
/// column near what goes into them.
fn lay_out(studio: &Studio, view: Rect) -> Vec<TrackBox> {
    let song = studio.song();
    let cables = cables(song);
    let part = |id: TrackId| song.track(id).is_some_and(|t| t.source == Source::None);
    let mut columns: HashMap<TrackId, usize> = song.tracks.iter().map(|t| (t.id, 0)).collect();
    // As many rounds as the longest way through the song can have steps.
    for _ in 0..song.tracks.len() {
        for cable in &cables {
            // Notes may go around in circles, but not those of tracks that only have notes.
            if cable.outlet == Outlet::Notes && !part(cable.from) {
                continue;
            }
            let next = columns.get(&cable.from).map_or(0, |column| column + 1);
            if let Some(column) = owner(song, cable.to).and_then(|to| columns.get_mut(&to)) {
                *column = next.min(song.tracks.len()).max(*column);
            }
        }
    }
    let last = columns.values().max().map_or(0, |last| last + 1);
    let mut boxes: Vec<TrackBox> = Vec::with_capacity(song.tracks.len() + 1);
    for column in 0..last {
        let members = song.tracks.iter().filter(|t| columns[&t.id] == column);
        let mut placed: Vec<(f32, TrackBox)> = members
            .map(|track| {
                let placed = track_box(studio, Some(track.id), column);
                let feeders = cables.iter().filter_map(|cable| {
                    let from = boxes.iter().find(|b| b.track == Some(cable.from))?;
                    (owner(song, cable.to) == Some(track.id)).then(|| from.rect.center().y)
                });
                let feeders: Vec<f32> = feeders.collect();
                let middle = feeders.iter().sum::<f32>() / feeders.len().max(1) as f32;
                let wanted = match feeders.is_empty() {
                    true => 0.0,
                    false => middle - placed.rect.height() / 2.0,
                };
                (wanted, placed)
            })
            .collect();
        placed.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut next = MARGIN / 2.0;
        for (wanted, mut track_box) in placed {
            track_box.move_to(wanted.max(next));
            next = track_box.rect.bottom() + GAP.y;
            boxes.push(track_box);
        }
    }
    // Nearly every cable ends at the master bus: it stays in sight.
    let mut master = track_box(studio, None, last);
    let bottom = boxes.iter().map(|b| b.rect.bottom()).fold(0.0, f32::max);
    let middle = match bottom > view.height() {
        true => view.center().y,
        false => bottom / 2.0,
    };
    let top = middle - master.rect.height() / 2.0;
    master.move_to(top.min(bottom - master.rect.height()).max(MARGIN / 2.0));
    boxes.push(master);
    boxes
}

impl TrackBox {
    fn move_to(&mut self, top: f32) {
        let shift = vec2(0.0, top - self.rect.top());
        self.rect = self.rect.translate(shift);
        for (_, row, _) in &mut self.slots {
            *row = row.translate(shift);
        }
    }
}

fn track_box(studio: &Studio, track: Option<TrackId>, column: usize) -> TrackBox {
    let song = studio.song();
    let slots: Vec<_> = match track {
        Some(id) => song.track(id).into_iter().flat_map(|t| t.slots()).collect(),
        None => song.master.effects.iter().collect(),
    };
    let left = MARGIN + column as f32 * (WIDTH + GAP.x);
    let height = TITLE + ROW * (slots.len() as f32 + 2.0) + 6.0;
    let rect = Rect::from_min_size(pos2(left, 0.0), vec2(WIDTH, height));
    let slots = slots.into_iter().enumerate().map(|(index, slot)| {
        let top = rect.top() + TITLE + 2.0 + index as f32 * ROW;
        let row = Rect::from_min_size(pos2(left, top), vec2(WIDTH, ROW));
        (slot.id, row, sidechain::has_picker(studio, slot))
    });
    let slots = slots.collect();
    TrackBox { track, rect, slots }
}

fn draw_box(ui: &mut Ui, studio: &mut Studio, track_box: &TrackBox, target: Option<Socket>) {
    let rect = track_box.rect;
    let song = studio.song();
    let track = track_box.track.and_then(|id| song.track(id)).cloned();
    let selected = match track_box.track {
        Some(id) => !studio.sel.master && studio.sel.track == Some(id),
        None => studio.sel.master,
    };
    let targeted = target.is_some_and(|socket| match socket {
        Socket::Sound(to) => to == track_box.track,
        Socket::Notes(to) => Some(to) == track_box.track,
        Socket::Sidechain(slot) => track_box.slots.iter().any(|(id, ..)| *id == slot),
    });
    let color = match track_box.track {
        Some(id) => track_color(song, id),
        None => colors::ACCENT,
    };
    let visuals = ui.visuals();
    let border = match (targeted, selected) {
        (true, _) => Stroke::new(2.0, colors::SELECTED),
        (_, true) => Stroke::new(1.5, visuals.selection.bg_fill),
        _ => Stroke::new(1.0, colors::GRID_BAR),
    };
    let (text, weak) = (visuals.strong_text_color(), visuals.weak_text_color());
    let body = ui.interact(rect, ui.id().with(("box", track_box.track)), Sense::click());
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 5.0, colors::LANE_ALT);
    let head = Rect::from_min_size(rect.min, vec2(WIDTH, TITLE));
    painter.rect_filled(head.shrink(1.0), 5.0, color.gamma_multiply(0.28));
    painter.rect_stroke(rect, 5.0, border, StrokeKind::Inside);
    let muted = track.as_ref().is_some_and(|t| t.mute);
    let name = track.as_ref().map_or("Master", |t| t.name.as_str());
    let name_color = if muted { weak } else { text };
    let room = head.shrink2(vec2(12.0, 0.0));
    label(&painter, room, name, name_color, 13.0, Align2::LEFT_CENTER);

    for (slot, row, _) in &track_box.slots {
        let Some(plugin) = studio.song().plugin_slot(*slot).cloned() else {
            continue;
        };
        let name = studio.slot_name(&plugin);
        let response = ui.interact(*row, ui.id().with(("slot", *slot)), Sense::click());
        if response.hovered() || studio.sel.slot == Some(*slot) {
            painter.rect_filled(row.shrink2(vec2(6.0, 0.0)), 3.0, Color32::from_gray(48));
        }
        let color = if plugin.bypass { weak } else { text };
        let room = row.shrink2(vec2(12.0, 0.0));
        label(&painter, room, &name, color, 12.0, Align2::LEFT_CENTER);
        if response.clicked() {
            studio.select_slot(*slot);
        }
        if response.double_clicked() {
            studio.toggle_editor(*slot);
        }
        response.on_hover_text("Click to show its parameters, double-click for its window");
    }

    if body.clicked() {
        match track_box.track {
            Some(id) => studio.select_track(id),
            None => studio.select_master(),
        }
    }
    if let Some(id) = track_box.track {
        body.context_menu(|ui| box_menu(ui, studio, id));
    }

    let free = Color32::from_gray(110);
    let inlet = |at: Pos2, name: &str| {
        socket(&painter, at, free);
        let room = Rect::from_min_size(at - vec2(0.0, 8.0), vec2(WIDTH, 16.0));
        let room = room.shrink2(vec2(10.0, 0.0));
        label(&painter, room, name, weak, 11.0, Align2::LEFT_CENTER);
    };
    inlet(track_box.sound_in(), "in");
    for (slot, ..) in track_box.slots.iter().filter(|(_, _, keyed)| *keyed) {
        if let Some(at) = track_box.sidechain_in(*slot) {
            socket(&painter, at, free);
        }
    }
    let Some(track) = track else { return };
    if takes_notes(studio.song(), track.id) {
        socket(&painter, track_box.notes_in(), free);
    }
    for (outlet, name, hint) in [
        (Outlet::Notes, "", PLAYS_HINT),
        (Outlet::Output, "out", OUTPUT_HINT),
        (Outlet::Send, "send", SEND_HINT),
    ] {
        let at = track_box.outlet(outlet);
        let room = Rect::from_center_size(at, vec2(4.0 * SOCKET, ROW));
        let id = ui.id().with(("outlet", track.id, name));
        let response = ui.interact(room, id, Sense::drag());
        let lit = response.hovered() || response.dragged();
        socket(&painter, at, if lit { colors::SELECTED } else { color });
        let words = Rect::from_min_max(pos2(rect.left(), at.y - 8.0), pos2(at.x, at.y + 8.0));
        let words = words.shrink2(vec2(10.0, 0.0));
        label(&painter, words, name, weak, 11.0, Align2::RIGHT_CENTER);
        if response.drag_started_by(egui::PointerButton::Primary) {
            studio.views.wiring.drag = Some(Drag {
                from: track.id,
                outlet,
                pulled: None,
            });
        }
        let response = response.on_hover_cursor(CursorIcon::Grab);
        response.on_hover_text(format!("{hint}.\nDrag it to another box"));
    }
}

fn box_menu(ui: &mut Ui, studio: &mut Studio, track: TrackId) {
    routing::cable_menu(ui, studio, track);
    let bus = ui.button("Put a new bus after it").on_hover_text(
        "A new track between this one and where its sound goes, for effects to share",
    );
    if bus.clicked()
        && let Some(bus) = studio.edit(|song| wiring::into_new_bus(song, track))
    {
        studio.select_track(bus);
    }
    ui.separator();
    if ui.button("Remove track").clicked() {
        studio.remove_track(track);
    }
}

// ---- Drawing ------------------------------------------------------------------------------

fn track_color(song: &Song, track: TrackId) -> Color32 {
    colors::track(song.track_index(track).unwrap_or(0))
}

fn socket(painter: &Painter, at: Pos2, color: Color32) {
    painter.circle_filled(at, SOCKET, Color32::from_gray(16));
    painter.circle_stroke(at, SOCKET - 1.0, Stroke::new(2.0, color));
}

/// One line of `text` in `room`, cut short to fit.
fn label(painter: &Painter, room: Rect, text: &str, color: Color32, size: f32, align: Align2) {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        FontId::proportional(size),
        color,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.width());
    let galley = painter.layout_job(job);
    let at = align.align_size_within_rect(galley.size(), room);
    painter.galley(at.min, galley, color);
}

fn socket_pos(boxes: &[TrackBox], socket: Socket) -> Option<Pos2> {
    let find = |track: Option<TrackId>| boxes.iter().find(|b| b.track == track);
    match socket {
        Socket::Sound(track) => find(track).map(TrackBox::sound_in),
        Socket::Notes(track) => find(Some(track)).map(TrackBox::notes_in),
        Socket::Sidechain(slot) => boxes.iter().find_map(|b| b.sidechain_in(slot)),
    }
}

fn ends(boxes: &[TrackBox], cable: &Cable) -> Option<[Pos2; 2]> {
    let from = boxes.iter().find(|b| b.track == Some(cable.from))?;
    Some([from.outlet(cable.outlet), socket_pos(boxes, cable.to)?])
}

/// A cable hanging between two sockets.
fn curve(from: Pos2, to: Pos2) -> Vec<Pos2> {
    const STEPS: usize = 28;
    let reach = ((to.x - from.x).abs() * 0.45).max(46.0);
    let sag = (from.distance(to) * 0.12).min(46.0);
    let (a, b) = (from + vec2(reach, sag), to + vec2(-reach, sag));
    let point = |step: usize| {
        let t = step as f32 / STEPS as f32;
        let s = 1.0 - t;
        let [p, q, r, u] = [from, a, b, to].map(|p| p.to_vec2());
        let at = p * (s * s * s) + q * (3.0 * s * s * t) + r * (3.0 * s * t * t) + u * (t * t * t);
        at.to_pos2()
    };
    (0..=STEPS).map(point).collect()
}

fn distance(points: &[Pos2], at: Pos2) -> f32 {
    let segments = points.windows(2).map(|pair| {
        let along = pair[1] - pair[0];
        let t = ((at - pair[0]).dot(along) / along.length_sq().max(1e-6)).clamp(0.0, 1.0);
        (pair[0] + along * t).distance(at)
    });
    segments.fold(f32::INFINITY, f32::min)
}

/// A cable: the output thick, sends and sidechains thin, notes dashed. `strength` over 1 is
/// lit.
fn line(painter: &Painter, points: &[Pos2], outlet: Outlet, color: Color32, strength: f32) {
    let color = match strength > 1.0 {
        true => color.lerp_to_gamma(Color32::WHITE, 0.5),
        false => color.gamma_multiply(strength),
    };
    let width = if outlet == Outlet::Output { 3.5 } else { 1.8 };
    let stroke = Stroke::new(width, color);
    match outlet {
        Outlet::Notes => painter.extend(Shape::dashed_line(points, stroke, 7.0, 4.0)),
        _ => {
            painter.add(Shape::line(points.to_vec(), stroke));
        }
    }
}
