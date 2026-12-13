//! Interruptible spring engine and SwiftUI-style presets.
//!
//! The frame scheduler that drives these springs lives in [`crate::window`].
//!
//! Every animated property is a damped spring. Changing a spring's target
//! never resets its velocity, so any animation can be interrupted mid-flight
//! and reverse with its current momentum. See `docs/ANIMATION.md`.

use std::f32::consts::PI;
use std::time::{Duration, Instant};

/// Largest integration step, in seconds. Sub-stepping keeps stiff springs
/// stable whatever the monitor's refresh rate is.
const MAX_STEP: f32 = 1.0 / 1000.0;

/// Physical parameters of a spring with unit mass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringConfig {
    /// Builds a spring from SwiftUI-style parameters.
    ///
    /// `duration` is the perceived duration in seconds. `bounce` goes from 0
    /// (critically damped, no overshoot) towards 1 (more overshoot).
    pub fn new(duration: f32, bounce: f32) -> Self {
        let bounce = bounce.clamp(0.0, 0.99);
        Self {
            stiffness: (2.0 * PI / duration).powi(2),
            damping: 4.0 * PI * (1.0 - bounce) / duration,
        }
    }

    /// Collapsing and subtle changes.
    pub fn smooth() -> Self {
        Self::new(0.5, 0.0)
    }

    /// Expanding on hover or click.
    pub fn snappy() -> Self {
        Self::new(0.4, 0.15)
    }

    /// A new activity appears; press rebound.
    pub fn bouncy() -> Self {
        Self::new(0.5, 0.3)
    }

    /// Fast fade for content leaving the island.
    pub fn fade_out() -> Self {
        Self::new(0.15, 0.0)
    }
}

/// A spring this close to its target may still move at this many times
/// `epsilon` per second. It is too slow to cover another visible distance, so
/// waiting longer would only draw frames that look the same.
const SETTLED_SPEED: f32 = 20.0;

/// A single damped spring.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub config: SpringConfig,
    /// The spring is settled when the distance to the target is below this
    /// value (in the property's own units) and it has nearly stopped.
    pub epsilon: f32,
}

impl Spring {
    pub fn new(value: f32, epsilon: f32) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            config: SpringConfig::smooth(),
            epsilon,
        }
    }

    pub fn is_settled(&self) -> bool {
        (self.target - self.value).abs() < self.epsilon
            && self.velocity.abs() < self.epsilon * SETTLED_SPEED
    }

    /// Advances the spring by `dt` seconds. Returns `true` while it is moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let steps = (dt / MAX_STEP).ceil().max(1.0);
        let h = dt / steps;
        for _ in 0..steps as u32 {
            // Semi-implicit Euler: update velocity first, then position.
            let accel = -self.config.stiffness * (self.value - self.target)
                - self.config.damping * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        true
    }
}

/// A spring whose next target can be scheduled for later, used to stagger
/// properties (for example content that follows the shape).
#[derive(Clone, Copy, Debug)]
pub struct Animated {
    pub spring: Spring,
    pending: Option<(f32, SpringConfig, Instant)>,
}

impl Animated {
    pub fn new(value: f32, epsilon: f32) -> Self {
        Self {
            spring: Spring::new(value, epsilon),
            pending: None,
        }
    }

    pub fn value(&self) -> f32 {
        self.spring.value
    }

    /// Moves towards `target` after `delay`, keeping the current velocity.
    pub fn animate_to(&mut self, target: f32, config: SpringConfig, now: Instant, delay: Duration) {
        if delay.is_zero() {
            self.pending = None;
            self.spring.target = target;
            self.spring.config = config;
        } else {
            self.pending = Some((target, config, now + delay));
        }
    }

    /// Jumps to `value` with no motion.
    pub fn set(&mut self, value: f32) {
        self.pending = None;
        self.spring.value = value;
        self.spring.target = value;
        self.spring.velocity = 0.0;
    }

    /// Advances the animation. Returns `true` while it is moving or waiting.
    pub fn tick(&mut self, dt: f32, now: Instant) -> bool {
        if let Some((target, config, at)) = self.pending
            && now >= at
        {
            self.pending = None;
            self.spring.target = target;
            self.spring.config = config;
        }
        let moving = self.spring.step(dt);
        moving || self.pending.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_only_when_no_visible_distance_is_left() {
        for config in [
            SpringConfig::smooth(),
            SpringConfig::snappy(),
            SpringConfig::bouncy(),
        ] {
            let mut spring = Spring::new(0.0, 0.05);
            spring.target = 400.0;
            spring.config = config;
            let mut before = spring;
            while spring.step(1.0 / 144.0) {
                before = spring;
            }
            // The last step jumps to the target. Without the jump, the spring
            // would have stayed within a fraction of a pixel.
            for _ in 0..500 {
                before.value += before.velocity / 144.0;
                before.velocity -= (before.config.stiffness * (before.value - 400.0)
                    + before.config.damping * before.velocity)
                    / 144.0;
                assert!((before.value - 400.0).abs() < 0.2, "{}", before.value);
            }
        }
    }

    fn run(spring: &mut Spring, seconds: f32) -> (f32, f32) {
        let dt = 1.0 / 144.0;
        let mut max = spring.value;
        let mut elapsed = 0.0;
        while elapsed < seconds {
            spring.step(dt);
            max = max.max(spring.value);
            elapsed += dt;
        }
        (spring.value, max)
    }

    #[test]
    fn smooth_settles_without_overshoot() {
        let mut s = Spring::new(0.0, 0.01);
        s.target = 100.0;
        s.config = SpringConfig::smooth();
        let (value, max) = run(&mut s, 2.0);
        assert_eq!(value, 100.0);
        assert!(max <= 100.0 + 0.01, "overshoot: {max}");
    }

    #[test]
    fn bouncy_overshoots_then_settles() {
        let mut s = Spring::new(0.0, 0.01);
        s.target = 100.0;
        s.config = SpringConfig::bouncy();
        let (value, max) = run(&mut s, 3.0);
        assert_eq!(value, 100.0);
        assert!(max > 101.0, "expected overshoot, max was {max}");
    }

    #[test]
    fn retarget_keeps_velocity() {
        let mut s = Spring::new(0.0, 0.01);
        s.target = 100.0;
        s.config = SpringConfig::snappy();
        for _ in 0..10 {
            s.step(1.0 / 144.0);
        }
        let v = s.velocity;
        assert!(v > 0.0);
        s.target = 0.0;
        assert_eq!(s.velocity, v);
        s.step(1.0 / 144.0);
        // Still moving forward on the first frame after reversing: momentum.
        assert!(s.velocity > 0.0);
    }

    #[test]
    fn delayed_target_waits() {
        let now = Instant::now();
        let mut a = Animated::new(0.0, 0.01);
        a.animate_to(1.0, SpringConfig::smooth(), now, Duration::from_millis(80));
        assert!(a.tick(0.016, now + Duration::from_millis(16)));
        assert_eq!(a.value(), 0.0);
        a.tick(0.016, now + Duration::from_millis(96));
        assert!(a.value() > 0.0);
    }
}
