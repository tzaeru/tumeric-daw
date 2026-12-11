//! Timers registered by plugins through the CLAP timer extension, ticked by `PluginInstance::poll`.

use clack_extensions::timer::TimerId;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Timers {
    timers: Vec<Timer>,
    next_id: u32,
}

struct Timer {
    id: TimerId,
    period: Duration,
    due: Instant,
}

impl Timers {
    pub fn register(&mut self, period: Duration) -> TimerId {
        // CLAP suggests hosts may clamp very short periods; 10 ms keeps polling cheap.
        let period = period.max(Duration::from_millis(10));
        self.next_id += 1;
        let id = TimerId(self.next_id);
        self.timers.push(Timer {
            id,
            period,
            due: Instant::now() + period,
        });
        id
    }

    pub fn unregister(&mut self, id: TimerId) -> bool {
        let before = self.timers.len();
        self.timers.retain(|t| t.id != id);
        self.timers.len() != before
    }

    /// The ids of timers that are due, rescheduling them.
    pub fn due(&mut self, now: Instant) -> Vec<TimerId> {
        let mut due = Vec::new();
        for timer in self.timers.iter_mut().filter(|t| t.due <= now) {
            timer.due = now + timer.period;
            due.push(timer.id);
        }
        due
    }
}
