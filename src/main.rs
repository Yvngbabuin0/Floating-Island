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

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::core::w;

fn main() -> windows::core::Result<()> {
    if already_running() {
        eprintln!("Floating Island is already running.");
        return Ok(());
    }
    // SAFETY: called once at startup, before any window or COM object exists.
    unsafe {
        // COM in a single-threaded apartment, plus drag and drop.
        OleInitialize(None)?;
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
    }
    window::run(config::load())
}

/// Whether another island runs in this session. The first one holds a named
/// mutex until it exits. The installer waits for the same name.
fn already_running() -> bool {
    // SAFETY: creates a mutex and reads the error it left. The handle stays
    // open on purpose: Windows closes it when the process ends.
    unsafe {
        CreateMutexW(None, false, w!("FloatingIsland")).is_ok()
            && GetLastError() == ERROR_ALREADY_EXISTS
    }
}
