//! Motor de animación de la isla.
//!
//! - [`spring`]: muelles amortiguados con la misma parametrización que usa
//!   Apple (`response` + `damping_fraction`).
//! - [`magnify`]: la curva de aumento por proximidad del Dock de macOS.
//! - [`island`]: la máquina de estados de la isla (reposo, hover, expandida),
//!   que combina las dos piezas anteriores.

pub mod island;
pub mod magnify;
pub mod spring;

pub use island::{ClickOutcome, Island, IslandConfig, IslandFrame, ItemFrame, Mode, Rect};
pub use magnify::{dock_layout, falloff, proximity};
pub use spring::{Spring, SpringParams};
