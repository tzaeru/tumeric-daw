//! Tumeric Ducker: contract params onto `fx_core::ducker`, and the live view of the sidechain
//! level and the dip it causes.

use std::sync::Arc;

use fx_core::ducker::{
    ATTACK_MS, DEPTH_DB, Ducker, DuckerSettings, HOLD_MS, KEY_FILTER_HZ, RELEASE_MS, THRESHOLD_DB,
    depth_is_silent,
};
use nih_plug::prelude::*;
use plugin_ui::egui::{
    Align2, Color32, CornerRadius, Mesh, Painter, Pos2, Rect, Sense, Shape, Stroke, TextStyle, Ui,
    pos2, vec2,
};
use plugin_ui::format;
use plugin_ui::theme::palette;

use crate::framework::live::{History, POINTS};
use crate::framework::params::{centred, decibels, highcut, skewed};
use crate::framework::{
    Effect, EffectPlugin, Library, PresetParams, PresetState, Section, knob, toggle,
};

pub type DuckerPlugin = EffectPlugin<DuckerEffect>;

pub struct DuckerEffect;

#[derive(Params)]
pub struct DuckerParams {
    /// The preset last loaded or saved, persisted as `preset-name` and `preset-file`.
    #[nested]
    pub preset: PresetState,
    #[id = "threshold"]
    pub threshold: FloatParam,
    #[id = "depth"]
    pub depth: FloatParam,
    #[id = "attack"]
    pub attack: FloatParam,
    #[id = "hold"]
    pub hold: FloatParam,
    #[id = "release"]
    pub release: FloatParam,
    #[id = "key_filter"]
    pub key_filter: FloatParam,
    #[id = "listen"]
    pub listen: BoolParam,
}

/// "12.0 dB" on a knob with 12 dB at its middle, and "Silent" at the top of the range, where a
/// dip falls to silence.
fn depth() -> FloatParam {
    let (bottom, top) = (*DEPTH_DB.start(), *DEPTH_DB.end());
    centred("Depth", 12.0, bottom, top, 12.0, "", 1)
        .with_value_to_string(Arc::new(|db| {
            if depth_is_silent(db) {
                String::from("Silent")
            } else {
                format!("{:.1} dB", format::round_to(db, 1))
            }
        }))
        .with_string_to_value(Arc::new(move |text| {
            let text = text.trim();
            if text.eq_ignore_ascii_case("silent") {
                Some(top)
            } else {
                text.trim_end_matches("dB").trim().parse().ok()
            }
        }))
}

impl Default for DuckerParams {
    fn default() -> Self {
        let defaults = DuckerSettings::default();
        Self {
            preset: PresetState::default(),
            threshold: decibels(
                "Threshold",
                defaults.threshold_db,
                *THRESHOLD_DB.start(),
                *THRESHOLD_DB.end(),
            ),
            depth: depth(),
            attack: skewed(
                "Attack",
                defaults.attack_ms,
                *ATTACK_MS.start(),
                *ATTACK_MS.end(),
                " ms",
                1,
            ),
            hold: centred(
                "Hold",
                defaults.hold_ms,
                *HOLD_MS.start(),
                *HOLD_MS.end(),
                50.0,
                " ms",
                0,
            ),
            release: skewed(
                "Release",
                defaults.release_ms,
                *RELEASE_MS.start(),
                *RELEASE_MS.end(),
                " ms",
                0,
            ),
            key_filter: highcut("Key Filter", defaults.key_filter_hz, KEY_FILTER_HZ),
            listen: BoolParam::new("Listen", defaults.listen),
        }
    }
}

impl PresetParams for DuckerParams {
    fn preset_state(&self) -> &PresetState {
        &self.preset
    }
}

impl Effect for DuckerEffect {
    const NAME: &'static str = "Tumeric Ducker";
    const CLAP_ID: &'static str = "tumeric-quest.fx.ducker";
    const DESCRIPTION: &'static str =
        "Dips the sound while the sidechain plays, as a bass ducks under the kick";
    const FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Compressor,
        ClapFeature::Mixing,
        ClapFeature::Stereo,
    ];
    const EDITOR_SIZE: (u32, u32) = (452, 362);
    const PRESETS: Library = Library {
        plugin: "fx-ducker",
        env_var: Some("TUMERIC_FX_DUCKER_PRESETS"),
        factory: &[
            include_str!("../presets/ducker/pumping-kick-duck.ron"),
            include_str!("../presets/ducker/gentle-bass-duck.ron"),
        ],
    };
    const SIDECHAIN: bool = true;
    const LIVE_VIEW: bool = true;

    type Params = DuckerParams;
    type Dsp = Ducker;

    fn settings(p: &DuckerParams) -> DuckerSettings {
        DuckerSettings {
            threshold_db: p.threshold.value(),
            depth_db: p.depth.value(),
            attack_ms: p.attack.value(),
            hold_ms: p.hold.value(),
            release_ms: p.release.value(),
            key_filter_hz: p.key_filter.value(),
            listen: p.listen.value(),
        }
    }

    fn layout(p: &DuckerParams) -> Vec<Section<'_>> {
        vec![
            Section::new(
                "Sidechain",
                [
                    toggle(
                        &p.listen,
                        "Listen",
                        "Hear the sidechain as the ducker hears it, through the Key Filter, \
                         while you set Threshold and Key Filter",
                    ),
                    knob(
                        &p.threshold,
                        "Threshold",
                        "How loud the sidechain must get to make this sound dip",
                    ),
                    knob(
                        &p.key_filter,
                        "Key Filter",
                        "Listen only to the sidechain's lows, below this: about 120 Hz picks \
                         the kick out of a whole drum track. Off: listen to all of it",
                    ),
                ],
            ),
            Section::new(
                "Dip",
                [
                    knob(
                        &p.depth,
                        "Depth",
                        "How much quieter this sound gets in a dip; at the top it falls silent",
                    ),
                    knob(
                        &p.attack,
                        "Attack",
                        "How fast the sound dips once the sidechain gets loud",
                    ),
                    knob(
                        &p.hold,
                        "Hold",
                        "How long it stays down after the sidechain falls quiet",
                    ),
                    knob(&p.release, "Release", "How fast it then comes back"),
                ],
            ),
        ]
    }

    fn probe(dsp: &mut Ducker) -> [f32; 2] {
        let meter = dsp.take_meter();
        [meter.key_db, meter.dip]
    }

    fn draw_live(ui: &mut Ui, p: &DuckerParams, history: &History) {
        live_view(ui, p, history);
    }
}

/// The live view's height, and the width of its labels on the left.
const VIEW_HEIGHT: f32 = 118.0;
const GUTTER: f32 = 58.0;
/// The level strip shows the sidechain from here to 0 dB.
const FLOOR_DB: f32 = -60.0;
/// Below this the sidechain counts as silent.
const SILENT_DB: f32 = -90.0;
const NO_SIGNAL: &str =
    "No sidechain signal: choose a sidechain track for this effect in Music Maker";

/// The last seconds, newest on the right: above, the sidechain level (brighter where it is over
/// the threshold) and the threshold; below, the dip hanging from the top, the bottom being the
/// full depth.
fn live_view(ui: &mut Ui, p: &DuckerParams, history: &History) {
    let points = history.points();
    let size = vec2(ui.available_width(), VIEW_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.on_hover_text(
        "The last 2.5 seconds: the sidechain's level against the threshold above, and below \
         how far this sound dips",
    );
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(3), palette::WELL);
    let small = TextStyle::Small.resolve(ui.style());

    // Labels in a gutter on the left, as on an axis; the traces to the right of it.
    let inner = rect.shrink(6.0);
    let area = Rect::from_min_max(pos2(inner.left() + GUTTER, inner.top()), inner.max);
    let middle = area.center().y;
    let level = Rect::from_min_max(area.min, pos2(area.right(), middle - 4.0));
    let dip = Rect::from_min_max(pos2(area.left(), middle + 4.0), area.max);
    let step = area.width() / (POINTS - 1) as f32;
    let x_of = |i: usize| area.right() - (points.len() - 1 - i) as f32 * step;
    let level_y = |db: f32| {
        let above_floor = (db.clamp(FLOOR_DB, 0.0) - FLOOR_DB) / -FLOOR_DB;
        level.bottom() - level.height() * above_floor
    };
    let dip_y = |amount: f32| dip.top() + dip.height() * amount.clamp(0.0, 1.0);
    let threshold_y = level_y(p.threshold.value());

    let columns = |edges: &dyn Fn(f32, f32) -> (f32, f32)| {
        points
            .iter()
            .enumerate()
            .map(|(i, &[key_db, amount])| {
                let (top, bottom) = edges(level_y(key_db), dip_y(amount));
                (x_of(i), top, bottom)
            })
            .collect::<Vec<_>>()
    };
    let under = columns(&|y, _| (y.max(threshold_y), level.bottom()));
    fill(&painter, &under, palette::PANEL_EDGE);
    let over = columns(&|y, _| (y.min(threshold_y), threshold_y));
    fill(&painter, &over, palette::CONTROL_HOVER);
    let taken = columns(&|_, y| (dip.top(), y));
    fill(&painter, &taken, palette::SELECTION.gamma_multiply(0.6));
    painter.hline(
        level.x_range(),
        threshold_y,
        Stroke::new(1.0_f32, palette::ACCENT),
    );
    painter.hline(
        dip.x_range(),
        dip.top(),
        Stroke::new(1.0_f32, palette::PANEL_EDGE),
    );
    painter.hline(
        dip.x_range(),
        dip.bottom(),
        Stroke::new(1.0_f32, palette::PANEL),
    );
    if points.len() > 1 {
        let curve: Vec<Pos2> = (0..points.len())
            .map(|i| pos2(x_of(i), dip_y(points[i][1])))
            .collect();
        painter.line(curve, Stroke::new(1.5_f32, palette::ACCENT));
    }

    let gutter = area.left() - 6.0;
    let label = |y: f32, anchor: Align2, text: &str, color| {
        painter.text(pos2(gutter, y), anchor, text, small.clone(), color);
    };
    label(
        level.top(),
        Align2::RIGHT_TOP,
        "Sidechain",
        palette::TEXT_DIM,
    );
    let threshold_y = threshold_y.clamp(level.top() + small.size + 6.0, level.bottom());
    let threshold = format!("{}", p.threshold);
    label(
        threshold_y,
        Align2::RIGHT_CENTER,
        &threshold,
        palette::ACCENT,
    );
    label(dip.top(), Align2::RIGHT_TOP, "Dip", palette::TEXT_DIM);
    let depth = p.depth.value();
    let full_dip = if depth_is_silent(depth) {
        String::from("Silent")
    } else {
        format!("−{:.1} dB", format::round_to(depth, 1))
    };
    label(
        dip.bottom(),
        Align2::RIGHT_BOTTOM,
        &full_dip,
        palette::TEXT_DIM,
    );

    if points.iter().all(|&[key_db, _]| key_db < SILENT_DB) {
        let wrap = area.width() - 24.0;
        let text = painter.layout(NO_SIGNAL.to_owned(), small, palette::TEXT, wrap);
        let backing = Rect::from_center_size(area.center(), text.size() + vec2(12.0, 8.0));
        painter.rect_filled(backing, CornerRadius::same(3), palette::WELL);
        painter.galley(backing.min + vec2(6.0, 4.0), text, palette::TEXT);
    }
}

/// Fills between the tops and bottoms of `columns`, (x, top, bottom) from left to right.
fn fill(painter: &Painter, columns: &[(f32, f32, f32)], color: Color32) {
    let mut mesh = Mesh::default();
    for &(x, top, bottom) in columns {
        let next = mesh.vertices.len() as u32;
        mesh.colored_vertex(pos2(x, top), color);
        mesh.colored_vertex(pos2(x, bottom), color);
        if next >= 2 {
            mesh.add_triangle(next - 2, next - 1, next);
            mesh.add_triangle(next - 1, next, next + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
}
