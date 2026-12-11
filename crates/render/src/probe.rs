//! `mm-render probe`: everything the host can learn about a bundle's plugins.

use anyhow::Result;
use host::{AudioPort, Bundle, NotePort, PluginInstance};
use std::path::Path;

pub fn run(bundle_path: &Path) -> Result<()> {
    let bundle = Bundle::load(bundle_path)?;
    println!("bundle {}", bundle.path().display());
    for descriptor in bundle.descriptors() {
        println!();
        println!("plugin {}", descriptor.id);
        println!("  name     {}", descriptor.name);
        println!("  vendor   {}", descriptor.vendor);
        println!("  version  {}", descriptor.version);
        if !descriptor.description.is_empty() {
            println!("  about    {}", descriptor.description);
        }
        println!("  features {}", descriptor.features.join(", "));
        match bundle.instantiate(&descriptor.id) {
            Ok(mut instance) => describe(&mut instance),
            Err(e) => println!("  could not instantiate: {e:#}"),
        }
    }
    Ok(())
}

fn describe(instance: &mut PluginInstance) {
    println!("  kind     {:?}", instance.kind());
    let ports = instance.ports();
    print_list("audio in ", ports.audio_inputs.iter().map(audio_port));
    print_list("audio out", ports.audio_outputs.iter().map(audio_port));
    print_list("notes in ", ports.note_inputs.iter().map(note_port));
    print_list("notes out", ports.note_outputs.iter().map(note_port));
    println!(
        "  editor   {}",
        if instance.has_gui() { "yes" } else { "no" }
    );
    let latency = match instance.activate(48_000.0, 512) {
        Ok(mut processor) => {
            let latency = instance.latency();
            processor.stop_processing();
            instance.deactivate(processor);
            format!("{latency} samples at 48 kHz")
        }
        Err(e) => format!("unknown (activation failed: {e:#})"),
    };
    println!("  latency  {latency}");

    let params = instance.params().to_vec();
    println!("  params   {}", params.len());
    for param in params {
        let flags: Vec<&str> = [
            (param.stepped, "stepped"),
            (param.is_enum, "enum"),
            (param.automatable, "automatable"),
            (param.hidden, "hidden"),
            (param.read_only, "read-only"),
            (param.is_bypass, "bypass"),
        ]
        .into_iter()
        .filter_map(|(set, name)| set.then_some(name))
        .collect();
        let text = |value: f64, instance: &mut PluginInstance| {
            instance
                .value_to_text(param.id, value)
                .map(|t| format!(" ({t})"))
                .unwrap_or_default()
        };
        let module = if param.module.is_empty() {
            String::new()
        } else {
            format!("{}/", param.module)
        };
        println!(
            "    {:>10}  {module}{:<24} {}{} .. {}{}  default {}{}  [{}]",
            param.id,
            param.name,
            param.min,
            text(param.min, instance),
            param.max,
            text(param.max, instance),
            param.default,
            text(param.default, instance),
            flags.join(", ")
        );
    }
}

fn audio_port(port: &AudioPort) -> String {
    let main = if port.is_main { ", main" } else { "" };
    format!("{} ({} ch{main})", port.name, port.channels)
}

fn note_port(port: &NotePort) -> String {
    let dialects: Vec<&str> = [
        (port.accepts_clap_notes, "clap"),
        (port.accepts_midi, "midi"),
    ]
    .into_iter()
    .filter_map(|(accepts, name)| accepts.then_some(name))
    .collect();
    format!("{} ({})", port.name, dialects.join("+"))
}

/// `label` and the entries, or "none".
fn print_list(label: &str, entries: impl Iterator<Item = String>) {
    let list: Vec<String> = entries.collect();
    let shown = if list.is_empty() {
        "none".to_owned()
    } else {
        list.join(", ")
    };
    println!("  {label} {shown}");
}
