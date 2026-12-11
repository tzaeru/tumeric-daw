use std::fs::File;
use std::io::{self, BufWriter};
use std::path::{Path, PathBuf};

use nih_plug::prelude::ParamSetter;
use plugin_ui::egui;
use plugin_ui::presets::{Preset, PresetParams};
use plugin_ui::testing::{Headless, Image};

use crate::chart::Svg;

/// The directory the pictures go to, `docs/img` by default.
pub struct Output {
    dir: PathBuf,
}

impl Output {
    pub fn new(dir: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        Ok(Self {
            dir: dir.canonicalize()?,
        })
    }

    pub fn svg(&self, name: &str, svg: Svg) -> io::Result<()> {
        let path = self.dir.join(name);
        std::fs::write(&path, svg.finish())?;
        report(&path);
        Ok(())
    }

    /// Renders an editor headlessly through `plugin_ui::testing` and saves it as a PNG.
    pub fn screenshot(
        &self,
        name: &str,
        size: (u32, u32),
        mut draw: impl FnMut(&egui::Context, &ParamSetter),
    ) -> io::Result<()> {
        let image = Headless::new(size.0, size.1).render(|ctx, setter| draw(ctx, setter));
        let path = self.dir.join(name);
        write_png(&path, &image)?;
        report(&path);
        Ok(())
    }
}

/// Parameters made by `params` from the factory preset `name`, which the preset bar then shows as
/// loaded.
pub fn factory_preset<P: PresetParams>(
    factory: Vec<Preset>,
    name: &str,
    params: impl FnOnce(&Preset) -> P,
) -> io::Result<P> {
    let preset = factory
        .into_iter()
        .find(|preset| preset.name == name)
        .ok_or_else(|| io::Error::other(format!("no factory preset {name}")))?;
    let params = params(&preset);
    params.preset_state().set(&preset.name, "");
    Ok(params)
}

fn write_png(path: &Path, image: &Image) -> io::Result<()> {
    let file = BufWriter::new(File::create(path)?);
    let mut encoder = png::Encoder::new(file, image.width as u32, image.height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    let data: Vec<u8> = image.pixels.iter().flatten().copied().collect();
    writer.write_image_data(&data).map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)
}

fn report(path: &Path) {
    let shown = std::env::current_dir()
        .ok()
        .and_then(|cwd| path.strip_prefix(cwd).ok().map(Path::to_path_buf))
        .unwrap_or_else(|| path.to_path_buf());
    println!("wrote {}", shown.display());
}
