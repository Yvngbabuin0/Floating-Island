//! Island state machine: Idle → Compact → Expanded → Split.
//!
//! The state machine decides the target shape and content; the springs in
//! [`crate::anim`] move the current values towards it.

pub mod swap;

use std::time::{Duration, Instant};

use crate::anim::{Animated, SpringConfig};
use swap::{Look, Swap};

/// Size of the window canvas the island is drawn in, in DIPs.
pub const CANVAS_WIDTH: f32 = 460.0;
pub const CANVAS_HEIGHT: f32 = 300.0;
/// Gap between the top of the screen and the island, in DIPs.
pub const TOP_MARGIN: f32 = 10.0;
/// Corner smoothing (0 = circular corners, 1 = fully smoothed squircle).
pub const CORNER_SMOOTHING: f32 = 0.6;

/// Content waits this long after the shape starts moving.
const CONTENT_DELAY_EXPAND: Duration = Duration::from_millis(80);
/// When collapsing, the shape waits this long for the content to fade out.
const SHAPE_DELAY_COLLAPSE: Duration = Duration::from_millis(40);
/// Pressed scale.
const PRESS_SCALE: f32 = 0.97;
/// With reduced motion, content fades in and out with this instead of
/// scaling and blurring, and the shape doesn't animate at all.
const REDUCED_FADE: SpringConfig = SpringConfig {
    stiffness: 986.96, // SpringConfig::new(0.2, 0.0)
    damping: 62.83,
};
/// Bars in the waveform, and their height range in DIPs.
pub const WAVE_BARS: usize = 4;
const WAVE_MIN: f32 = 3.0;
const WAVE_MAX: f32 = 17.0;
/// The waveform repeats after this many seconds, with no visible jump: every
/// bar completes a whole number of cycles in it.
const WAVE_PERIOD: f32 = 20.0;
/// Two sines per bar: (cycles per period, phase).
const WAVE_SINES: [[(f32, f32); 2]; WAVE_BARS] = [
    [(23.0, 0.0), (41.0, 1.3)],
    [(31.0, 2.1), (53.0, 0.4)],
    [(27.0, 4.0), (47.0, 2.9)],
    [(19.0, 5.2), (37.0, 3.6)],
];
/// Longest waveform step; avoids a jump after it was stopped.
const WAVE_MAX_STEP: f32 = 0.1;
/// How long the old artwork waits for a new one that hasn't arrived.
const ARTWORK_WAIT: Duration = Duration::from_millis(600);
/// When the song changes, the text follows the artwork after this long.
const TEXT_DELAY: Duration = Duration::from_millis(60);
/// The level bar follows the volume keys closely, without overshooting.
const LEVEL_SPRING: SpringConfig = SpringConfig {
    stiffness: 986.96, // SpringConfig::new(0.2, 0.0)
    damping: 62.83,
};
/// Radius of the split bubble, and its gap to the main pill, in DIPs.
const BUBBLE_RADIUS: f32 = 20.0;
const BUBBLE_GAP: f32 = 8.0;
/// The bubble starts at this share of its size, hidden inside the main pill.
const BUBBLE_START_SIZE: f32 = 0.7;
/// Most blur used to join the two shapes like liquid, in DIPs.
const GOO_BLUR: f32 = 6.0;
/// Incoming content starts at this scale and blur.
const CONTENT_START_SCALE: f32 = 0.92;
const CONTENT_START_BLUR: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Compact,
    /// The volume or another level, for a moment after it changes.
    Level,
    /// The song stays in the main pill and the level gets its own bubble.
    Split,
    /// A level that needs attention, bigger: a timer that ended.
    Alert,
    Expanded,
}

impl State {
    fn rank(self) -> u8 {
        match self {
            State::Idle => 0,
            State::Compact | State::Level | State::Split | State::Alert => 1,
            State::Expanded => 2,
        }
    }

    /// Target width, height and corner radius in DIPs.
    fn shape(self) -> (f32, f32, f32) {
        match self {
            State::Idle => (126.0, 36.0, 18.0),
            State::Compact | State::Level | State::Split => (240.0, 40.0, 20.0),
            State::Alert => (240.0, 56.0, 28.0),
            State::Expanded => (400.0, 180.0, 44.0),
        }
    }

    /// Target of [`Island::split`].
    fn split(self) -> f32 {
        if self == State::Split { 1.0 } else { 0.0 }
    }

    fn content(self) -> Content {
        match self {
            State::Idle => Content::None,
            State::Compact | State::Split => Content::Compact,
            State::Level | State::Alert => Content::Level,
            State::Expanded => Content::Expanded,
        }
    }
}

/// Which content is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    None,
    Compact,
    Level,
    Expanded,
}

/// Everything the renderer needs for one frame, in canvas DIPs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub center_x: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    pub scale: f32,
    pub content: Content,
    pub content_opacity: f32,
    pub content_scale: f32,
    pub content_blur: f32,
    /// Height of each waveform bar.
    pub wave: [f32; WAVE_BARS],
    /// The artwork, and the title and artist, while the song changes.
    pub artwork: Look,
    pub text: Look,
    /// How full the level bar is, from 0 to 1.
    pub level: f32,
    pub bubble: Option<Bubble>,
    /// What the expanded view shows, and where.
    pub layout: Layout,
}

/// The second bubble of [`State::Split`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bubble {
    pub center_x: f32,
    pub center_y: f32,
    pub radius: f32,
    /// Blur that joins it to the main pill; 0 once they are apart.
    pub goo: f32,
    pub opacity: f32,
    pub content_opacity: f32,
}

impl Frame {
    /// The bounds of the island and its bubble with `scale` applied, as (left, top, right, bottom).
    pub fn bounds(&self) -> (f32, f32, f32, f32) {
        let w = self.width * self.scale;
        let h = self.height * self.scale;
        let cy = self.top + self.height / 2.0;
        let mut right = self.center_x + w / 2.0;
        let mut margin = 0.0;
        if let Some(bubble) = self.bubble {
            let reach = bubble.center_x + bubble.radius - self.center_x;
            right = right.max(self.center_x + reach * self.scale);
            // The liquid swells a little over the edges of the shapes.
            margin = bubble.goo / 2.0;
        }
        (
            self.center_x - w / 2.0 - margin,
            cy - h / 2.0 - margin,
            right + margin,
            cy + h / 2.0 + margin,
        )
    }
}

/// A piece of the expanded view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Widget {
    /// The song, its progress and the playback buttons.
    Player,
    /// The files on the shelf.
    Shelf,
}

impl Widget {
    pub const ALL: [Widget; 2] = [Widget::Player, Widget::Shelf];

    /// As written in the config file.
    pub fn name(self) -> &'static str {
        match self {
            Widget::Player => "player",
            Widget::Shelf => "shelf",
        }
    }
}

/// Where the pieces of the expanded view go, top to bottom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// Top of the player, from the island's top; `None` without it.
    pub player: Option<f32>,
    /// Top of the shelf's row, from the island's top; `None` without it.
    pub shelf: Option<f32>,
    /// A line between the two, from the island's top.
    pub separator: Option<f32>,
    pub height: f32,
}

impl Layout {
    const PLAYER_HEIGHT: f32 = 180.0;
    /// The shelf's row, with room under it.
    const SHELF_HEIGHT: f32 = 76.0;
    /// Room above the shelf when it comes first.
    const SHELF_TOP: f32 = 12.0;

    /// The pieces in `order` that are shown. With none, the player shows, so
    /// the expanded view is never empty.
    pub fn new(order: &[Widget], player: bool, shelf: bool) -> Self {
        let mut shown: Vec<Widget> = Vec::new();
        for widget in order {
            let on = match widget {
                Widget::Player => player,
                Widget::Shelf => shelf,
            };
            if on && !shown.contains(widget) {
                shown.push(*widget);
            }
        }
        if shown.is_empty() {
            shown.push(Widget::Player);
        }
        let mut layout = Self {
            player: None,
            shelf: None,
            separator: None,
            height: 0.0,
        };
        for (index, widget) in shown.iter().enumerate() {
            if index > 0 {
                layout.separator = Some(layout.height - 6.0);
            }
            match widget {
                Widget::Player => {
                    layout.player = Some(layout.height);
                    layout.height += Self::PLAYER_HEIGHT;
                }
                Widget::Shelf => {
                    let room = if index == 0 { Self::SHELF_TOP } else { 0.0 };
                    layout.shelf = Some(layout.height + room);
                    layout.height += room + Self::SHELF_HEIGHT;
                }
            }
        }
        layout
    }
}

impl Default for Layout {
    fn default() -> Self {
        Self::new(&[Widget::Player], true, false)
    }
}

/// The files on the shelf, in a row in the expanded view.
pub struct ShelfRow;

impl ShelfRow {
    /// Width of one file, in DIPs.
    pub const TILE_WIDTH: f32 = 60.0;
    /// Room on each side of the row.
    const MARGIN: f32 = 20.0;
    /// Height of a file: icon and name.
    pub const TILE_HEIGHT: f32 = 66.0;

    /// Top of the row, if the expanded view shows it.
    pub fn top(frame: &Frame) -> Option<f32> {
        Some(frame.top + frame.layout.shelf?)
    }

    /// Left edge of a file's tile.
    pub fn tile_left(frame: &Frame, index: usize) -> f32 {
        frame.center_x - frame.width / 2.0 + Self::MARGIN + index as f32 * Self::TILE_WIDTH
    }

    /// The file at a point of the canvas, out of `count`.
    pub fn at(x: f32, y: f32, frame: &Frame, count: usize) -> Option<usize> {
        if frame.content != Content::Expanded {
            return None;
        }
        let top = Self::top(frame)?;
        if y < top || y >= top + Self::TILE_HEIGHT || y >= frame.top + frame.height {
            return None;
        }
        let index = ((x - Self::tile_left(frame, 0)) / Self::TILE_WIDTH).floor();
        (index >= 0.0 && (index as usize) < count).then_some(index as usize)
    }
}

/// The buttons in the expanded view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Previous,
    PlayPause,
    Next,
}

impl Button {
    pub const ALL: [Button; 3] = [Button::Previous, Button::PlayPause, Button::Next];
    /// Radius of the area that reacts to the pointer, in DIPs.
    pub const RADIUS: f32 = 19.0;

    /// Center of the button in canvas DIPs.
    pub fn center(self, frame: &Frame) -> (f32, f32) {
        let offset = match self {
            Button::Previous => -60.0,
            Button::PlayPause => 0.0,
            Button::Next => 60.0,
        };
        let player = frame.layout.player.unwrap_or(0.0);
        (frame.center_x + offset, frame.top + player + 146.0)
    }

    /// The button at a point of the canvas, if the expanded view shows one.
    pub fn at(x: f32, y: f32, frame: &Frame) -> Option<Button> {
        if frame.content != Content::Expanded || frame.layout.player.is_none() {
            return None;
        }
        Button::ALL.into_iter().find(|button| {
            let (cx, cy) = button.center(frame);
            (x - cx).hypot(y - cy) <= Button::RADIUS
        })
    }
}

pub struct Island {
    state: State,
    width: Animated,
    height: Animated,
    radius: Animated,
    press: Animated,
    content: Content,
    pending_content: Option<(Content, Instant)>,
    content_opacity: Animated,
    content_scale: Animated,
    content_blur: Animated,
    /// Shape springs for growing and shrinking (from the config).
    expand: SpringConfig,
    collapse: SpringConfig,
    /// Windows' animation effects are off: fade instead of moving.
    reduced_motion: bool,
    artwork: Swap,
    text: Swap,
    level: Animated,
    /// How far the bubble is: 0 is inside the main pill, 1 is apart. With
    /// reduced motion it is the bubble's opacity.
    split: Animated,
    playing: bool,
    /// How tall the waveform is: 0 is flat (paused), 1 is full.
    wave_level: Animated,
    /// Position in the waveform, in seconds, and when it last moved.
    wave_time: f32,
    wave_moved: Option<Instant>,
    /// What the expanded view shows.
    layout: Layout,
}

impl Default for Island {
    fn default() -> Self {
        Self::new(SpringConfig::snappy(), SpringConfig::smooth())
    }
}

impl Island {
    /// A new island in Idle, using `expand` and `collapse` for the shape.
    pub fn new(expand: SpringConfig, collapse: SpringConfig) -> Self {
        let (w, h, r) = State::Idle.shape();
        Self {
            expand,
            collapse,
            reduced_motion: false,
            state: State::Idle,
            width: Animated::new(w, 0.05),
            height: Animated::new(h, 0.05),
            radius: Animated::new(r, 0.05),
            press: Animated::new(1.0, 0.0005),
            content: Content::None,
            pending_content: None,
            content_opacity: Animated::new(0.0, 0.002),
            content_scale: Animated::new(1.0, 0.0005),
            content_blur: Animated::new(0.0, 0.02),
            artwork: Swap::new(),
            text: Swap::new(),
            level: Animated::new(0.0, 0.001),
            split: Animated::new(0.0, 0.001),
            playing: false,
            wave_level: Animated::new(0.0, 0.002),
            wave_time: 0.0,
            wave_moved: None,
            layout: Layout::default(),
        }
    }

    /// Changes what the expanded view shows. Returns whether it animates.
    pub fn set_layout(&mut self, layout: Layout, now: Instant) -> bool {
        if layout == self.layout {
            return false;
        }
        let grows = layout.height > self.layout.height;
        self.layout = layout;
        if self.state != State::Expanded {
            return false;
        }
        let (_, height, _) = self.shape_of(self.state);
        if self.reduced_motion {
            self.height.set(height);
        } else {
            let config = if grows { self.expand } else { self.collapse };
            self.height.animate_to(height, config, now, Duration::ZERO);
        }
        true
    }

    /// Target width, height and corner radius of a state, in DIPs.
    fn shape_of(&self, state: State) -> (f32, f32, f32) {
        let (width, height, radius) = state.shape();
        if state == State::Expanded {
            (
                width,
                self.layout.height,
                radius.min(self.layout.height / 2.0),
            )
        } else {
            (width, height, radius)
        }
    }

    /// Switches between springs and plain fades. Turning it on mid-animation
    /// jumps every moving property to where it was going.
    pub fn set_reduced_motion(&mut self, on: bool) {
        self.reduced_motion = on;
        if on {
            let (w, h, r) = self.shape_of(self.state);
            self.width.set(w);
            self.height.set(h);
            self.radius.set(r);
            self.press.set(1.0);
            self.split.set(self.state.split());
            self.content_scale.set(1.0);
            self.content_blur.set(0.0);
            self.wave_level.set(if self.playing { 1.0 } else { 0.0 });
        }
    }

    /// Raises the waveform while something plays and flattens it otherwise.
    /// Returns `true` if anything changed.
    pub fn set_playing(&mut self, playing: bool, now: Instant) -> bool {
        if playing == self.playing {
            return false;
        }
        self.playing = playing;
        let level = if playing { 1.0 } else { 0.0 };
        if self.reduced_motion {
            self.wave_level.set(level);
        } else {
            self.wave_level
                .animate_to(level, SpringConfig::smooth(), now, Duration::ZERO);
        }
        true
    }

    /// Moves the level bar, or places it at once with `animated` off.
    pub fn set_level(&mut self, level: f32, animated: bool, now: Instant) {
        if animated && !self.reduced_motion {
            self.level
                .animate_to(level, LEVEL_SPRING, now, Duration::ZERO);
        } else {
            self.level.set(level);
        }
    }

    /// Whether any content is on screen, so changing it should be animated.
    pub fn shows_content(&self) -> bool {
        self.content != Content::None
    }

    /// Starts replacing the artwork. `ready` is whether the new one is already
    /// known: many players send it a moment after the title, so without it the
    /// old one stays a little longer.
    pub fn change_artwork(&mut self, ready: bool, now: Instant) {
        let delay = if ready { Duration::ZERO } else { ARTWORK_WAIT };
        self.artwork.start(now, delay, self.reduced_motion);
    }

    pub fn keep_artwork(&mut self, now: Instant) {
        self.artwork.cancel(now);
    }

    /// Starts replacing the title and artist, right after the artwork.
    pub fn change_text(&mut self, now: Instant) {
        self.text.start(now, TEXT_DELAY, self.reduced_motion);
    }

    pub fn keep_text(&mut self, now: Instant) {
        self.text.cancel(now);
    }

    /// Whether the new artwork, and the new text, take their place now.
    pub fn take_swaps(&mut self, now: Instant) -> (bool, bool) {
        (
            self.artwork.take(now, self.reduced_motion),
            self.text.take(now, self.reduced_motion),
        )
    }

    /// Ends both changes at once.
    pub fn finish_swaps(&mut self) {
        self.artwork.finish();
        self.text.finish();
    }

    /// Whether the waveform is on screen and moving, so it needs frames even
    /// when every spring has settled.
    pub fn wave_is_moving(&self) -> bool {
        self.playing && !self.reduced_motion && matches!(self.state, State::Compact | State::Split)
    }

    /// Moves the waveform forward to `now`.
    pub fn advance_wave(&mut self, now: Instant) {
        if let Some(last) = self.wave_moved
            && !self.reduced_motion
        {
            let dt = (now - last).as_secs_f32().min(WAVE_MAX_STEP);
            self.wave_time = (self.wave_time + dt) % WAVE_PERIOD;
        }
        self.wave_moved = Some(now);
    }

    fn wave(&self) -> [f32; WAVE_BARS] {
        let turn = std::f32::consts::TAU * self.wave_time / WAVE_PERIOD;
        let level = self.wave_level.value().clamp(0.0, 1.0);
        WAVE_SINES.map(|[(slow, a), (fast, b)]| {
            let height = 0.5 + 0.3 * (slow * turn + a).sin() + 0.2 * (fast * turn + b).sin();
            WAVE_MIN + (WAVE_MAX - WAVE_MIN) * height * level
        })
    }

    pub fn state(&self) -> State {
        self.state
    }

    /// Changes the target state. Returns `true` if anything changed.
    pub fn set_state(&mut self, state: State, now: Instant) -> bool {
        if state == self.state {
            return false;
        }
        let expanding = state.rank() > self.state.rank();
        self.state = state;

        let (w, h, r) = self.shape_of(state);
        let split = state.split();
        // Splitting leaves the song alone.
        let content = self.pending_content.map_or(self.content, |(next, _)| next);
        let changes_content = state.content() != content;
        if self.reduced_motion {
            // The shape changes at once; only opacity animates.
            self.width.set(w);
            self.height.set(h);
            self.radius.set(r);
            self.split
                .animate_to(split, REDUCED_FADE, now, Duration::ZERO);
            if changes_content {
                self.content_opacity
                    .animate_to(0.0, REDUCED_FADE, now, Duration::ZERO);
                self.pending_content = Some((state.content(), now + CONTENT_DELAY_EXPAND));
            }
            return true;
        }
        let (config, shape_delay) = if expanding {
            (self.expand, Duration::ZERO)
        } else {
            (self.collapse, SHAPE_DELAY_COLLAPSE)
        };
        self.width.animate_to(w, config, now, shape_delay);
        self.height.animate_to(h, config, now, shape_delay);
        self.radius.animate_to(r, config, now, shape_delay);
        let split_config = match state {
            State::Split => self.expand,
            // Out of the way before the pill outgrows it.
            State::Expanded => SpringConfig::fade_out(),
            _ => self.collapse,
        };
        self.split
            .animate_to(split, split_config, now, Duration::ZERO);

        // Current content leaves quickly; the new content follows the shape.
        if changes_content {
            self.content_opacity
                .animate_to(0.0, SpringConfig::fade_out(), now, Duration::ZERO);
            self.pending_content = Some((state.content(), now + CONTENT_DELAY_EXPAND));
        }
        true
    }

    /// Press feedback: squash while pressed, rebound on release.
    pub fn set_pressed(&mut self, pressed: bool, now: Instant) {
        if self.reduced_motion {
            return;
        }
        let (target, config) = if pressed {
            (PRESS_SCALE, SpringConfig::snappy())
        } else {
            (1.0, SpringConfig::bouncy())
        };
        self.press.animate_to(target, config, now, Duration::ZERO);
    }

    /// Advances every spring. Returns `true` while anything is still moving.
    pub fn tick(&mut self, dt: f32, now: Instant) -> bool {
        self.advance_wave(now);
        let mut moving = false;
        if let Some((content, at)) = self.pending_content
            && now >= at
        {
            self.pending_content = None;
            self.content = content;
            if content != Content::None && self.reduced_motion {
                self.content_scale.set(1.0);
                self.content_blur.set(0.0);
                self.content_opacity
                    .animate_to(1.0, REDUCED_FADE, now, Duration::ZERO);
            } else if content != Content::None {
                self.content_scale.set(CONTENT_START_SCALE);
                self.content_blur.set(CONTENT_START_BLUR);
                self.content_opacity.animate_to(
                    1.0,
                    SpringConfig::new(0.35, 0.0),
                    now,
                    Duration::ZERO,
                );
                self.content_scale
                    .animate_to(1.0, SpringConfig::snappy(), now, Duration::ZERO);
                self.content_blur.animate_to(
                    0.0,
                    SpringConfig::new(0.35, 0.0),
                    now,
                    Duration::ZERO,
                );
            }
        }
        for value in [
            &mut self.width,
            &mut self.height,
            &mut self.radius,
            &mut self.press,
            &mut self.content_opacity,
            &mut self.content_scale,
            &mut self.content_blur,
            &mut self.wave_level,
            &mut self.level,
            &mut self.split,
        ] {
            moving |= value.tick(dt, now);
        }
        moving |= self.artwork.tick(dt, now);
        moving |= self.text.tick(dt, now);
        moving || self.pending_content.is_some()
    }

    /// One line with every spring's value and velocity, for tuning.
    #[cfg(debug_assertions)]
    pub fn debug_readout(&self) -> String {
        [
            ("w", &self.width),
            ("h", &self.height),
            ("r", &self.radius),
            ("press", &self.press),
            ("op", &self.content_opacity),
            ("cs", &self.content_scale),
            ("blur", &self.content_blur),
        ]
        .iter()
        .map(|(name, a)| format!("{name} {:7.2} {:+8.1}", a.spring.value, a.spring.velocity))
        .collect::<Vec<_>>()
        .join(" |")
    }

    pub fn frame(&self) -> Frame {
        Frame {
            center_x: CANVAS_WIDTH / 2.0,
            top: TOP_MARGIN,
            width: self.width.value().max(1.0),
            height: self.height.value().max(1.0),
            radius: self.radius.value().max(0.0),
            scale: self.press.value(),
            content: self.content,
            content_opacity: self.content_opacity.value().clamp(0.0, 1.0),
            content_scale: self.content_scale.value(),
            content_blur: self.content_blur.value().max(0.0),
            wave: self.wave(),
            artwork: self.artwork.look(),
            text: self.text.look(),
            level: self.level.value().clamp(0.0, 1.0),
            bubble: self.bubble(),
            layout: self.layout,
        }
    }

    /// Like [`Frame::bounds`], for where the current animation is heading.
    pub fn target_bounds(&self) -> (f32, f32, f32, f32) {
        let (width, height, _) = self.shape_of(self.state);
        let left = (CANVAS_WIDTH - width) / 2.0;
        let bubble = (BUBBLE_GAP + 2.0 * BUBBLE_RADIUS) * self.state.split();
        let right = left + width + bubble;
        (left, TOP_MARGIN, right, TOP_MARGIN + height)
    }

    fn bubble(&self) -> Option<Bubble> {
        let split = self.split.value();
        if split <= 0.002 {
            return None;
        }
        let right = (CANVAS_WIDTH + self.width.value()) / 2.0;
        let apart = BUBBLE_RADIUS + BUBBLE_GAP;
        let center_y = TOP_MARGIN + BUBBLE_RADIUS;
        if self.reduced_motion {
            let opacity = split.min(1.0);
            return Some(Bubble {
                center_x: right + apart,
                center_y,
                radius: BUBBLE_RADIUS,
                goo: 0.0,
                opacity,
                content_opacity: opacity,
            });
        }
        let size = BUBBLE_START_SIZE + (1.0 - BUBBLE_START_SIZE) * split.min(1.0);
        let radius = BUBBLE_RADIUS * size;
        // From just inside the right end of the main pill. It can't leave the
        // canvas, even if the pill grows meanwhile.
        let center_x = right - BUBBLE_RADIUS + (BUBBLE_RADIUS + apart) * split;
        // The liquid appears early and lets go just before the end, so both
        // shapes are exact when they stop.
        let goo = GOO_BLUR * (split * 5.0).min(1.0) * (1.0 - smoothstep(0.85, 1.0, split));
        Some(Bubble {
            center_x: center_x.min(CANVAS_WIDTH - radius - 1.0),
            center_y,
            radius,
            goo,
            opacity: 1.0,
            content_opacity: smoothstep(0.6, 1.0, split),
        })
    }
}

/// 0 up to `from`, 1 after `to`, and a smooth ramp in between.
fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_of_the_expanded_view() {
        use Widget::{Player, Shelf};
        let both = Layout::new(&[Player, Shelf], true, true);
        assert_eq!(
            (both.player, both.shelf, both.separator),
            (Some(0.0), Some(180.0), Some(174.0))
        );
        assert_eq!(both.height, 256.0);

        let shelf_first = Layout::new(&[Shelf, Player], true, true);
        assert_eq!(shelf_first.shelf, Some(12.0));
        assert_eq!(shelf_first.player, Some(88.0));
        assert_eq!(shelf_first.separator, Some(82.0));
        assert_eq!(shelf_first.height, 268.0);

        // A piece with nothing to show leaves no gap.
        let player_only = Layout::new(&[Player, Shelf], true, false);
        assert_eq!(
            (player_only.shelf, player_only.separator, player_only.height),
            (None, None, 180.0)
        );
        let shelf_only = Layout::new(&[Player, Shelf], false, true);
        assert_eq!(
            (shelf_only.player, shelf_only.shelf, shelf_only.height),
            (None, Some(12.0), 88.0)
        );

        // Never empty; repeats count once.
        assert_eq!(Layout::new(&[Shelf], false, false), Layout::default());
        assert_eq!(Layout::new(&[], true, true), Layout::default());
        assert_eq!(
            Layout::new(&[Player, Player], true, true),
            Layout::default()
        );
    }

    fn settle(island: &mut Island, start: Instant) -> Instant {
        let dt = Duration::from_micros(6944); // 144 Hz
        let mut now = start;
        for _ in 0..2000 {
            now += dt;
            if !island.tick(dt.as_secs_f32(), now) {
                return now;
            }
        }
        panic!("island never settled");
    }

    #[test]
    fn expands_and_settles_on_target_shape() {
        let mut island = Island::default();
        let now = Instant::now();
        assert!(island.set_state(State::Expanded, now));
        settle(&mut island, now);
        let f = island.frame();
        assert_eq!((f.width, f.height, f.radius), State::Expanded.shape());
        assert_eq!(f.content, Content::Expanded);
        assert_eq!(f.content_opacity, 1.0);
        assert_eq!(f.content_blur, 0.0);
    }

    #[test]
    fn collapse_removes_content() {
        let mut island = Island::default();
        let now = Instant::now();
        island.set_state(State::Compact, now);
        let now = settle(&mut island, now);
        island.set_state(State::Idle, now);
        settle(&mut island, now);
        let f = island.frame();
        assert_eq!(f.content, Content::None);
        assert_eq!((f.width, f.height), (126.0, 36.0));
    }

    #[test]
    #[cfg(debug_assertions)]
    fn debug_readout_keeps_a_fixed_width() {
        // The console line is overwritten in place, so it must not shrink.
        let mut island = Island::default();
        let now = Instant::now();
        let idle = island.debug_readout();
        island.set_state(State::Expanded, now);
        island.tick(0.05, now + Duration::from_millis(100));
        let moving = island.debug_readout();
        assert_eq!(idle.len(), moving.len(), "{idle}\n{moving}");
        assert!(moving.contains("press"));
    }

    #[test]
    fn uses_the_configured_springs() {
        // A bouncy expand overshoots the target width; the default doesn't
        // overshoot as much.
        let peak = |island: &mut Island| {
            let start = Instant::now();
            island.set_state(State::Expanded, start);
            let dt = Duration::from_micros(6944);
            let mut now = start;
            let mut max: f32 = 0.0;
            for _ in 0..1000 {
                now += dt;
                island.tick(dt.as_secs_f32(), now);
                max = max.max(island.frame().width);
            }
            max
        };
        let snappy = peak(&mut Island::default());
        let bouncy = peak(&mut Island::new(
            SpringConfig::bouncy(),
            SpringConfig::smooth(),
        ));
        assert!(bouncy > snappy, "bouncy {bouncy} vs snappy {snappy}");
    }

    #[test]
    fn reduced_motion_snaps_the_shape_and_fades_the_content() {
        let mut island = Island::default();
        island.set_reduced_motion(true);
        let start = Instant::now();
        island.set_state(State::Expanded, start);
        // The shape is already there before the first frame.
        let f = island.frame();
        assert_eq!((f.width, f.height, f.radius), State::Expanded.shape());

        // No squash on press.
        island.set_pressed(true, start);
        assert_eq!(island.frame().scale, 1.0);

        // Content only fades: never scaled or blurred on the way in.
        let dt = Duration::from_micros(6944);
        let mut now = start;
        for _ in 0..400 {
            now += dt;
            island.tick(dt.as_secs_f32(), now);
            let f = island.frame();
            assert_eq!(f.content_scale, 1.0);
            assert_eq!(f.content_blur, 0.0);
            assert_eq!(f.width, 400.0);
        }
        let f = island.frame();
        assert_eq!(f.content, Content::Expanded);
        assert_eq!(f.content_opacity, 1.0);
    }

    #[test]
    fn turning_reduced_motion_on_mid_animation_finishes_the_shape() {
        let mut island = Island::default();
        let now = Instant::now();
        island.set_state(State::Expanded, now);
        island.tick(0.05, now + Duration::from_millis(50));
        assert!(island.frame().width < 400.0);
        island.set_reduced_motion(true);
        assert_eq!(island.frame().width, 400.0);
    }

    #[test]
    fn reduced_fade_matches_its_preset() {
        let preset = SpringConfig::new(0.2, 0.0);
        assert!((REDUCED_FADE.stiffness - preset.stiffness).abs() < 0.01);
        assert!((REDUCED_FADE.damping - preset.damping).abs() < 0.01);
    }

    #[test]
    fn wave_moves_only_while_playing_in_compact() {
        let mut island = Island::default();
        let mut now = Instant::now();
        assert_eq!(island.frame().wave, [WAVE_MIN; WAVE_BARS]);
        island.set_playing(true, now);
        assert!(!island.wave_is_moving());
        island.set_state(State::Compact, now);
        assert!(island.wave_is_moving());

        let dt = Duration::from_millis(7);
        while island.tick(dt.as_secs_f32(), now) {
            now += dt;
        }
        // Springs have settled; the waveform still moves, within its range.
        let before = island.frame().wave;
        for _ in 0..2000 {
            now += Duration::from_millis(33);
            island.advance_wave(now);
            for height in island.frame().wave {
                assert!((WAVE_MIN..=WAVE_MAX).contains(&height), "{height}");
            }
        }
        assert_ne!(before, island.frame().wave);

        // Pausing flattens it, and nothing moves afterwards.
        island.set_playing(false, now);
        assert!(!island.wave_is_moving());
        while island.tick(dt.as_secs_f32(), now) {
            now += dt;
        }
        assert_eq!(island.frame().wave, [WAVE_MIN; WAVE_BARS]);
    }

    #[test]
    fn wave_repeats_without_a_jump() {
        let mut island = Island::default();
        island.wave_level.set(1.0);
        let start = island.wave();
        island.wave_time = WAVE_PERIOD;
        for (a, b) in start.iter().zip(island.wave()) {
            assert!((a - b).abs() < 0.01, "{a} vs {b}");
        }
    }

    #[test]
    fn reduced_motion_keeps_the_wave_still() {
        let mut island = Island::default();
        island.set_reduced_motion(true);
        let now = Instant::now();
        island.set_state(State::Compact, now);
        island.set_playing(true, now);
        assert!(!island.wave_is_moving());
        let before = island.frame().wave;
        assert_ne!(before, [WAVE_MIN; WAVE_BARS]);
        island.advance_wave(now);
        island.advance_wave(now + Duration::from_millis(50));
        assert_eq!(before, island.frame().wave);
    }

    #[test]
    fn buttons_react_only_in_the_expanded_view() {
        let mut island = Island::default();
        let (x, y) = Button::Next.center(&island.frame());
        assert_eq!(Button::at(x, y, &island.frame()), None);

        let mut now = Instant::now();
        island.set_state(State::Expanded, now);
        for _ in 0..400 {
            now += Duration::from_millis(7);
            island.tick(0.007, now);
        }
        let frame = island.frame();
        for button in Button::ALL {
            let (x, y) = button.center(&frame);
            assert_eq!(Button::at(x, y, &frame), Some(button));
            assert_eq!(Button::at(x, y + Button::RADIUS + 1.0, &frame), None);
            // Inside the island, not cut off by its edge.
            assert!(y + Button::RADIUS < frame.top + frame.height);
        }
        // Halfway between two buttons there is none.
        assert_eq!(Button::at(x - 30.0, y, &frame), None);
    }

    #[test]
    fn level_replaces_the_compact_view_without_changing_the_shape() {
        let mut island = Island::default();
        let mut now = Instant::now();
        let settle = |island: &mut Island, now: &mut Instant| {
            for _ in 0..400 {
                *now += Duration::from_millis(7);
                let moving = island.tick(0.007, *now);
                let level = island.frame().level;
                assert!((0.0..=0.8).contains(&level), "overshoot: {level}");
                if !moving {
                    break;
                }
            }
        };
        island.set_level(0.3, false, now);
        assert_eq!(island.frame().level, 0.3);
        island.set_state(State::Compact, now);
        settle(&mut island, &mut now);

        island.set_state(State::Level, now);
        island.set_level(0.8, true, now);
        assert_eq!(island.frame().level, 0.3);
        settle(&mut island, &mut now);
        let frame = island.frame();
        assert_eq!(frame.content, Content::Level);
        assert_eq!(frame.level, 0.8);
        let shape = (frame.width, frame.height, frame.radius);
        assert_eq!(shape, State::Compact.shape());
    }

    #[test]
    fn splits_and_merges_without_touching_the_song() {
        let mut island = Island::default();
        let mut now = Instant::now();
        island.set_state(State::Compact, now);
        now = settle(&mut island, now);
        let compact = island.frame();
        assert_eq!(compact.bubble, None);

        let mut goo: f32 = 0.0;
        for state in [State::Split, State::Compact] {
            island.set_state(state, now);
            while island.tick(0.007, now) {
                now += Duration::from_millis(7);
                let frame = island.frame();
                let same = Frame {
                    bubble: None,
                    wave: compact.wave,
                    ..frame
                };
                assert_eq!(same, compact);
                let (left, top, right, bottom) = frame.bounds();
                assert!(left >= 0.0 && top >= 0.0);
                assert!(right <= CANVAS_WIDTH && bottom <= CANVAS_HEIGHT);
                goo = goo.max(frame.bubble.map_or(0.0, |bubble| bubble.goo));
            }
            if state == State::Split {
                let bubble = island.frame().bubble.unwrap();
                assert_eq!((bubble.goo, bubble.content_opacity), (0.0, 1.0));
                let main_edge = compact.center_x + compact.width / 2.0;
                let gap = bubble.center_x - bubble.radius - main_edge;
                assert!((gap - BUBBLE_GAP).abs() < 0.01, "{gap}");
            }
        }
        assert!(goo > GOO_BLUR * 0.9, "never looked liquid: {goo}");
        assert_eq!(island.frame(), compact);
    }

    #[test]
    fn target_bounds_match_where_the_animation_ends() {
        let mut island = Island::default();
        let mut now = Instant::now();
        for state in [
            State::Compact,
            State::Split,
            State::Expanded,
            State::Level,
            State::Idle,
        ] {
            island.set_state(state, now);
            let target = island.target_bounds();
            now = settle(&mut island, now);
            assert_eq!(island.frame().bounds(), target, "{state:?}");
        }
    }

    #[test]
    fn expanding_while_split_stays_inside_the_canvas() {
        let mut island = Island::default();
        let mut now = Instant::now();
        island.set_state(State::Split, now);
        now = settle(&mut island, now);
        island.set_state(State::Expanded, now);
        while island.tick(0.007, now) {
            now += Duration::from_millis(7);
            if let Some(bubble) = island.frame().bubble {
                assert!(bubble.center_x + bubble.radius <= CANVAS_WIDTH);
            }
        }
        assert_eq!(island.frame().bubble, None);
    }

    #[test]
    fn reduced_motion_fades_the_bubble_in_place() {
        let mut island = Island::default();
        island.set_reduced_motion(true);
        let mut now = Instant::now();
        island.set_state(State::Split, now);
        let mut positions = Vec::new();
        while island.tick(0.007, now) {
            now += Duration::from_millis(7);
            if let Some(bubble) = island.frame().bubble {
                assert_eq!(bubble.goo, 0.0);
                positions.push(bubble.center_x);
            }
        }
        assert!(positions.iter().all(|x| *x == positions[0]));
        assert_eq!(island.frame().bubble.unwrap().opacity, 1.0);
    }

    #[test]
    fn same_state_is_a_no_op() {
        let mut island = Island::default();
        assert!(!island.set_state(State::Idle, Instant::now()));
    }
}
