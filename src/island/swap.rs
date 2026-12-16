//! Replaces one piece of content (the artwork, or the title and artist): the
//! old one fades out, and the new one fades in with a short scale and blur.

use std::time::{Duration, Instant};

use super::REDUCED_FADE;
use crate::anim::{Animated, SpringConfig};

/// The old piece has practically faded out after this long.
const FADE_OUT: Duration = Duration::from_millis(120);
const START_SCALE: f32 = 0.85;
const START_BLUR: f32 = 6.0;

/// How to draw the piece in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub opacity: f32,
    pub scale: f32,
    pub blur: f32,
}

impl Look {
    pub const REST: Look = Look {
        opacity: 1.0,
        scale: 1.0,
        blur: 0.0,
    };
}

pub struct Swap {
    opacity: Animated,
    scale: Animated,
    blur: Animated,
    /// When the old piece is gone and the new one takes its place.
    swap_at: Option<Instant>,
}

impl Swap {
    pub fn new() -> Self {
        Self {
            opacity: Animated::new(1.0, 0.002),
            scale: Animated::new(1.0, 0.0005),
            blur: Animated::new(0.0, 0.02),
            swap_at: None,
        }
    }

    /// Starts replacing the piece after `delay`. If a replacement is already
    /// under way, the earlier of the two wins.
    pub fn start(&mut self, now: Instant, delay: Duration, reduced_motion: bool) {
        let at = now + delay + FADE_OUT;
        if self.swap_at.is_some_and(|current| current <= at) {
            return;
        }
        let fade = if reduced_motion {
            REDUCED_FADE
        } else {
            SpringConfig::fade_out()
        };
        self.opacity.animate_to(0.0, fade, now, delay);
        self.swap_at = Some(at);
    }

    /// The piece on screen turned out to be the right one: bring it back.
    pub fn cancel(&mut self, now: Instant) {
        if self.swap_at.take().is_some() {
            self.opacity
                .animate_to(1.0, REDUCED_FADE, now, Duration::ZERO);
        }
    }

    /// Ends any animation at once.
    pub fn finish(&mut self) {
        *self = Self::new();
    }

    /// Whether to put the new piece in place now. Returns `true` once per
    /// replacement, and starts showing the new piece.
    pub fn take(&mut self, now: Instant, reduced_motion: bool) -> bool {
        if self.swap_at.is_none_or(|at| now < at) {
            return false;
        }
        self.swap_at = None;
        if reduced_motion {
            self.opacity
                .animate_to(1.0, REDUCED_FADE, now, Duration::ZERO);
            return true;
        }
        let fade = SpringConfig::new(0.35, 0.0);
        self.opacity.animate_to(1.0, fade, now, Duration::ZERO);
        self.scale.set(START_SCALE);
        self.scale
            .animate_to(1.0, SpringConfig::snappy(), now, Duration::ZERO);
        self.blur.set(START_BLUR);
        self.blur.animate_to(0.0, fade, now, Duration::ZERO);
        true
    }

    /// Returns `true` while it is moving or waiting to swap.
    pub fn tick(&mut self, dt: f32, now: Instant) -> bool {
        let mut moving = false;
        for value in [&mut self.opacity, &mut self.scale, &mut self.blur] {
            moving |= value.tick(dt, now);
        }
        moving || self.swap_at.is_some()
    }

    pub fn look(&self) -> Look {
        Look {
            opacity: self.opacity.value().clamp(0.0, 1.0),
            scale: self.scale.value(),
            blur: self.blur.value().max(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: Duration = Duration::from_millis(5);

    /// Runs until it settles. Returns when it swapped and the opacity then.
    fn run(swap: &mut Swap, start: Instant, reduced: bool) -> Vec<(u128, f32)> {
        let mut now = start;
        let mut swaps = Vec::new();
        loop {
            now += DT;
            let moving = swap.tick(DT.as_secs_f32(), now);
            if swap.take(now, reduced) {
                swaps.push(((now - start).as_millis(), swap.look().opacity));
            } else if !moving {
                return swaps;
            }
        }
    }

    #[test]
    fn swaps_once_while_invisible_and_comes_back() {
        let mut swap = Swap::new();
        let now = Instant::now();
        swap.start(now, Duration::ZERO, false);
        let swaps = run(&mut swap, now, false);
        assert_eq!(swaps.len(), 1);
        assert!(swaps[0].1 < 0.1, "still visible: {}", swaps[0].1);
        assert_eq!(swap.look(), Look::REST);
    }

    #[test]
    fn a_late_piece_shortens_the_wait() {
        let mut swap = Swap::new();
        let now = Instant::now();
        swap.start(now, Duration::from_millis(600), false);
        swap.start(now, Duration::ZERO, false);
        // Asking again for a later swap doesn't postpone it.
        swap.start(now, Duration::from_millis(600), false);
        assert_eq!(run(&mut swap, now, false)[0].0, FADE_OUT.as_millis());
    }

    #[test]
    fn cancelling_keeps_the_old_piece() {
        let mut swap = Swap::new();
        let now = Instant::now();
        swap.start(now, Duration::from_millis(600), false);
        swap.cancel(now);
        assert!(run(&mut swap, now, false).is_empty());
        assert_eq!(swap.look(), Look::REST);
    }

    #[test]
    fn reduced_motion_only_fades() {
        let mut swap = Swap::new();
        let mut now = Instant::now();
        swap.start(now, Duration::ZERO, true);
        let mut swapped = false;
        for _ in 0..400 {
            now += DT;
            swap.tick(DT.as_secs_f32(), now);
            swapped |= swap.take(now, true);
            let look = swap.look();
            assert_eq!((look.scale, look.blur), (1.0, 0.0));
        }
        assert!(swapped);
        assert_eq!(swap.look(), Look::REST);
    }
}
