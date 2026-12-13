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

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() -> windows::core::Result<()> {
    // SAFETY: called once at startup, before any window or COM object exists.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
    }
    window::run(config::load())
}
