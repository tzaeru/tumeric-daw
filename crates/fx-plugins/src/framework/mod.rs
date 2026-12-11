//! What every Tumeric effect shares: one nih-plug wrapper ([`EffectPlugin`]) around any
//! `fx_core` [`StereoEffect`], a generic editor, and parameter builders.
//!
//! An effect module only describes itself by implementing [`Effect`]: its names, its params
//! struct, its factory presets, how params map to the DSP settings, and which controls go in
//! which editor section. Then `pub type MyPlugin = EffectPlugin<My>;` goes into
//! `nih_export_clap!` in `lib.rs`. Optionally it listens to a sidechain ([`Effect::SIDECHAIN`])
//! and shows a live view of what it does ([`Effect::LIVE_VIEW`], see [`live`]).

pub mod editor;
pub mod live;
pub mod params;
#[cfg(test)]
mod testing;

use std::num::NonZeroU32;
use std::sync::Arc;

use fx_core::effect::{StereoEffect, Transport};
use fx_core::tempo::DEFAULT_BPM;
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use plugin_ui::egui::Ui;
pub use plugin_ui::presets::{Library, PresetParams, PresetState};

use live::{Clock, History};

pub use editor::{Section, dimmed_if, either, either_if, knob, selector, toggle};

/// One Tumeric effect, described for [`EffectPlugin`].
pub trait Effect: 'static {
    /// Shown to the user, "Tumeric Something".
    const NAME: &'static str;
    /// `tumeric-quest.fx.<name>`, from the plugin contract.
    const CLAP_ID: &'static str;
    const DESCRIPTION: &'static str;
    /// Usually `[AudioEffect, <kind>, Stereo]`.
    const FEATURES: &'static [ClapFeature];
    /// Editor window in logical pixels; the editor test checks the layout fills it.
    const EDITOR_SIZE: (u32, u32);
    /// The factory presets, from `presets/<effect>/`, and the user folder, `fx-<effect>`.
    const PRESETS: Library;

    /// The `#[derive(Params)]` struct; field ids are the contract's param ids. It nests a
    /// [`PresetState`] with a bare `#[nested]`, which adds no parameters.
    type Params: PresetParams;
    type Dsp: StereoEffect;

    /// The DSP settings for the current parameter values (unsmoothed: the DSP glides itself).
    fn settings(params: &Self::Params) -> <Self::Dsp as StereoEffect>::Settings;

    /// The editor's sections, left to right. Rebuilt every frame, so it may depend on values
    /// (see [`either`]).
    fn layout(params: &Self::Params) -> Vec<Section<'_>>;

    /// A stereo sidechain input port named "Sidechain" besides the main input. The host's audio
    /// on it reaches the DSP through [`StereoEffect::process_keyed`]; without it, a silent key.
    const SIDECHAIN: bool = false;

    /// A live view under the sections: every [`live::PERIOD_MS`] the audio thread reads
    /// [`probe`](Self::probe) into a [`History`] that [`draw_live`](Self::draw_live) draws.
    const LIVE_VIEW: bool = false;

    /// Two values for the live view, read on the audio thread (never allocate, lock or panic).
    /// Whatever the DSP gathers between readings, such as a peak, should start over.
    fn probe(_dsp: &mut Self::Dsp) -> [f32; 2] {
        [0.0; 2]
    }

    /// Draws the live view from `history`, as wide as `ui` offers.
    fn draw_live(_ui: &mut Ui, _params: &Self::Params, _history: &History) {}
}

/// The nih-plug plugin for any [`Effect`]: stereo in and out (and a sidechain in, if it has
/// one), sample-accurate automation, host tempo and position passed to the DSP, the DSP's tail
/// and latency reported to the host, and the live view's readings.
pub struct EffectPlugin<E: Effect> {
    params: Arc<E::Params>,
    dsp: E::Dsp,
    /// The rate `dsp` is built for.
    sample_rate: f32,
    editor_state: Arc<EguiState>,
    /// What the live view shows, and when to read the next value into it.
    history: Arc<History>,
    clock: Clock,
}

const DEFAULT_SAMPLE_RATE: f32 = 48_000.0;

impl<E: Effect> Default for EffectPlugin<E> {
    fn default() -> Self {
        Self {
            params: Arc::new(E::Params::default()),
            dsp: E::Dsp::new(DEFAULT_SAMPLE_RATE),
            sample_rate: DEFAULT_SAMPLE_RATE,
            editor_state: EguiState::from_size(E::EDITOR_SIZE.0, E::EDITOR_SIZE.1),
            history: Arc::default(),
            clock: Clock::new(DEFAULT_SAMPLE_RATE),
        }
    }
}

const STEREO: &[AudioIOLayout] = &[AudioIOLayout {
    main_input_channels: NonZeroU32::new(2),
    main_output_channels: NonZeroU32::new(2),
    ..AudioIOLayout::const_default()
}];

const STEREO_WITH_SIDECHAIN: &[AudioIOLayout] = &[AudioIOLayout {
    main_input_channels: NonZeroU32::new(2),
    main_output_channels: NonZeroU32::new(2),
    aux_input_ports: &[new_nonzero_u32(2)],
    names: PortNames {
        aux_inputs: &["Sidechain"],
        ..PortNames::const_default()
    },
    ..AudioIOLayout::const_default()
}];

impl<E: Effect> Plugin for EffectPlugin<E> {
    const NAME: &'static str = E::NAME;
    const VENDOR: &'static str = "Tumeric";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = if E::SIDECHAIN {
        STEREO_WITH_SIDECHAIN
    } else {
        STEREO
    };

    const SAMPLE_ACCURATE_AUTOMATION: bool = true;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create::<E>(
            self.params.clone(),
            self.editor_state.clone(),
            self.history.clone(),
        )
    }

    /// nih-plug calls this from the host's main thread (CLAP `activate`, and again after a
    /// state load while active), never from the audio thread, so rebuilding may allocate. At
    /// the same rate the DSP is only reset, here rather than in the `reset` nih-plug makes
    /// on the audio thread when processing starts: that one then finds the delay lines
    /// silent already, which costs nothing (see `DelayLine::clear`).
    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        if buffer_config.sample_rate != self.sample_rate {
            self.sample_rate = buffer_config.sample_rate;
            self.dsp.set_sample_rate(self.sample_rate);
            self.clock = Clock::new(self.sample_rate);
        } else {
            self.dsp.reset();
        }
        context.set_latency_samples(self.dsp.latency_samples());
        true
    }

    fn reset(&mut self) {
        self.dsp.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        // With sample-accurate automation nih-plug splits the buffer at parameter changes, so
        // the settings are constant within this call. It slices the sidechain in step.
        self.dsp.set(&E::settings(&self.params));
        let transport = transport(context.transport());
        let frames = buffer.samples();
        let [left, right] = buffer.as_slice() else {
            return ProcessStatus::Normal;
        };
        let [key_left, key_right] = sidechain(aux, frames);
        if E::LIVE_VIEW {
            self.process_in_readings(left, right, [key_left, key_right], &transport);
        } else {
            self.dsp
                .process_keyed(left, right, key_left, key_right, &transport);
        }
        match self.dsp.tail_samples() {
            0 => ProcessStatus::Normal,
            samples => ProcessStatus::Tail(samples),
        }
    }
}

impl<E: Effect> EffectPlugin<E> {
    /// Processes the block in parts that end where a live-view reading is due, and takes the
    /// readings.
    fn process_in_readings(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: [&[f32]; 2],
        transport: &Transport,
    ) {
        // Equal lengths from nih-plug; the shorter one bounds the slices all the same.
        let frames = left.len().min(right.len());
        let mut start = 0;
        while start < frames {
            let end = start + self.clock.frames_before_reading(frames - start);
            let key_part = key.map(|channel| channel.get(start..end).unwrap_or_default());
            self.dsp.process_keyed(
                &mut left[start..end],
                &mut right[start..end],
                key_part[0],
                key_part[1],
                &transport.advanced(start, self.sample_rate),
            );
            if self.clock.advance(end - start) {
                self.history.push(E::probe(&mut self.dsp));
            }
            start = end;
        }
    }
}

/// The sidechain's channels for a block of `frames`, if the host sent them: nih-plug zeroes a
/// channel the host leaves out but may leave it the wrong length, so such a channel counts as
/// missing, and a lone channel feeds both sides. Missing is silence (empty slices).
fn sidechain<'a>(aux: &'a AuxiliaryBuffers, frames: usize) -> [&'a [f32]; 2] {
    let channels = aux
        .inputs
        .first()
        .map_or(&[][..], |port| port.as_slice_immutable());
    let channel = |index: usize| {
        channels
            .get(index)
            .map(|channel| &**channel)
            .filter(|channel| channel.len() == frames)
    };
    match (channel(0), channel(1)) {
        (Some(left), Some(right)) => [left, right],
        (Some(only), None) | (None, Some(only)) => [only, only],
        (None, None) => [&[], &[]],
    }
}

impl<E: Effect> ClapPlugin for EffectPlugin<E> {
    const CLAP_ID: &'static str = E::CLAP_ID;
    const CLAP_DESCRIPTION: Option<&'static str> = Some(E::DESCRIPTION);
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = E::FEATURES;
}

#[cfg(feature = "vst3")]
impl<E: Effect> Vst3Plugin for EffectPlugin<E> {
    const VST3_CLASS_ID: [u8; 16] = plugin_ui::vst3::class_id(E::CLAP_ID);
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Fx, Vst3SubCategory::Stereo];
}

fn transport(host: &nih_plug::context::process::Transport) -> Transport {
    Transport {
        bpm: host.tempo.map_or(DEFAULT_BPM, |bpm| bpm as f32),
        beats: if host.playing { host.pos_beats() } else { None },
    }
}
