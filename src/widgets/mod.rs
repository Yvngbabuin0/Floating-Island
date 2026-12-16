//! Activity sources (media, volume, brightness, battery, timer, microphone).
//! Widgets only emit events.

pub mod artwork;
pub mod battery;
pub mod brightness;
pub mod media;
pub mod microphone;
pub mod monitor;
pub mod shelf;
pub mod timer;
pub mod volume;

/// What the pill shows for a moment after it changes, or the whole time for
/// a timer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Volume(volume::Volume),
    /// From 0 to 100.
    Brightness(u32),
    Battery(battery::Battery),
    Timer(timer::Reading),
    /// An app started recording: the island says which.
    Microphone,
}

impl Level {
    /// How full the bar is, from 0 to 1.
    pub fn fraction(&self) -> f32 {
        match self {
            Level::Volume(volume) => volume.level.clamp(0.0, 1.0),
            Level::Brightness(percent) => *percent as f32 / 100.0,
            Level::Battery(battery) => battery.percent as f32 / 100.0,
            Level::Timer(reading) => reading.fraction,
            Level::Microphone => 1.0,
        }
    }

    /// The number next to the bar.
    pub fn label(&self) -> String {
        match self {
            Level::Volume(volume) => volume.percent().to_string(),
            Level::Brightness(percent) => percent.to_string(),
            Level::Battery(battery) => battery.percent.to_string(),
            Level::Timer(reading) => timer::clock(reading.seconds),
            Level::Microphone => String::new(),
        }
    }

    pub fn is_same_kind(&self, other: &Level) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

#[cfg(test)]
mod tests {
    use super::volume::Volume;
    use super::*;

    #[test]
    fn levels_of_the_same_kind_share_the_bar() {
        let volume = |level| {
            Level::Volume(Volume {
                level,
                muted: false,
            })
        };
        assert!(volume(0.2).is_same_kind(&volume(0.9)));
        assert!(!volume(0.2).is_same_kind(&Level::Brightness(20)));
        assert_eq!(Level::Brightness(35).fraction(), 0.35);
        assert_eq!(Level::Brightness(35).label(), "35");
    }
}
