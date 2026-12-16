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

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::core::w;

fn main() -> windows::core::Result<()> {
    wait_for_previous();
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

/// The island restarts by starting a new copy of itself with this and its
/// process id; the copy waits for it to quit before going on.
const AFTER: &str = "--after";
/// How long the copy waits at most.
const RESTART_WAIT_MS: u32 = 5000;

/// Starts a new island that takes over once this one quits. The caller then
/// quits.
pub fn restart() {
    let started = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .args([AFTER, &std::process::id().to_string()])
            .spawn()
    });
    if let Err(error) = started {
        eprintln!("[restart] could not start a new island: {error}");
    }
}

/// When started by [`restart`], waits for the old island to quit.
fn wait_for_previous() {
    let mut args = std::env::args().skip(1);
    let Some(id) = args
        .position(|arg| arg == AFTER)
        .and_then(|_| args.next())
        .and_then(|id| id.parse::<u32>().ok())
    else {
        return;
    };
    // SAFETY: waits on a handle that is closed right after.
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, id) {
            WaitForSingleObject(process, RESTART_WAIT_MS);
            let _ = CloseHandle(process);
        }
    }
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
