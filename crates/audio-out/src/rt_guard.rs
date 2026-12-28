//! Gives the audio thread real-time priority, and keeps it inside the kernel's limit on running
//! without blocking.
//!
//! rtkit grants real-time priority only under `RLIMIT_RTTIME`: a real-time thread that runs
//! past the soft limit without blocking gets SIGXCPU, which ends the process with a core dump,
//! and at the hard limit SIGKILL. The promotion sets the soft limit to one buffer (11.6 ms
//! for 512 frames at 44.1 kHz), so one late callback, such as plugins starting up together or
//! a busy machine, ended the player. [`RtGuard`] raises the soft limit to the hard one (rtkit's
//! cap, normally 200 ms) on the first callback, so a late callback costs an underrun instead.
//! And it sheds load long before the hard limit: once the thread has run for half of it
//! without blocking (the engine cannot keep up), callbacks play silence until it has blocked.
//!
//! The limit counts for real-time threads only, and so does the guard. Without rtkit PipeWire's
//! client library sets it to zero, which would silence an ordinary thread for good.

use std::time::Duration;

/// Asks for real-time priority for the calling thread, which renders `frames` at a time, if it
/// has none. cpal does so itself except on Linux for devices that lead to a sound server, as
/// the default one does under PipeWire and PulseAudio: it fears the limit, which [`RtGuard`]
/// keeps to. Call it before the first callback's work; it allocates and waits for rtkit.
pub(crate) fn promote(frames: u32, sample_rate: u32) {
    if let Err(error) = os::promote(frames, sample_rate) {
        eprintln!("no real-time priority for the sound, which may crackle under load: {error}");
    }
}

/// Of the hard limit, how long the thread may run without blocking before callbacks are
/// skipped.
const SHED_SHARE: u32 = 2;

/// Lives in the audio callback: [`begin`](Self::begin) and [`end`](Self::end) around every
/// callback. Never allocates or locks; each call makes a couple of cheap system calls.
#[derive(Debug, Default)]
pub(crate) struct RtGuard {
    started: bool,
    /// Busy time after which callbacks are skipped; `None` without a finite limit.
    shed_after: Option<Duration>,
    /// Busy time since the thread last blocked.
    busy: Duration,
    /// The thread's voluntary context switches (times it blocked) at the last callback's end.
    switches: u64,
    /// Thread CPU time at the start of the current callback.
    callback_start: Duration,
}

impl RtGuard {
    /// Call at the start of a callback, on the audio thread. False: play silence this time.
    pub fn begin(&mut self) -> bool {
        if !self.started {
            self.started = true;
            self.shed_after = os::relax_rt_limit().map(|hard| hard / SHED_SHARE);
            self.switches = os::voluntary_switches();
        }
        let Some(limit) = self.shed_after else {
            return true;
        };
        self.callback_start = os::thread_cpu_time();
        if os::voluntary_switches() != self.switches {
            self.busy = Duration::ZERO;
        }
        self.busy < limit
    }

    /// Call at the end of the callback.
    pub fn end(&mut self) {
        if self.shed_after.is_some() {
            let spent = os::thread_cpu_time().saturating_sub(self.callback_start);
            self.busy = self.busy.saturating_add(spent);
            self.switches = os::voluntary_switches();
        }
    }
}

#[cfg(target_os = "linux")]
mod os {
    use std::time::Duration;

    pub fn promote(frames: u32, sample_rate: u32) -> Result<(), impl std::fmt::Display> {
        if is_real_time() {
            return Ok(());
        }
        audio_thread_priority::promote_current_thread_to_real_time(frames, sample_rate).map(drop)
    }

    fn is_real_time() -> bool {
        // SAFETY: only asks about the calling thread.
        let policy = unsafe { libc::sched_getscheduler(0) } & !libc::SCHED_RESET_ON_FORK;
        matches!(policy, libc::SCHED_FIFO | libc::SCHED_RR)
    }

    /// Raises the soft `RLIMIT_RTTIME` to the hard limit and returns that, if it is finite and
    /// this thread runs in real time.
    pub fn relax_rt_limit() -> Option<Duration> {
        if !is_real_time() {
            return None;
        }
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `limit` is a valid rlimit to fill and then read back.
        unsafe {
            if libc::getrlimit(libc::RLIMIT_RTTIME, &mut limit) != 0
                || limit.rlim_max == libc::RLIM_INFINITY
            {
                return None;
            }
            if limit.rlim_cur < limit.rlim_max {
                limit.rlim_cur = limit.rlim_max;
                libc::setrlimit(libc::RLIMIT_RTTIME, &limit);
            }
        }
        Some(Duration::from_micros(limit.rlim_max))
    }

    pub fn thread_cpu_time() -> Duration {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `time` is a valid timespec to fill.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) };
        Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
    }

    /// How many times this thread has blocked.
    pub fn voluntary_switches() -> u64 {
        // SAFETY: an all-zero rusage is valid, and getrusage only fills it.
        unsafe {
            let mut usage: libc::rusage = std::mem::zeroed();
            libc::getrusage(libc::RUSAGE_THREAD, &mut usage);
            usage.ru_nvcsw as u64
        }
    }
}

/// Elsewhere cpal sees to the priority, and there is no such limit to keep within.
#[cfg(not(target_os = "linux"))]
mod os {
    use std::time::Duration;

    pub fn promote(_: u32, _: u32) -> Result<(), std::convert::Infallible> {
        Ok(())
    }

    pub fn relax_rt_limit() -> Option<Duration> {
        None
    }

    pub fn thread_cpu_time() -> Duration {
        Duration::ZERO
    }

    pub fn voluntary_switches() -> u64 {
        0
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn an_ordinary_thread_plays_on_under_a_limit_of_zero() {
        let none = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: `none` is a valid rlimit; no thread of this process runs in real time.
        assert_eq!(
            unsafe { libc::setrlimit(libc::RLIMIT_RTTIME, &none) },
            0,
            "the limit was not set"
        );
        let mut guard = RtGuard::default();
        for _ in 0..100 {
            assert!(guard.begin(), "a callback was silenced");
            guard.end();
        }
    }
}
