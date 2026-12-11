//! Drives the widgets on a headless editor: gestures reach the host in begin/end pairs for the
//! right parameter.

use nih_plug::prelude::*;
use plugin_ui::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Vec2, pos2, vec2};
use plugin_ui::testing::{Call, Headless};
use plugin_ui::{Knob, Section, Selector, Toggle};

#[derive(Enum, Debug, PartialEq)]
enum Shape {
    Sine,
    Square,
    Noise,
}

struct Params {
    level: FloatParam,
    enabled: BoolParam,
    shape: EnumParam<Shape>,
}

struct Harness {
    editor: Headless,
    params: Params,
    /// Knob, toggle and selector rects from the last frame.
    rects: Vec<Rect>,
}

impl Harness {
    fn new() -> Self {
        let mut harness = Self {
            editor: Headless::new(400, 300),
            params: Params {
                level: FloatParam::new("Level", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 }),
                enabled: BoolParam::new("Enabled", false),
                shape: EnumParam::new("Shape", Shape::Sine),
            },
            rects: Vec::new(),
        };
        harness.frame(Vec::new());
        harness.editor.recorder.take();
        harness
    }

    fn frame(&mut self, events: Vec<Event>) {
        let params = &self.params;
        let mut rects = Vec::new();
        self.editor.frame(events, |ctx, setter| {
            egui::CentralPanel::default().show(ctx, |ui| {
                Section::new("Test")
                    .switch(&params.enabled, setter)
                    .show(ui, |ui| {
                        rects.push(ui.add(Knob::new(&params.level, setter)).rect);
                        rects.push(ui.add(Toggle::new(&params.enabled, setter)).rect);
                        rects.push(ui.add(Selector::new(&params.shape, setter)).rect);
                    });
            });
        });
        self.rects = rects;
    }

    fn calls(&self) -> Vec<Call> {
        self.editor.recorder.take()
    }

    fn click(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at), button(at, true)]);
        self.frame(vec![button(at, false)]);
    }

    /// Drags from the knob centre upwards by `distance` points in several moves.
    fn drag_knob_up(&mut self, distance: f32, modifiers: Modifiers) -> Vec<Call> {
        let start = self.rects[0].center();
        self.editor.modifiers = modifiers;
        self.frame(vec![Event::PointerMoved(start), button(start, true)]);
        for step in 1..=5 {
            let at = start - vec2(0.0, distance * step as f32 / 5.0);
            self.frame(vec![Event::PointerMoved(at)]);
        }
        self.frame(vec![button(start - vec2(0.0, distance), false)]);
        self.editor.modifiers = Modifiers::NONE;
        self.calls()
    }
}

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// Checks the calls form one gesture on `param` and returns the values it set.
fn single_gesture(calls: &[Call], param: ParamPtr) -> Vec<f32> {
    assert!(calls.len() >= 3, "{calls:?}");
    assert_eq!(calls.first(), Some(&Call::Begin(param)), "{calls:?}");
    assert_eq!(calls.last(), Some(&Call::End(param)), "{calls:?}");
    calls[1..calls.len() - 1]
        .iter()
        .map(|call| match call {
            Call::Set(target, value) if *target == param => *value,
            other => panic!("expected only sets inside the gesture, got {other:?}"),
        })
        .collect()
}

#[test]
fn every_change_reaches_the_host_as_one_gesture_on_its_parameter() {
    let mut harness = Harness::new();
    let level = harness.params.level.as_ptr();

    // Dragging a knob up raises the value; shift makes it ten times finer.
    let normal = harness.drag_knob_up(40.0, Modifiers::NONE);
    let normal = single_gesture(&normal, level);
    assert!(
        normal.windows(2).all(|pair| pair[1] > pair[0]),
        "{normal:?}"
    );
    assert!(*normal.last().unwrap() > 0.6, "{normal:?}");
    let fine = harness.drag_knob_up(40.0, Modifiers::SHIFT);
    let fine = single_gesture(&fine, level);
    let ratio = (normal.last().unwrap() - 0.5) / (fine.last().unwrap() - 0.5);
    assert!((ratio - 10.0).abs() < 0.5, "{normal:?} vs {fine:?}");

    // One wheel notch is one step.
    let centre = harness.rects[0].center();
    harness.frame(vec![Event::PointerMoved(centre)]);
    harness.frame(vec![Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: Vec2::new(0.0, 1.0),
        modifiers: Modifiers::NONE,
    }]);
    let calls = harness.calls();
    let values = single_gesture(&calls, level);
    assert_eq!(values.len(), 1);
    assert!(values[0] > 0.5);

    // The recorder cannot move a parameter, so the knob is still at its default: a
    // double-click reset sends nothing, and the two clicks do not open a gesture either.
    harness.click(centre);
    harness.click(centre);
    assert!(harness.calls().is_empty());

    // A toggle flips its bool.
    let at = harness.rects[1].center();
    harness.click(at);
    let calls = harness.calls();
    assert_eq!(
        single_gesture(&calls, harness.params.enabled.as_ptr()),
        [1.0]
    );

    // A selector's segments run left to right in variant order. Clicking the selected one
    // (Sine) sends nothing; clicking another sets it.
    let bar = harness.rects[2];
    harness.click(pos2(bar.left() + 4.0, bar.bottom() - 4.0));
    assert!(harness.calls().is_empty());
    harness.click(pos2(bar.right() - 4.0, bar.bottom() - 4.0));
    let calls = harness.calls();
    assert_eq!(single_gesture(&calls, harness.params.shape.as_ptr()), [1.0]);
}
