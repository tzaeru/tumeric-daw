//! Hand-written SVG charts. Each file carries its own `<style>`, including a dark variant, so it
//! themes itself inside an `<img>` and works from `file://`.
//!
//! Colours come from the Tumeric 256 palette, matching `docs/style.css`. Series
//! classes: `input` (neutral), `output` (accent), `ref` (reference lines) and `r0`..`r3`, an
//! ordinal ramp for ordered series such as cutoffs (low to high).

use std::fmt::Write;

use analysis::to_db;

const STYLE: &str = "
svg { font-family: system-ui, -apple-system, 'Segoe UI', Roboto, 'Noto Sans', sans-serif; font-size: 12px; }
.bg { fill: #f2e1c1; }
.grid { stroke: #cab99d; stroke-width: 1; }
.axis { stroke: #a28960; stroke-width: 1; }
.band { fill: #cab99d; fill-opacity: 0.35; }
text { fill: #3e2616; }
.muted { fill: #73553d; }
.title { font-weight: 600; }
.small { font-size: 11px; }
.big { font-size: 22px; }
.line { fill: none; stroke-width: 2; stroke-linejoin: round; stroke-linecap: round; }
.thin { stroke-width: 1.25; }
.ring { stroke: #f2e1c1; stroke-width: 2; }
.hollow { fill: none; stroke-width: 1.5; }
.input { stroke: #7a7069; } .input-fill { fill: #7a7069; }
.output { stroke: #b25826; } .output-fill { fill: #b25826; }
.ref { stroke: #a28960; }
.r0 { stroke: #d08646; } .r0-fill { fill: #d08646; }
.r1 { stroke: #b25826; } .r1-fill { fill: #b25826; }
.r2 { stroke: #964a22; } .r2-fill { fill: #964a22; }
.r3 { stroke: #69341b; } .r3-fill { fill: #69341b; }
@media (prefers-color-scheme: dark) {
  .bg { fill: #372318; }
  .grid { stroke: #5c3a20; }
  .axis { stroke: #957049; }
  .band { fill: #704a2a; fill-opacity: 0.25; }
  text { fill: #f0dcb9; }
  .muted { fill: #c0a270; }
  .ring { stroke: #372318; }
  .input { stroke: #8d847c; } .input-fill { fill: #8d847c; }
  .output { stroke: #da9b34; } .output-fill { fill: #da9b34; }
  .ref { stroke: #957049; }
  .r0 { stroke: #a96125; } .r0-fill { fill: #a96125; }
  .r1 { stroke: #b8832e; } .r1-fill { fill: #b8832e; }
  .r2 { stroke: #da9b34; } .r2-fill { fill: #da9b34; }
  .r3 { stroke: #e7bd76; } .r3-fill { fill: #e7bd76; }
}
";

/// The ordinal ramp's classes, lowest value first.
pub const RAMP: [&str; 4] = ["r0", "r1", "r2", "r3"];

/// A rectangle in SVG pixels.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Frame {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn centre_x(&self) -> f32 {
        self.x + self.width / 2.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    Linear,
    Log,
}

/// One axis of a plot: its range, scale and labelled ticks (each tick also draws a grid line).
#[derive(Clone, Debug)]
pub struct Axis {
    min: f32,
    max: f32,
    scale: Scale,
    ticks: Vec<(f32, String)>,
    title: String,
}

impl Axis {
    pub fn linear(min: f32, max: f32) -> Self {
        Self::new(min, max, Scale::Linear)
    }

    pub fn log(min: f32, max: f32) -> Self {
        Self::new(min, max, Scale::Log)
    }

    fn new(min: f32, max: f32, scale: Scale) -> Self {
        Self {
            min,
            max,
            scale,
            ticks: Vec::new(),
            title: String::new(),
        }
    }

    pub fn ticks<S: Into<String>>(mut self, ticks: impl IntoIterator<Item = (f32, S)>) -> Self {
        self.ticks = ticks.into_iter().map(|(v, s)| (v, s.into())).collect();
        self
    }

    pub fn title(mut self, title: &str) -> Self {
        self.title = title.to_owned();
        self
    }

    /// Position of `value` along the axis, 0 at `min` and 1 at `max`.
    fn fraction(&self, value: f32) -> f32 {
        match self.scale {
            Scale::Linear => (value - self.min) / (self.max - self.min),
            Scale::Log => (value / self.min).ln() / (self.max / self.min).ln(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Anchor {
    Start,
    Middle,
    End,
}

impl Anchor {
    fn as_str(self) -> &'static str {
        match self {
            Anchor::Start => "start",
            Anchor::Middle => "middle",
            Anchor::End => "end",
        }
    }
}

/// A legend glyph in a series class.
#[derive(Clone, Copy, Debug)]
pub enum Key<'a> {
    Line(&'a str),
    Ring(&'a str),
    Dot(&'a str),
}

/// A self-contained SVG document under construction.
pub struct Svg {
    width: f32,
    height: f32,
    title: String,
    body: String,
    clips: usize,
}

impl Svg {
    /// `title` is the accessible name; captions belong in the page.
    pub fn new(width: f32, height: f32, title: &str) -> Self {
        Self {
            width,
            height,
            title: title.to_owned(),
            body: String::new(),
            clips: 0,
        }
    }

    pub fn text(&mut self, x: f32, y: f32, text: &str, class: &str, anchor: Anchor) {
        let _ = writeln!(
            self.body,
            r#"<text x="{}" y="{}" class="{class}" text-anchor="{}">{}</text>"#,
            num(x),
            num(y),
            anchor.as_str(),
            escape(text)
        );
    }

    /// A straight line in SVG pixels.
    fn line(&mut self, (x1, y1): (f32, f32), (x2, y2): (f32, f32), class: &str) {
        let _ = writeln!(
            self.body,
            r#"<line x1="{}" y1="{}" x2="{}" y2="{}" class="{class}"/>"#,
            num(x1),
            num(y1),
            num(x2),
            num(y2)
        );
    }

    fn circle(&mut self, (x, y): (f32, f32), radius: f32, class: &str) {
        let _ = writeln!(
            self.body,
            r#"<circle cx="{}" cy="{}" r="{}" class="{class}"/>"#,
            num(x),
            num(y),
            num(radius)
        );
    }

    /// A row of legend entries, each a short line in the series class and its label.
    pub fn legend(&mut self, x: f32, y: f32, entries: &[(&str, &str)]) {
        let keys: Vec<(Key, &str)> = entries
            .iter()
            .map(|&(class, label)| (Key::Line(class), label))
            .collect();
        self.legend_keys(x, y, &keys);
    }

    /// A row of legend entries with their glyphs.
    pub fn legend_keys(&mut self, x: f32, y: f32, entries: &[(Key, &str)]) {
        let mut left = x;
        for &(key, label) in entries {
            match key {
                Key::Line(class) => {
                    let class = format!("line {class}");
                    self.line((left, y - 4.0), (left + 18.0, y - 4.0), &class);
                }
                Key::Ring(class) => {
                    self.circle((left + 9.0, y - 4.0), 4.0, &format!("hollow {class}"))
                }
                Key::Dot(class) => {
                    self.circle((left + 9.0, y - 4.0), 4.0, &format!("{class}-fill ring"))
                }
            }
            self.text(left + 24.0, y, label, "", Anchor::Start);
            left += 24.0 + 7.0 * label.chars().count() as f32 + 22.0;
        }
    }

    /// Draws the grid, ticks and axis titles for a plot in `frame` and returns a handle for
    /// drawing data in axis units, clipped to the frame.
    pub fn plot(&mut self, frame: Frame, x: Axis, y: Axis) -> Plot<'_> {
        let id = format!("clip{}", self.clips);
        self.clips += 1;
        let _ = writeln!(
            self.body,
            r#"<clipPath id="{id}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath>"#,
            num(frame.x - 4.0),
            num(frame.y - 4.0),
            num(frame.width + 8.0),
            num(frame.height + 8.0)
        );
        let plot = Plot {
            svg: self,
            frame,
            x,
            y,
            clip: id,
        };
        plot.draw_axes()
    }

    pub fn finish(self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" role="img">"#,
            w = num(self.width),
            h = num(self.height)
        );
        let _ = writeln!(out, "<title>{}</title>", escape(&self.title));
        let _ = writeln!(out, "<style>{STYLE}</style>");
        let _ = writeln!(
            out,
            r#"<rect class="bg" width="{}" height="{}" rx="6"/>"#,
            num(self.width),
            num(self.height)
        );
        out.push_str(&self.body);
        out.push_str("</svg>\n");
        out
    }
}

/// Draws data inside one plot frame. Coordinates are in axis units.
pub struct Plot<'a> {
    svg: &'a mut Svg,
    frame: Frame,
    x: Axis,
    y: Axis,
    clip: String,
}

impl Plot<'_> {
    pub fn x_px(&self, value: f32) -> f32 {
        self.frame.x + self.x.fraction(value) * self.frame.width
    }

    pub fn y_px(&self, value: f32) -> f32 {
        self.frame.bottom() - self.y.fraction(value) * self.frame.height
    }

    fn draw_axes(self) -> Self {
        const LABEL: &str = "muted small";
        let f = self.frame;
        for (value, label) in &self.x.ticks {
            let x = self.x_px(*value);
            self.svg.line((x, f.y), (x, f.bottom()), "grid");
            if !label.is_empty() {
                self.svg
                    .text(x, f.bottom() + 15.0, label, LABEL, Anchor::Middle);
            }
        }
        for (value, label) in &self.y.ticks {
            let y = self.y_px(*value);
            self.svg.line((f.x, y), (f.right(), y), "grid");
            if !label.is_empty() {
                self.svg.text(f.x - 6.0, y + 4.0, label, LABEL, Anchor::End);
            }
        }
        if !self.x.title.is_empty() {
            let y = f.bottom() + 32.0;
            self.svg
                .text(f.centre_x(), y, &self.x.title, LABEL, Anchor::Middle);
        }
        if !self.y.title.is_empty() {
            self.svg
                .text(f.x, f.y - 8.0, &self.y.title, LABEL, Anchor::Start);
        }
        self
    }

    /// A panel title above the frame, right-aligned so it clears the y-axis title.
    pub fn title(&mut self, text: &str) {
        let (x, y) = (self.frame.right(), self.frame.y - 8.0);
        self.svg.text(x, y, text, "title", Anchor::End);
    }

    /// A panel title above the frame's left edge, for plots without a y-axis title.
    pub fn title_left(&mut self, text: &str) {
        let (x, y) = (self.frame.x, self.frame.y - 8.0);
        self.svg.text(x, y, text, "title", Anchor::Start);
    }

    /// A horizontal line across the frame at `y`, e.g. a zero line or a -3 dB marker.
    pub fn hline(&mut self, y: f32, class: &str) {
        let y = self.y_px(y);
        self.svg
            .line((self.frame.x, y), (self.frame.right(), y), class);
    }

    /// Shades every other span between consecutive `edges` on the x axis.
    pub fn bands(&mut self, edges: &[f32]) {
        for pair in edges.chunks(2).filter(|p| p.len() == 2) {
            let (x0, x1) = (self.x_px(pair[0]), self.x_px(pair[1]));
            let _ = writeln!(
                self.svg.body,
                r#"<rect x="{}" y="{}" width="{}" height="{}" class="band"/>"#,
                num(x0),
                num(self.frame.y),
                num(x1 - x0),
                num(self.frame.height)
            );
        }
    }

    /// A polyline through `points`, clipped to the frame. `class` picks the series colour.
    /// Points that would move the line by less than a tenth of a pixel are left out.
    pub fn line(&mut self, points: impl IntoIterator<Item = (f32, f32)>, class: &str) {
        let pixels: Vec<(f32, f32)> = points
            .into_iter()
            .map(|(x, y)| (self.x_px(x), self.y_px(y)))
            .collect();
        let mut path = String::new();
        for (x, y) in thinned(&pixels, 0.1) {
            let _ = write!(path, "{},{} ", num(x), num(y));
        }
        let _ = writeln!(
            self.svg.body,
            r#"<polyline points="{}" class="line {class}" clip-path="url(#{})"/>"#,
            path.trim_end(),
            self.clip
        );
    }

    /// Filled dots with a ring in the surface colour so they stay legible on top of lines.
    pub fn dots(&mut self, points: impl IntoIterator<Item = (f32, f32)>, class: &str, radius: f32) {
        let class = format!("{class}-fill ring");
        for (x, y) in points {
            let at = (self.x_px(x), self.y_px(y));
            self.svg.circle(at, radius, &class);
        }
    }

    /// Lollipops from zero to each value, with dots of `radius` (0 for none).
    pub fn stems(&mut self, points: &[(f32, f32)], class: &str, radius: f32) {
        for &(x, y) in points {
            let px = num(self.x_px(x));
            let _ = writeln!(
                self.svg.body,
                r#"<line x1="{px}" y1="{}" x2="{px}" y2="{}" class="line {class}" clip-path="url(#{})"/>"#,
                num(self.y_px(0.0)),
                num(self.y_px(y)),
                self.clip
            );
        }
        if radius > 0.0 {
            self.dots(points.iter().copied(), class, radius);
        }
    }

    /// Stems rising from `floor` to each value, without dots.
    pub fn stems_from(&mut self, floor: f32, points: &[(f32, f32)], class: &str) {
        for &(x, y) in points {
            self.line([(x, floor), (x, y)], class);
        }
    }

    /// Short horizontal marks centred on each point, e.g. expected values beside measured stems.
    pub fn marks(&mut self, points: &[(f32, f32)], class: &str, half_width: f32) {
        let class = format!("line {class}");
        for &(x, y) in points {
            let (px, py) = (self.x_px(x), self.y_px(y));
            self.svg
                .line((px - half_width, py), (px + half_width, py), &class);
        }
    }

    /// Hollow circles, e.g. a second set of expected values.
    pub fn rings(&mut self, points: &[(f32, f32)], class: &str, radius: f32) {
        let class = format!("hollow {class}");
        for &(x, y) in points {
            let at = (self.x_px(x), self.y_px(y));
            self.svg.circle(at, radius, &class);
        }
    }

    /// A horizontal bar from `x0` to `x1` centred on `y`, `height` pixels tall: a note in a
    /// piano roll.
    pub fn span(&mut self, x0: f32, x1: f32, y: f32, height: f32, class: &str) {
        let (left, right) = (self.x_px(x0), self.x_px(x1));
        let _ = writeln!(
            self.svg.body,
            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="2" class="{class}-fill"/>"#,
            num(left),
            num(self.y_px(y) - height / 2.0),
            num((right - left).max(1.0)),
            num(height)
        );
    }

    /// A vertical line through the frame at `x`.
    pub fn vline(&mut self, x: f32, class: &str) {
        let x = self.x_px(x);
        self.svg
            .line((x, self.frame.y), (x, self.frame.bottom()), class);
    }

    /// Text at a data point, shifted by `offset` pixels.
    pub fn label(
        &mut self,
        at: (f32, f32),
        offset: (f32, f32),
        text: &str,
        class: &str,
        anchor: Anchor,
    ) {
        let (x, y) = (self.x_px(at.0) + offset.0, self.y_px(at.1) + offset.1);
        self.svg.text(x, y, text, class, anchor);
    }
}

/// Ticks labelled as signed decibels: "+12", "0", "−12".
pub fn db_ticks(values: &[f32]) -> Vec<(f32, String)> {
    let label = |v: f32| match v {
        v if v > 0.0 => format!("+{v}"),
        v if v < 0.0 => format!("−{}", -v),
        _ => "0".to_owned(),
    };
    values.iter().map(|&v| (v, label(v))).collect()
}

/// Ticks every `step` seconds from 0 to `to`, labelled with one decimal.
pub fn seconds_ticks(to: f32, step: f32) -> Vec<(f32, String)> {
    let count = (to / step).round() as usize;
    (0..=count)
        .map(|i| {
            let t = i as f32 * step;
            (t, format!("{t:.1}"))
        })
        .collect()
}

/// Ticks for the harmonics 1..=`count`, labelled at 1 and every `every`.
pub fn harmonic_ticks(count: usize, every: usize) -> Vec<(f32, String)> {
    (1..=count)
        .map(|n| {
            let label = if n == 1 || n % every == 0 {
                n.to_string()
            } else {
                String::new()
            };
            (n as f32, label)
        })
        .collect()
}

/// 20 Hz to 20 kHz on a log scale, with the axis title and the "20" label when `labelled`.
pub fn frequency_axis(labelled: bool) -> Axis {
    let axis = Axis::log(20.0, 20_000.0).ticks([
        (20.0, if labelled { "20" } else { "" }),
        (100.0, "100"),
        (1_000.0, "1k"),
        (10_000.0, "10k"),
    ]);
    if labelled {
        axis.title("frequency (Hz)")
    } else {
        axis
    }
}

/// A measured envelope, `levels` being (time, peak level), on a linear panel above a decibel
/// panel, with a line where each of `stages` (start, end, name) begins and the last ends, and
/// the stage names over the linear panel. `annotate` adds to the decibel panel.
pub fn envelope_chart(
    title: &str,
    levels: &[(f32, f32)],
    stages: &[(f32, f32, &str)],
    level_ticks: &[(f32, &str)],
    db_values: &[f32],
    annotate: impl FnOnce(&mut Plot),
) -> Svg {
    const SECONDS: f32 = 1.25;
    let mut svg = Svg::new(720.0, 410.0, title);
    let y = Axis::linear(0.0, 1.0)
        .ticks(level_ticks.iter().copied())
        .title("level");
    let mut plot = envelope_panel(&mut svg, 0, Axis::linear(0.0, SECONDS), y, stages);
    for &(start, end, name) in stages {
        let at = ((start + end) / 2.0, 1.0);
        plot.label(at, (0.0, -22.0), name, "muted small", Anchor::Middle);
    }
    plot.line(levels.iter().copied(), "output");

    let decibels = levels
        .iter()
        .map(|&(t, level)| (t, if level > 0.0 { to_db(level) } else { -200.0 }));
    let x = Axis::linear(0.0, SECONDS).title("seconds");
    let y = Axis::linear(-80.0, 0.0)
        .ticks(db_ticks(db_values))
        .title("dB");
    let mut plot = envelope_panel(&mut svg, 1, x, y, stages);
    annotate(&mut plot);
    plot.line(decibels, "output");
    svg
}

fn envelope_panel<'a>(
    svg: &'a mut Svg,
    index: usize,
    x: Axis,
    y: Axis,
    stages: &[(f32, f32, &str)],
) -> Plot<'a> {
    let frame = Frame::new(56.0, 58.0 + index as f32 * 170.0, 648.0, 120.0);
    let mut plot = svg.plot(frame, x.ticks(seconds_ticks(1.2, 0.2)), y);
    for (start, _, _) in stages.iter().skip(1) {
        plot.vline(*start, "axis");
    }
    plot.vline(stages.last().map_or(0.0, |stage| stage.1), "axis");
    plot
}

/// The points of a polyline that shape it: each point left out lies within `tolerance` of the
/// line through the points kept (Ramer-Douglas-Peucker). Charts sample their curves far more
/// finely than a pixel, so most points go.
fn thinned(points: &[(f32, f32)], tolerance: f32) -> Vec<(f32, f32)> {
    let finite = points.iter().all(|(x, y)| x.is_finite() && y.is_finite());
    if points.len() < 3 || !finite {
        return points.to_vec();
    }
    let last = points.len() - 1;
    let mut kept = vec![false; points.len()];
    (kept[0], kept[last]) = (true, true);
    let mut spans = vec![(0, last)];
    while let Some((start, end)) = spans.pop() {
        let farthest = (start + 1..end)
            .map(|index| {
                let distance = distance_to_segment(points[index], points[start], points[end]);
                (index, distance)
            })
            .filter(|(_, distance)| *distance > tolerance)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((index, _)) = farthest {
            kept[index] = true;
            spans.push((start, index));
            spans.push((index, end));
        }
    }
    points
        .iter()
        .zip(kept)
        .filter_map(|(point, kept)| kept.then_some(*point))
        .collect()
}

fn distance_to_segment(point: (f32, f32), start: (f32, f32), end: (f32, f32)) -> f32 {
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let length_squared = dx * dx + dy * dy;
    let along = if length_squared > 0.0 {
        (((point.0 - start.0) * dx + (point.1 - start.1) * dy) / length_squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let nearest = (start.0 + along * dx, start.1 + along * dy);
    (point.0 - nearest.0).hypot(point.1 - nearest.1)
}

/// Formats a coordinate with one decimal, so output is stable and compact.
fn num(value: f32) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if rounded == rounded.trunc() {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded:.1}")
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
