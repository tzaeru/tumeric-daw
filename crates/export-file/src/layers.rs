//! A layered export, for music the game fades layer by layer: a file per layer of the song
//! (`town-main.ogg`, `town-drums.ogg`), each holding only the tracks of that layer
//! ([`song::Track::layer_name`]), all as long as each other and looping alike, and a Godot
//! `AudioStreamSynchronized` resource (`town.tres`) that plays them in step:
//!
//! ```text
//! [gd_resource type="AudioStreamSynchronized" format=3]
//!
//! [ext_resource type="AudioStream" path="res://music/town-main.ogg" id="1_main"]
//! [ext_resource type="AudioStream" path="res://music/town-drums.ogg" id="2_drums"]
//!
//! [resource]
//! stream_count = 2
//! stream_0/stream = ExtResource("1_main")
//! stream_0/volume = 0.0
//! stream_1/stream = ExtResource("2_drums")
//! stream_1/volume = 0.0
//! ```
//!
//! This is the text Godot 4.7.2 itself saves for such a resource. The game names a layer by
//! its file: `town-drums` without `town-`. Rewriting the resource keeps the `uid` Godot gave
//! it.

use crate::format::ExportFormat;
use crate::godot_import::godot_project;
use crate::write::{Written, write_export, write_through_part};
use anyhow::{Context, Result, anyhow};
use engine::offline::{LoopExport, RenderOptions, render_export};
use song::Song;
use std::path::{Path, PathBuf};

/// What a layered export wrote: the resource, and each layer with its file.
#[derive(Clone, Debug, PartialEq)]
pub struct LayersWritten {
    pub resource: PathBuf,
    pub layers: Vec<(String, Written)>,
}

/// The file of `layer` beside `resource`: `town-drums.ogg` for `town.tres`.
pub fn layer_path(resource: &Path, layer: &str, format: ExportFormat) -> PathBuf {
    let stem = resource.file_stem().unwrap_or_default().to_string_lossy();
    resource.with_file_name(format!("{stem}-{layer}.{}", format.extension()))
}

/// `song` with only the tracks of `layer` heard. The others are muted rather than left out,
/// so every plugin still runs, and a sidechain before a fader still hears its track.
pub fn layer_song(song: &Song, layer: &str) -> Song {
    let mut song = song.clone();
    for track in &mut song.tracks {
        track.mute |= track.layer_name() != layer;
    }
    song
}

/// Renders each layer of `song` as `looping` asks and writes it beside `resource` as `format`
/// (see [`layer_path`] and [`write_export`]), then the resource. Layers are rendered first,
/// so a failed or cancelled render writes nothing; renders that end on their tails are padded
/// with silence to the longest. `options.progress` follows each render
/// ([`start_layer`](engine::offline::RenderProgress::start_layer)) and the writing.
///
/// Refused outside a Godot project, since the resource names its files by `res://` paths.
pub fn export_layers(
    song: &Song,
    looping: LoopExport,
    options: &RenderOptions,
    resource: &Path,
    format: ExportFormat,
) -> Result<LayersWritten> {
    let resource = std::path::absolute(resource)?;
    let project = project_of(&resource)?;
    let layers = song.layers();
    let progress = options.progress.as_deref();
    let mut renders = Vec::with_capacity(layers.len());
    for (i, layer) in layers.iter().enumerate() {
        if let Some(progress) = progress {
            progress.start_layer(i as u32 + 1, layers.len() as u32);
        }
        let render = render_export(&layer_song(song, layer), options, looping);
        renders.push(render.with_context(|| format!("layer {layer}"))?);
    }
    let frames = renders.iter().map(|r| r.audio.frames()).max().unwrap_or(0);
    for render in &mut renders {
        render.audio.left.resize(frames, 0.0);
        render.audio.right.resize(frames, 0.0);
    }

    let mut written = Vec::with_capacity(layers.len());
    let mut streams = Vec::with_capacity(layers.len());
    for (layer, render) in layers.into_iter().zip(renders) {
        if let Some(progress) = progress {
            progress.start_layer(0, 0);
        }
        let path = layer_path(&resource, &layer, format);
        let file = write_export(render, &path, format, progress)?;
        streams.push((layer.clone(), res_path(project, &path)));
        written.push((layer, file));
    }
    let uid = std::fs::read_to_string(&resource)
        .ok()
        .and_then(|text| header_uid(&text));
    let text = synchronized(uid.as_deref(), &streams);
    write_through_part(&resource, &|| false, |part| {
        std::fs::write(part, text).with_context(|| format!("cannot write {}", part.display()))
    })?;
    Ok(LayersWritten {
        resource,
        layers: written,
    })
}

/// The Godot project a layered export to `resource` goes into, or why there is none.
pub fn project_of(resource: &Path) -> Result<&Path> {
    let dir = resource.parent().unwrap_or(Path::new("/"));
    godot_project(dir).ok_or_else(|| {
        anyhow!(
            "{} is not in a Godot project: a layered export is a Godot resource, so it goes \
             in the folder that holds project.godot or one below it (not under a .gdignore)",
            dir.display()
        )
    })
}

/// `res://music/town-main.ogg` for a file in `project/music`.
fn res_path(project: &Path, path: &Path) -> String {
    let inside = path.strip_prefix(project).unwrap_or(path);
    let parts: Vec<_> = inside.iter().map(|part| part.to_string_lossy()).collect();
    format!("res://{}", parts.join("/"))
}

/// The `uid="uid://..."` of a resource's header line, as Godot wrote it.
fn header_uid(text: &str) -> Option<String> {
    let header = text.lines().next()?;
    let start = header.find(" uid=\"")? + 1;
    let length = header[start + 5..].find('"')? + 6;
    Some(header[start..start + length].to_owned())
}

/// The resource text: `streams` are `(layer, res:// path)`, in the order they play.
fn synchronized(uid: Option<&str>, streams: &[(String, String)]) -> String {
    let uid = uid.map(|uid| format!(" {uid}")).unwrap_or_default();
    let mut text = format!("[gd_resource type=\"AudioStreamSynchronized\" format=3{uid}]\n\n");
    let id = |i: usize, layer: &str| format!("{}_{layer}", i + 1);
    for (i, (layer, path)) in streams.iter().enumerate() {
        let id = id(i, layer);
        text += &format!("[ext_resource type=\"AudioStream\" path=\"{path}\" id=\"{id}\"]\n");
    }
    text += &format!("\n[resource]\nstream_count = {}\n", streams.len());
    for (i, (layer, _)) in streams.iter().enumerate() {
        let id = id(i, layer);
        text += &format!("stream_{i}/stream = ExtResource(\"{id}\")\nstream_{i}/volume = 0.0\n");
    }
    text
}
