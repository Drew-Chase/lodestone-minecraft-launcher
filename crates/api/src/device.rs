//! The schedule a device sign-in polls on. It is pure: the caller owns the clock and the sleeping, and tells the schedule
//! what each poll answered.
//!
//! The API asks for no more than one poll every 5 seconds, and answers a poll that came too soon with `slow_down` and a
//! `Retry-After`. A network error is not the API's answer, so it changes nothing: the caller waits the current delay and
//! polls again.

use std::time::{Duration, Instant};

use crate::model::DeviceCode;

/// The shortest wait between two polls, whatever interval the start answered.
pub const MIN_INTERVAL: Duration = Duration::from_secs(5);

/// What a `slow_down` adds to the wait, as RFC 8628 asks.
pub const SLOW_DOWN_STEP: Duration = Duration::from_secs(5);

/// When to poll a started device sign-in, and when its code runs out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DevicePoll {
    delay: Duration,
    expires_at: Instant,
}

impl DevicePoll {
    /// The schedule for `code`, started at `started`. The wait is the code's interval, or [`MIN_INTERVAL`] when that is
    /// shorter, and the code expires `expires_in` seconds after `started`.
    pub fn new(code: &DeviceCode, started: Instant) -> Self {
        Self {
            delay: Duration::from_secs(code.interval).max(MIN_INTERVAL),
            expires_at: started + Duration::from_secs(code.expires_in),
        }
    }

    /// How long to wait before the next poll.
    pub fn delay(&self) -> Duration {
        self.delay
    }

    /// When the code expires.
    pub fn expires_at(&self) -> Instant {
        self.expires_at
    }

    /// Whether the code has expired at `now`.
    pub fn expired(&self, now: Instant) -> bool {
        now >= self.expires_at
    }

    /// Takes a `slow_down` answer: the wait grows by [`SLOW_DOWN_STEP`] for every later poll, or becomes the answer's
    /// `Retry-After` when that is longer.
    pub fn slow_down(&mut self, retry_after: Option<Duration>) {
        let stepped = self.delay + SLOW_DOWN_STEP;
        self.delay = retry_after.map_or(stepped, |asked| asked.max(stepped));
    }
}

#[cfg(test)]
#[path = "../tests/device.rs"]
mod tests;
