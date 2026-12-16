//! A countdown timer and a stopwatch, started from the tray menu.
//!
//! Only the start time is kept: what the island shows is worked out from the
//! clock, so it never drifts.

use std::time::{Duration, Instant};

/// The minutes offered in the tray menu.
pub const PRESETS: [u32; 6] = [1, 5, 10, 15, 25, 60];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Timer {
    Countdown { total: Duration, ends: Instant },
    Stopwatch { started: Instant },
}

/// What the island shows of a timer at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub stopwatch: bool,
    /// Seconds on the clock: left for a countdown, rounded up, so it shows
    /// 5:00 when it starts and 0:00 only at the end; gone for a stopwatch.
    pub seconds: u64,
    /// How full the bar or ring is: the share of time left for a countdown,
    /// the seconds of the current minute for a stopwatch.
    pub fraction: f32,
    /// A countdown that reached zero.
    pub done: bool,
}

impl Timer {
    pub fn countdown(minutes: u32, now: Instant) -> Self {
        let total = Duration::from_secs(u64::from(minutes) * 60);
        Timer::Countdown {
            total,
            ends: now + total,
        }
    }

    pub fn stopwatch(now: Instant) -> Self {
        Timer::Stopwatch { started: now }
    }

    pub fn is_over(&self, now: Instant) -> bool {
        matches!(self, Timer::Countdown { ends, .. } if now >= *ends)
    }

    pub fn read(&self, now: Instant) -> Reading {
        match *self {
            Timer::Countdown { total, ends } => {
                let left = ends.saturating_duration_since(now);
                Reading {
                    stopwatch: false,
                    seconds: left.as_millis().div_ceil(1000) as u64,
                    fraction: (left.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0),
                    done: left.is_zero(),
                }
            }
            Timer::Stopwatch { started } => {
                let elapsed = now.saturating_duration_since(started);
                Reading {
                    stopwatch: true,
                    seconds: elapsed.as_secs(),
                    fraction: (elapsed.as_secs_f32() % 60.0) / 60.0,
                    done: false,
                }
            }
        }
    }

    /// How long until the clock shows another second.
    pub fn next_tick(&self, now: Instant) -> Duration {
        let into_second = match *self {
            Timer::Countdown { ends, .. } => {
                let left = ends.saturating_duration_since(now).as_millis() as u64;
                // Counting down, the next change is when `left` crosses a
                // whole second.
                if left == 0 {
                    1000
                } else {
                    (left - 1) % 1000 + 1
                }
            }
            Timer::Stopwatch { started } => {
                let elapsed = now.saturating_duration_since(started).as_millis() as u64;
                1000 - elapsed % 1000
            }
        };
        Duration::from_millis(into_second)
    }
}

/// "4:05", or "1:02:03" from an hour on.
pub fn clock(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    #[test]
    fn countdown_shows_the_full_time_then_counts_down_to_zero() {
        let start = Instant::now();
        let timer = Timer::countdown(5, start);
        let first = timer.read(start);
        assert_eq!(first.seconds, 300);
        assert_eq!(first.fraction, 1.0);
        assert!(!first.done);
        assert_eq!(timer.read(after(start, 400)).seconds, 300);
        assert_eq!(timer.read(after(start, 1000)).seconds, 299);
        let half = timer.read(after(start, 150_000));
        assert_eq!(half.seconds, 150);
        assert!((half.fraction - 0.5).abs() < 1e-4);
        assert_eq!(timer.read(after(start, 299_500)).seconds, 1);
        assert!(!timer.is_over(after(start, 299_999)));

        let end = timer.read(after(start, 300_000));
        assert_eq!((end.seconds, end.fraction, end.done), (0, 0.0, true));
        assert!(timer.is_over(after(start, 300_000)));
        assert_eq!(timer.read(after(start, 400_000)).seconds, 0);
    }

    #[test]
    fn stopwatch_counts_up_and_its_ring_goes_round_each_minute() {
        let start = Instant::now();
        let timer = Timer::stopwatch(start);
        assert_eq!(timer.read(start).seconds, 0);
        assert_eq!(timer.read(after(start, 999)).seconds, 0);
        let later = timer.read(after(start, 75_000));
        assert_eq!(later.seconds, 75);
        assert!((later.fraction - 0.25).abs() < 1e-4);
        assert!(!timer.is_over(after(start, 10_000_000)));
    }

    #[test]
    fn ticks_land_when_the_clock_changes() {
        let start = Instant::now();
        let countdown = Timer::countdown(1, start);
        assert_eq!(countdown.next_tick(start), Duration::from_millis(1000));
        assert_eq!(
            countdown.next_tick(after(start, 300)),
            Duration::from_millis(700)
        );
        let at = after(start, 300) + countdown.next_tick(after(start, 300));
        assert_eq!(countdown.read(at).seconds, 59);

        let stopwatch = Timer::stopwatch(start);
        assert_eq!(
            stopwatch.next_tick(after(start, 2300)),
            Duration::from_millis(700)
        );
    }

    #[test]
    fn clock_text() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(65), "1:05");
        assert_eq!(clock(600), "10:00");
        assert_eq!(clock(3723), "1:02:03");
    }
}
