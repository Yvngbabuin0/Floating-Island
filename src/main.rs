//! Floating Island: an Apple-style dynamic island for Windows 11.
//!
//! See `docs/ARCHITECTURE.md` for the module layout and data flow.

// No console window in release builds; keep it in debug builds for logging.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!("Floating Island only supports Windows 11.");

mod anim;
mod config;
mod island;
mod render;
mod system;
mod widgets;
mod window;

fn main() {
    // M1: create the window, set up DirectComposition and run the message loop.
}
