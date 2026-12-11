//! A long-lived thread that loads kits off the audio and editor threads.
//!
//! Requests replace each other: while one kit loads, a newer request overwrites the one waiting,
//! so a burst of edits loads at most twice and ends on the newest kit. Requests are numbered as
//! they come and a request older than one already loaded is dropped, so loads run in request
//! order; their kits are numbered too (the generation) and reach the audio thread through the
//! [`KitMailbox`], which never lets an older kit replace a newer one. Between requests the
//! thread wakes now and then to free the kits the audio thread retired and to build
//! band-limited copies that a raised global tune now needs. Dropping the loader stops the
//! thread and waits for it, so no thread outlives its plugin.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::kit::Kit;
use crate::loader::{KitLoader, LoadedKit, Playback};
use crate::mailbox::KitMailbox;

/// How often the idle thread frees retired kits and checks for copies to build.
const HOUSEKEEPING: Duration = Duration::from_millis(200);

pub struct BackgroundLoader {
    state: Arc<State>,
    thread: Option<JoinHandle<()>>,
}

struct State {
    /// Held through a load and its hand-over, so kits reach the mailbox in generation order.
    loading: Mutex<Loading>,
    queue: Mutex<Queue>,
    wake: Condvar,
    mailbox: KitMailbox,
    /// The newest kit loaded, for the editor: file problems, lengths and waveforms.
    latest: Mutex<Arc<LoadedKit>>,
    /// [`Playback`] as f32 bits, written from any thread.
    host_rate: AtomicU32,
    global_tune: AtomicU32,
}

struct Loading {
    loader: KitLoader,
    /// The ticket of the newest request loaded.
    done: u64,
}

#[derive(Default)]
struct Queue {
    /// The newest request not started yet.
    waiting: Option<Request>,
    /// The kit asked for last, so a request that changes nothing is skipped.
    last: Option<Kit>,
    /// Tickets handed out so far.
    tickets: u64,
    stop: bool,
}

impl Queue {
    fn ticket(&mut self) -> u64 {
        self.tickets += 1;
        self.tickets
    }
}

struct Request {
    kit: Kit,
    /// Files to read again even if they look unchanged.
    reread: Vec<String>,
    /// Request order.
    ticket: u64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Default for BackgroundLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl BackgroundLoader {
    pub fn new() -> Self {
        let playback = Playback::default();
        let state = Arc::new(State {
            loading: Mutex::new(Loading {
                loader: KitLoader::new(),
                done: 0,
            }),
            queue: Mutex::new(Queue::default()),
            wake: Condvar::new(),
            mailbox: KitMailbox::new(),
            latest: Mutex::new(Arc::new(LoadedKit::default())),
            host_rate: AtomicU32::new(playback.host_rate.to_bits()),
            global_tune: AtomicU32::new(playback.global_tune.to_bits()),
        });
        let thread = {
            let state = state.clone();
            std::thread::Builder::new()
                .name("sampler-loader".into())
                .spawn(move || state.run())
                .ok()
        };
        Self { state, thread }
    }

    /// Asks for `kit` to be loaded and sent to the audio thread, unless it is the kit asked for
    /// last. Returns whether a load was queued. Not for the audio thread.
    pub fn request(&self, kit: Kit) -> bool {
        self.queue(kit, Vec::new())
    }

    /// Loads `kit` again, reading `file` anew: for a file that changed or turned up.
    pub fn reload(&self, kit: Kit, file: &str) {
        self.queue(kit, vec![file.to_string()]);
    }

    fn queue(&self, kit: Kit, mut reread: Vec<String>) -> bool {
        let mut queue = lock(&self.state.queue);
        if reread.is_empty() && queue.last.as_ref() == Some(&kit) {
            return false;
        }
        queue.last = Some(kit.clone());
        if let Some(replaced) = queue.waiting.take() {
            reread.extend(replaced.reread);
        }
        let request = Request {
            kit,
            reread,
            ticket: queue.ticket(),
        };
        if self.thread.is_some() {
            queue.waiting = Some(request);
            drop(queue);
            self.state.wake.notify_one();
        } else {
            // No thread could be started: load here rather than not at all.
            drop(queue);
            self.state.load_and_send(request);
        }
        true
    }

    /// Loads `kit` on this thread, superseding every request before it, and returns it rather
    /// than sending it: for an activation, where the samples must be ready for the first block.
    /// Should a newer request load first, that newer kit is returned.
    pub fn load_now(&self, kit: &Kit) -> Arc<LoadedKit> {
        let request = {
            let mut queue = lock(&self.state.queue);
            queue.last = Some(kit.clone());
            Request {
                kit: kit.clone(),
                reread: queue.waiting.take().map_or_else(Vec::new, |r| r.reread),
                ticket: queue.ticket(),
            }
        };
        let mut loading = lock(&self.state.loading);
        self.state
            .load_with(&mut loading, request)
            .unwrap_or_else(|| self.state.latest())
    }

    pub fn mailbox(&self) -> &KitMailbox {
        &self.state.mailbox
    }

    pub fn latest(&self) -> Arc<LoadedKit> {
        self.state.latest()
    }

    /// For any thread, the audio thread included: the host rate and global tune, which decide
    /// which samples need band-limited copies. The thread catches up within a fraction of a
    /// second.
    pub fn set_playback(&self, playback: Playback) {
        let state = &self.state;
        state
            .host_rate
            .store(playback.host_rate.to_bits(), Ordering::Relaxed);
        state
            .global_tune
            .store(playback.global_tune.to_bits(), Ordering::Relaxed);
    }
}

impl Drop for BackgroundLoader {
    fn drop(&mut self) {
        lock(&self.state.queue).stop = true;
        self.state.wake.notify_one();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl State {
    fn run(&self) {
        loop {
            let request = {
                let mut queue = lock(&self.queue);
                if queue.waiting.is_none() && !queue.stop {
                    queue = match self.wake.wait_timeout(queue, HOUSEKEEPING) {
                        Ok((queue, _)) => queue,
                        Err(poisoned) => poisoned.into_inner().0,
                    };
                }
                if queue.stop {
                    return;
                }
                queue.waiting.take()
            };
            if let Some(request) = request {
                self.load_and_send(request);
            }
            self.mailbox.collect();
            self.latest().build_needed_levels(self.playback());
        }
    }

    fn playback(&self) -> Playback {
        Playback {
            host_rate: f32::from_bits(self.host_rate.load(Ordering::Relaxed)),
            global_tune: f32::from_bits(self.global_tune.load(Ordering::Relaxed)),
        }
    }

    fn latest(&self) -> Arc<LoadedKit> {
        lock(&self.latest).clone()
    }

    fn load_and_send(&self, request: Request) {
        let mut loading = lock(&self.loading);
        if let Some(loaded) = self.load_with(&mut loading, request) {
            self.mailbox.send(loaded);
        }
    }

    /// Loads a request, unless a newer one was loaded meanwhile (it was taken before a later
    /// request got the lock first).
    fn load_with(&self, loading: &mut Loading, request: Request) -> Option<Arc<LoadedKit>> {
        for file in &request.reread {
            loading.loader.forget(file);
        }
        if request.ticket < loading.done {
            return None;
        }
        loading.done = request.ticket;
        let loaded = Arc::new(loading.loader.load(&request.kit, self.playback()));
        *lock(&self.latest) = loaded.clone();
        Some(loaded)
    }
}
