//! Plugin log messages, collected without allocating so plugins may log from the audio thread.

use clack_extensions::log::LogSeverity;
use std::sync::Mutex;

const MESSAGE_BYTES: usize = 240;
const CAPACITY: usize = 256;

/// One message, truncated to a fixed size so it can cross a ring buffer without allocating.
#[derive(Clone, Copy)]
pub struct LogLine {
    severity: LogSeverity,
    len: usize,
    bytes: [u8; MESSAGE_BYTES],
}

impl LogLine {
    pub fn new(severity: LogSeverity, message: &str) -> Self {
        let mut len = message.len().min(MESSAGE_BYTES);
        while !message.is_char_boundary(len) {
            len -= 1;
        }
        let mut bytes = [0; MESSAGE_BYTES];
        bytes[..len].copy_from_slice(&message.as_bytes()[..len]);
        Self {
            severity,
            len,
            bytes,
        }
    }

    pub fn severity(&self) -> LogSeverity {
        self.severity
    }

    pub fn message(&self) -> &str {
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

/// A multi-producer queue for log lines. Producers only ever `try_lock`, so a logging audio
/// thread drops a line under contention instead of waiting.
pub struct LogQueue {
    producer: Mutex<rtrb::Producer<LogLine>>,
    consumer: Mutex<rtrb::Consumer<LogLine>>,
}

impl Default for LogQueue {
    fn default() -> Self {
        let (producer, consumer) = rtrb::RingBuffer::new(CAPACITY);
        Self {
            producer: Mutex::new(producer),
            consumer: Mutex::new(consumer),
        }
    }
}

impl LogQueue {
    pub fn push(&self, line: LogLine) {
        if let Ok(mut producer) = self.producer.try_lock() {
            let _ = producer.push(line);
        }
    }

    /// Takes every queued line. Main thread only.
    pub fn drain(&self, mut each: impl FnMut(LogLine)) {
        if let Ok(mut consumer) = self.consumer.lock() {
            while let Ok(line) = consumer.pop() {
                each(line);
            }
        }
    }
}
