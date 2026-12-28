//! CLAP plugin hosting on top of clack.
//!
//! - [`discovery`] finds `.clap` bundles; [`Bundle`] loads one and lists its plugins.
//! - [`PluginInstance`] is the main-thread side of a plugin: ports, parameters, state, latency
//!   and its editor window. It stays on the thread that created it.
//! - [`AudioProcessor`] is the audio-thread side, returned by [`PluginInstance::activate`].
//!   It is `Send`, never allocates or locks, and processes stereo blocks in place.
//!
//! Main-thread parameter changes travel to the processor through a lock-free queue; changes
//! the plugin makes itself (its editor) come back through another and surface as
//! [`HostEvent`]s from [`PluginInstance::poll`].
//!
//! ```no_run
//! let bundle = host::Bundle::load("target/bundled/tumeric-test-plugins.clap")?;
//! let mut synth = bundle.instantiate("tumeric.test.sine")?;
//! let mut processor = synth.activate(48_000.0, 512)?;
//! let (mut left, mut right) = (vec![0.0; 512], vec![0.0; 512]);
//! let note = host::PluginEvent::NoteOn { time: 0, key: 69, velocity: 1.0 };
//! processor.process(&mut left, &mut right, &[note], None)?;
//! processor.stop_processing();
//! synth.deactivate(processor);
//! # anyhow::Ok(())
//! ```

mod bundle;
pub mod discovery;
mod events;
pub mod fixture;
mod handlers;
mod info;
mod instance;
mod log;
mod processor;
mod timer;
mod window;

pub use bundle::{Bundle, PluginDescriptor};
pub use clack_extensions::log::LogSeverity;
pub use clack_host::process::ProcessStatus;
pub use events::{HostEvent, PluginEvent, Tail, Transport, TransportLoop};
pub use info::{AudioPort, NotePort, ParamInfo, PluginKind, Ports};
pub use instance::{PluginInstance, dropped_while_active};
pub use processor::{AudioProcessor, EVENT_CAPACITY, Key, ProcessError, SILENCE};
