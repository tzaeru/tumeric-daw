//! Scripted input for driving the real app in automated runs (`--script FILE`), since
//! synthetic X11 input does not reach the window on every desktop. Each line is one step;
//! coordinates are egui points.
//!
//! ```text
//! wait 0.5               # seconds
//! click 400 300          # also: click X Y right, dblclick X Y
//! down 400 300 / up 400 300 / move 400 300
//! drag 100 200 300 200   # press, move in steps, release (add "right" for the right button)
//! key Space / key ctrl+S / keydown Z / keyup Z
//! type some text
//! drop /path/to/set.als  # drops a file on the window
//! shot name              # prints "SHOT name" and pauses, for an external screenshot
//! state                  # prints a summary of the song, meters and selection
//! quit
//! ```

use eframe::egui::{DroppedFile, Event, Key, Modifiers, PointerButton, Pos2, RawInput, pos2};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Wait(f32),
    Move(Pos2),
    Button {
        pos: Pos2,
        button: PointerButton,
        pressed: bool,
    },
    Key {
        key: Key,
        pressed: bool,
        modifiers: Modifiers,
    },
    Text(String),
    /// A file dropped on the window.
    Drop(PathBuf),
    Shot(String),
    State(String),
    Quit,
}

/// Seconds between the frames of a drag or click.
const FRAME: f32 = 0.04;

fn button(word: Option<&&str>) -> PointerButton {
    match word {
        Some(&"right") => PointerButton::Secondary,
        _ => PointerButton::Primary,
    }
}

/// `step`, then a frame's wait.
fn framed(steps: &mut Vec<Step>, step: Step) {
    steps.push(step);
    steps.push(Step::Wait(FRAME));
}

/// A press or release of `button` at `pos`, then a frame's wait.
fn framed_button(steps: &mut Vec<Step>, pos: Pos2, button: PointerButton, pressed: bool) {
    let step = Step::Button {
        pos,
        button,
        pressed,
    };
    framed(steps, step);
}

fn parse_key(spec: &str) -> Result<(Key, Modifiers), String> {
    let mut modifiers = Modifiers::NONE;
    let mut parts: Vec<&str> = spec.split('+').collect();
    let name = parts.pop().unwrap_or_default();
    for part in parts {
        match part.to_lowercase().as_str() {
            "ctrl" => {
                modifiers.ctrl = true;
                modifiers.command = true;
            }
            "shift" => modifiers.shift = true,
            "alt" => modifiers.alt = true,
            other => return Err(format!("unknown modifier {other:?}")),
        }
    }
    let key = Key::from_name(name).ok_or_else(|| format!("unknown key {name:?}"))?;
    Ok((key, modifiers))
}

/// Parses a script into steps.
pub fn parse(script: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for (number, line) in script.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = number + 1;
        let float = |i: usize| -> Result<f32, String> {
            words
                .get(i)
                .and_then(|w| w.parse().ok())
                .ok_or_else(|| format!("line {number}: expected a number in {line:?}"))
        };
        let point = |i: usize| -> Result<Pos2, String> { Ok(pos2(float(i)?, float(i + 1)?)) };
        match words[0] {
            "wait" => steps.push(Step::Wait(float(1)?)),
            "move" => steps.push(Step::Move(point(1)?)),
            "down" | "up" => {
                let pos = point(1)?;
                steps.push(Step::Move(pos));
                framed_button(&mut steps, pos, button(words.get(3)), words[0] == "down");
            }
            "click" | "dblclick" => {
                let pos = point(1)?;
                let button = button(words.get(3));
                steps.push(Step::Move(pos));
                // Hover first: menus and popups react to a pointer that has settled.
                steps.push(Step::Wait(0.25));
                let times = if words[0] == "dblclick" { 2 } else { 1 };
                for _ in 0..times {
                    for pressed in [true, false] {
                        framed_button(&mut steps, pos, button, pressed);
                    }
                }
            }
            "drag" => {
                let (from, to) = (point(1)?, point(3)?);
                let button = button(words.get(5));
                framed(&mut steps, Step::Move(from));
                framed_button(&mut steps, from, button, true);
                for i in 1..=10 {
                    let pos = from + (to - from) * (i as f32 / 10.0);
                    framed(&mut steps, Step::Move(pos));
                }
                framed_button(&mut steps, to, button, false);
            }
            "key" | "keydown" | "keyup" => {
                let spec = words
                    .get(1)
                    .ok_or_else(|| format!("line {number}: which key?"))?;
                let (key, modifiers) =
                    parse_key(spec).map_err(|e| format!("line {number}: {e}"))?;
                let presses: &[bool] = match words[0] {
                    "keydown" => &[true],
                    "keyup" => &[false],
                    _ => &[true, false],
                };
                for &pressed in presses {
                    framed(
                        &mut steps,
                        Step::Key {
                            key,
                            pressed,
                            modifiers,
                        },
                    );
                }
            }
            "type" => {
                let text = line.strip_prefix("type").unwrap_or("").trim_start();
                framed(&mut steps, Step::Text(text.to_owned()));
            }
            "drop" => {
                let path = line.strip_prefix("drop").unwrap_or("").trim();
                framed(&mut steps, Step::Drop(PathBuf::from(path)));
            }
            "shot" => steps.push(Step::Shot(words.get(1).unwrap_or(&"shot").to_string())),
            "state" => steps.push(Step::State(words[1..].join(" "))),
            "quit" => steps.push(Step::Quit),
            other => return Err(format!("line {number}: unknown command {other:?}")),
        }
    }
    Ok(steps)
}

/// What the app should do besides injecting input.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    State(String),
    Quit,
}

/// Plays a script back, a step or a wait per frame.
pub struct Runner {
    steps: Vec<Step>,
    next: usize,
    resume: Instant,
    pointer: Pos2,
    held_modifiers: Modifiers,
    frames: u64,
    trace: bool,
}

impl Runner {
    pub fn new(steps: Vec<Step>) -> Self {
        Self {
            steps,
            next: 0,
            // Let the window settle and the engine load plugins first.
            resume: Instant::now() + Duration::from_secs_f32(1.5),
            pointer: Pos2::ZERO,
            held_modifiers: Modifiers::NONE,
            frames: 0,
            trace: std::env::var_os("MUSIC_MAKER_TRACE").is_some(),
        }
    }

    pub fn finished(&self) -> bool {
        self.next >= self.steps.len()
    }

    /// Injects this frame's events into `input`; returns requests for the app.
    pub fn feed(&mut self, input: &mut RawInput) -> Vec<Request> {
        self.frames += 1;
        let mut requests = Vec::new();
        // Real input (the desktop's pointer entering or leaving, stray keys) would interleave
        // with the script, so only scripted input gets through.
        input.events.retain(|e| {
            !matches!(
                e,
                Event::PointerMoved(_)
                    | Event::MouseMoved(_)
                    | Event::PointerButton { .. }
                    | Event::PointerGone
                    | Event::MouseWheel { .. }
                    | Event::Key { .. }
                    | Event::Text(_)
                    | Event::Touch { .. }
            )
        });
        input.modifiers = Modifiers::NONE;
        input.focused = true;
        if let Some(viewport) = input.viewports.get_mut(&input.viewport_id) {
            viewport.focused = Some(true);
        }
        let now = Instant::now();
        while now >= self.resume && !self.finished() {
            let step = self.steps[self.next].clone();
            self.next += 1;
            if self.trace {
                println!("TRACE frame {} {step:?}", self.frames);
            }
            match step {
                Step::Wait(seconds) => {
                    self.resume = now + Duration::from_secs_f32(seconds);
                }
                Step::Move(pos) => {
                    self.pointer = pos;
                    input.events.push(Event::PointerMoved(pos));
                    // One pointer event per frame, so egui sees each position.
                    self.resume = now;
                    break;
                }
                Step::Button {
                    pos,
                    button,
                    pressed,
                } => {
                    self.pointer = pos;
                    input.events.push(Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: self.held_modifiers,
                    });
                    break;
                }
                Step::Key {
                    key,
                    pressed,
                    modifiers,
                } => {
                    self.held_modifiers = if pressed { modifiers } else { Modifiers::NONE };
                    input.modifiers = modifiers;
                    input.events.push(Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed,
                        repeat: false,
                        modifiers,
                    });
                    break;
                }
                Step::Text(text) => {
                    input.events.push(Event::Text(text));
                    break;
                }
                Step::Drop(path) => {
                    input.dropped_files.push(DroppedFile {
                        path: Some(path),
                        ..DroppedFile::default()
                    });
                    break;
                }
                Step::Shot(name) => {
                    println!("SHOT {name}");
                    let _ = std::io::stdout().flush();
                    self.resume = now + Duration::from_secs_f32(1.2);
                }
                Step::State(label) => requests.push(Request::State(label)),
                Step::Quit => requests.push(Request::Quit),
            }
        }
        if self.held_modifiers != Modifiers::NONE {
            input.modifiers = self.held_modifiers;
        }
        requests
    }
}
