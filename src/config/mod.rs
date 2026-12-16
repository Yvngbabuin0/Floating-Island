//! TOML configuration, read once at startup.
//!
//! The file lives at `%APPDATA%\FloatingIsland\config.toml`, or wherever the
//! `FLOATING_ISLAND_CONFIG` environment variable points. If it doesn't exist,
//! it is created from [`DEFAULT_CONFIG`]. Missing keys take their default
//! value. If the file can't be read or parsed, the island logs why and runs
//! with the defaults, without touching the file.

use std::path::{Path, PathBuf};
use std::{fs, io};

use serde::Deserialize;

use crate::anim::SpringConfig;
use crate::island::Widget;

/// The file written on first run: every option, its default and what it does.
pub const DEFAULT_CONFIG: &str = include_str!("default.toml");

/// Overrides the config file location (useful for testing).
const PATH_VARIABLE: &str = "FLOATING_ISLAND_CONFIG";

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub position: Position,
    pub appearance: Appearance,
    pub animation: Animation,
    pub behavior: Behavior,
    pub expanded: Expanded,
    pub features: Features,
}

/// What the expanded view shows.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Expanded {
    /// The pieces, top to bottom.
    pub widgets: Vec<Widget>,
    /// Without a song, the player is left out.
    pub hide_idle_player: bool,
}

impl Default for Expanded {
    fn default() -> Self {
        Self {
            widgets: vec![Widget::Player, Widget::Shelf],
            hide_idle_player: false,
        }
    }
}

/// Offset from the top center of the primary monitor, in DIPs.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Position {
    pub offset_x: f32,
    pub offset_y: f32,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    pub style: Style,
}

/// How the island is filled.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// Black, like Apple's.
    #[default]
    Solid,
    /// A dark tint over a blur of what is behind it.
    Glass,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Animation {
    pub expand: Preset,
    pub collapse: Preset,
}

impl Default for Animation {
    fn default() -> Self {
        Self {
            expand: Preset::Snappy,
            collapse: Preset::Smooth,
        }
    }
}

/// A named spring preset from [`crate::anim`].
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    Smooth,
    Snappy,
    Bouncy,
}

impl Preset {
    pub fn spring(self) -> SpringConfig {
        match self {
            Preset::Smooth => SpringConfig::smooth(),
            Preset::Snappy => SpringConfig::snappy(),
            Preset::Bouncy => SpringConfig::bouncy(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Behavior {
    pub collapse_delay_ms: u32,
}

impl Default for Behavior {
    fn default() -> Self {
        Self {
            collapse_delay_ms: 250,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Features {
    pub gaming_mode: bool,
    pub media: bool,
    pub volume: bool,
    pub brightness: bool,
    pub battery: bool,
    pub microphone: bool,
    pub hide_windows_popup: bool,
}

impl Default for Features {
    fn default() -> Self {
        Self {
            gaming_mode: true,
            media: true,
            volume: true,
            brightness: true,
            battery: true,
            microphone: true,
            hide_windows_popup: true,
        }
    }
}

/// Parses a config file's text.
pub fn parse(text: &str) -> Result<Config, toml::de::Error> {
    toml::from_str(text)
}

/// Where the config file lives.
pub fn path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(PATH_VARIABLE) {
        return Some(PathBuf::from(path));
    }
    let app_data = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(app_data)
            .join("FloatingIsland")
            .join("config.toml"),
    )
}

/// Reads the config file, creating it on first run. Never fails: any problem
/// is logged and the defaults are used.
pub fn load() -> Config {
    let Some(path) = path() else {
        eprintln!("[config] APPDATA is not set; using defaults");
        return Config::default();
    };
    match fs::read_to_string(&path) {
        Ok(text) => match parse(&text) {
            Ok(config) => {
                eprintln!("[config] loaded {}", path.display());
                config
            }
            Err(error) => {
                eprintln!(
                    "[config] {} is not valid; using defaults:\n{error}",
                    path.display()
                );
                Config::default()
            }
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            match write_default(&path) {
                Ok(()) => eprintln!("[config] created {}", path.display()),
                Err(error) => eprintln!("[config] could not create {}: {error}", path.display()),
            }
            Config::default()
        }
        Err(error) => {
            eprintln!(
                "[config] could not read {}: {error}; using defaults",
                path.display()
            );
            Config::default()
        }
    }
}

/// Writes [`DEFAULT_CONFIG`] to `path`, creating its folder if needed.
pub fn write_default(path: &Path) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(path, DEFAULT_CONFIG)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_file_matches_defaults() {
        assert_eq!(parse(DEFAULT_CONFIG).unwrap(), Config::default());
    }

    #[test]
    fn empty_file_uses_defaults() {
        assert_eq!(parse("").unwrap(), Config::default());
    }

    #[test]
    fn expanded_view_widgets() {
        let config = parse("[expanded]\nwidgets = [\"shelf\"]\nhide_idle_player = true\n").unwrap();
        assert_eq!(config.expanded.widgets, [Widget::Shelf]);
        assert!(config.expanded.hide_idle_player);
        assert_eq!(
            Config::default().expanded.widgets,
            [Widget::Player, Widget::Shelf]
        );
        assert!(parse("[expanded]\nwidgets = [\"clock\"]\n").is_err());
    }

    #[test]
    fn glass_style() {
        let config = parse("[appearance]\nstyle = \"glass\"\n").unwrap();
        assert_eq!(config.appearance.style, Style::Glass);
        assert_eq!(Config::default().appearance.style, Style::Solid);
        assert!(parse("[appearance]\nstyle = \"acrylic\"\n").is_err());
    }

    #[test]
    fn partial_file_keeps_other_defaults() {
        let config = parse(
            "[position]\noffset_y = 12.5\n[animation]\nexpand = \"bouncy\"\n[features]\ngaming_mode = false\n",
        )
        .unwrap();
        assert_eq!(config.position.offset_x, 0.0);
        assert_eq!(config.position.offset_y, 12.5);
        assert_eq!(config.animation.expand, Preset::Bouncy);
        assert_eq!(config.animation.collapse, Preset::Smooth);
        assert!(!config.features.gaming_mode);
        assert!(config.features.media);
        assert_eq!(config.behavior.collapse_delay_ms, 250);
    }

    #[test]
    fn mistakes_are_errors() {
        // Misspelled key.
        assert!(parse("[behavior]\ncollapse_delay = 100\n").is_err());
        // Unknown preset.
        assert!(parse("[animation]\nexpand = \"wobbly\"\n").is_err());
        // Wrong type.
        assert!(parse("[features]\ngaming_mode = \"yes\"\n").is_err());
    }
}
