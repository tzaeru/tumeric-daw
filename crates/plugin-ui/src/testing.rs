//! Headless editor runs for tests: drive an editor without a host, record the parameter
//! gestures it sends, and render frames to images to check layout and looks.
//!
//! Rendering is a plain software rasteriser over egui's meshes. It is close to, not identical
//! with, what the OpenGL backend draws, which is enough to catch clipping, overlap and colour
//! mistakes.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use nih_plug::prelude::{GuiContext, ParamPtr, ParamSetter, PluginApi, PluginState};

use crate::egui::{
    self, Color32, Event, ImageData, Modifiers, Pos2, RawInput, Rect, TextureId, epaint, vec2,
};

/// A host-side parameter call made by a widget.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Call {
    Begin(ParamPtr),
    Set(ParamPtr, f32),
    End(ParamPtr),
}

/// A [`GuiContext`] that records parameter calls. It cannot change parameter values: nih-plug
/// only lets its wrappers do that, so widgets keep seeing the defaults.
#[derive(Default)]
pub struct Recorder {
    calls: Mutex<Vec<Call>>,
}

impl Recorder {
    /// Returns and forgets the calls made so far.
    pub fn take(&self) -> Vec<Call> {
        std::mem::take(&mut self.calls.lock().unwrap())
    }

    fn push(&self, call: Call) {
        self.calls.lock().unwrap().push(call);
    }
}

impl GuiContext for Recorder {
    fn plugin_api(&self) -> PluginApi {
        PluginApi::Clap
    }
    fn request_resize(&self) -> bool {
        false
    }
    unsafe fn raw_begin_set_parameter(&self, param: ParamPtr) {
        self.push(Call::Begin(param));
    }
    unsafe fn raw_set_parameter_normalized(&self, param: ParamPtr, normalized: f32) {
        self.push(Call::Set(param, normalized));
    }
    unsafe fn raw_end_set_parameter(&self, param: ParamPtr) {
        self.push(Call::End(param));
    }
    fn get_state(&self) -> PluginState {
        unimplemented!("headless editors have no plugin state")
    }
    fn set_state(&self, _state: PluginState) {}
}

/// An editor window without a host: themed egui context, fixed size, simulated time.
pub struct Headless {
    pub ctx: egui::Context,
    pub recorder: Arc<Recorder>,
    /// Modifier keys held during the next frames. egui reads them from the frame, not events.
    pub modifiers: Modifiers,
    size: egui::Vec2,
    time: f64,
    textures: HashMap<TextureId, Texture>,
}

impl Headless {
    /// A window of `width` x `height` logical pixels with the theme applied.
    pub fn new(width: u32, height: u32) -> Self {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        Self {
            ctx,
            recorder: Arc::new(Recorder::default()),
            modifiers: Modifiers::NONE,
            size: vec2(width as f32, height as f32),
            time: 0.0,
            textures: HashMap::new(),
        }
    }

    /// Runs one frame of `draw` with the given input events.
    pub fn frame(
        &mut self,
        events: Vec<Event>,
        mut draw: impl FnMut(&egui::Context, &ParamSetter),
    ) -> egui::FullOutput {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            modifiers: self.modifiers,
            events,
            ..Default::default()
        };
        let recorder: &dyn GuiContext = self.recorder.as_ref();
        let setter = ParamSetter::new(recorder);
        let output = self.ctx.run(input, |ctx| draw(ctx, &setter));
        for (id, delta) in &output.textures_delta.set {
            self.update_texture(*id, delta);
        }
        output
    }

    /// Runs a few frames so layout settles, then rasterises the last one.
    pub fn render(&mut self, mut draw: impl FnMut(&egui::Context, &ParamSetter)) -> Image {
        for _ in 0..2 {
            self.frame(Vec::new(), &mut draw);
        }
        let output = self.frame(Vec::new(), &mut draw);
        let primitives = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let mut canvas = Canvas::new(self.size.x as usize, self.size.y as usize);
        for primitive in &primitives {
            if let epaint::Primitive::Mesh(mesh) = &primitive.primitive {
                canvas.draw(
                    mesh,
                    primitive.clip_rect,
                    self.textures.get(&mesh.texture_id),
                );
            }
        }
        canvas.into_image()
    }

    fn update_texture(&mut self, id: TextureId, delta: &epaint::ImageDelta) {
        let (size, pixels): ([usize; 2], Vec<[f32; 4]>) = match &delta.image {
            ImageData::Color(image) => (image.size, image.pixels.iter().map(unit_rgba).collect()),
            ImageData::Font(image) => (
                image.size,
                image.srgba_pixels(None).map(|c| unit_rgba(&c)).collect(),
            ),
        };
        let patch = Texture {
            width: size[0],
            height: size[1],
            pixels,
        };
        match (delta.pos, self.textures.get_mut(&id)) {
            (Some([left, top]), Some(texture)) => texture.paste(&patch, left, top),
            _ => {
                self.textures.insert(id, patch);
            }
        }
    }
}

/// An 8-bit RGB picture.
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 3]>,
}

impl Image {
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        self.pixels[y * self.width + x]
    }

    /// Writes a binary PPM; convert with e.g. `magick in.ppm out.png`.
    pub fn write_ppm(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
        write!(file, "P6\n{} {}\n255\n", self.width, self.height)?;
        for pixel in &self.pixels {
            file.write_all(pixel)?;
        }
        file.flush()
    }
}

/// Premultiplied RGBA in 0..=1, in egui's gamma space.
fn unit_rgba(colour: &Color32) -> [f32; 4] {
    colour.to_array().map(|c| c as f32 / 255.0)
}

struct Texture {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

impl Texture {
    fn paste(&mut self, patch: &Texture, left: usize, top: usize) {
        for y in 0..patch.height.min(self.height.saturating_sub(top)) {
            for x in 0..patch.width.min(self.width.saturating_sub(left)) {
                self.pixels[(top + y) * self.width + left + x] = patch.pixels[y * patch.width + x];
            }
        }
    }

    fn sample(&self, uv: Pos2) -> [f32; 4] {
        let x = (uv.x * self.width as f32 - 0.5).clamp(0.0, self.width as f32 - 1.0);
        let y = (uv.y * self.height as f32 - 0.5).clamp(0.0, self.height as f32 - 1.0);
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(self.width - 1), (y0 + 1).min(self.height - 1));
        let (fx, fy) = (x.fract(), y.fract());
        let at = |x: usize, y: usize| self.pixels[y * self.width + x];
        let mut out = [0.0; 4];
        for (channel, value) in out.iter_mut().enumerate() {
            let top = at(x0, y0)[channel] * (1.0 - fx) + at(x1, y0)[channel] * fx;
            let bottom = at(x0, y1)[channel] * (1.0 - fx) + at(x1, y1)[channel] * fx;
            *value = top * (1.0 - fy) + bottom * fy;
        }
        out
    }
}

struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![[0.0, 0.0, 0.0, 1.0]; width * height],
        }
    }

    fn draw(&mut self, mesh: &epaint::Mesh, clip: Rect, texture: Option<&Texture>) {
        let clip = clip.intersect(Rect::from_min_size(
            Pos2::ZERO,
            vec2(self.width as f32, self.height as f32),
        ));
        if clip.is_negative() {
            return;
        }
        for triangle in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| &mesh.vertices[triangle[i] as usize]);
            let area = edge(a.pos, b.pos, c.pos);
            if area.abs() < 1e-6 {
                continue;
            }
            let bounds = Rect::from_points(&[a.pos, b.pos, c.pos]).intersect(clip);
            if bounds.is_negative() {
                continue;
            }
            for y in bounds.top().floor() as usize..bounds.bottom().ceil() as usize {
                for x in bounds.left().floor() as usize..bounds.right().ceil() as usize {
                    let p = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
                    if !clip.contains(p) {
                        continue;
                    }
                    let weights = [
                        edge(b.pos, c.pos, p),
                        edge(c.pos, a.pos, p),
                        edge(a.pos, b.pos, p),
                    ]
                    .map(|w| w / area);
                    if weights.iter().any(|&w| w < 0.0) {
                        continue;
                    }
                    let mix = |f: &dyn Fn(&epaint::Vertex) -> f32| {
                        weights[0] * f(a) + weights[1] * f(b) + weights[2] * f(c)
                    };
                    let uv = Pos2::new(mix(&|v| v.uv.x), mix(&|v| v.uv.y));
                    let texel = texture.map_or([1.0; 4], |t| t.sample(uv));
                    let source: [f32; 4] = std::array::from_fn(|channel| {
                        mix(&|v| v.color.to_array()[channel] as f32 / 255.0) * texel[channel]
                    });
                    let target = &mut self.pixels[y * self.width + x];
                    for channel in 0..4 {
                        target[channel] = source[channel] + target[channel] * (1.0 - source[3]);
                    }
                }
            }
        }
    }

    fn into_image(self) -> Image {
        let pixels = self
            .pixels
            .iter()
            .map(|p| [0, 1, 2].map(|c| (p[c].clamp(0.0, 1.0) * 255.0).round() as u8))
            .collect();
        Image {
            width: self.width,
            height: self.height,
            pixels,
        }
    }
}

/// Twice the signed area of the triangle (a, b, p).
fn edge(a: Pos2, b: Pos2, p: Pos2) -> f32 {
    (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)
}
