//! The brightness of the monitor the island is on, over DDC/CI.
//!
//! Monitors don't say when their brightness changes, so it is only read and
//! set when the pointer scrolls over the island. Each DDC/CI call takes about
//! 50 ms, so a background thread makes them. It starts on the first scroll,
//! and waits without using the CPU between scrolls.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, SetMonitorBrightness,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{Error, Result};

/// The brightness to show, from 0 to 100, in `wparam`.
pub const WM_MONITOR_BRIGHTNESS: u32 = WM_APP + 10;

/// How much one notch of the wheel changes, in percent.
const STEP: u32 = 5;

/// After this long without scrolling, the monitor is found and read again:
/// its own buttons may have changed it meanwhile.
const SESSION: Duration = Duration::from_secs(3);

/// Changes the brightness of the monitor the island is on.
pub struct MonitorBrightness {
    hwnd: isize,
    steps: Option<Sender<i32>>,
}

impl MonitorBrightness {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd: hwnd.0 as isize,
            steps: None,
        }
    }

    /// Brighter by `steps` notches of the wheel, or darker if negative.
    pub fn step(&mut self, steps: i32) {
        if let Some(sender) = &self.steps
            && sender.send(steps).is_ok()
        {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let hwnd = self.hwnd;
        let thread = std::thread::Builder::new()
            .name("monitor brightness".into())
            .spawn(move || run(hwnd, &receiver));
        if let Err(error) = thread {
            eprintln!("[monitor] could not start: {error}");
            return;
        }
        let _ = sender.send(steps);
        self.steps = Some(sender);
    }
}

fn run(hwnd: isize, steps: &Receiver<i32>) {
    // Each pass is one session of scrolling.
    while let Ok(first) = steps.recv() {
        let mut pending = first;
        let monitors = match Monitors::find(hwnd) {
            Ok(monitors) => monitors,
            Err(error) => {
                eprintln!("[monitor] no brightness over DDC/CI: {error}");
                // Forget what came meanwhile.
                while steps.try_recv().is_ok() {}
                continue;
            }
        };
        let mut percent = monitors.percent;
        loop {
            // A fast wheel sends notches faster than the monitor takes them.
            while let Ok(more) = steps.try_recv() {
                pending += more;
            }
            let target = stepped(percent, pending);
            // Shown at once; the monitor follows about 50 ms later.
            post(hwnd, target);
            if target != percent {
                match monitors.set(target) {
                    Ok(()) => percent = target,
                    Err(error) => eprintln!("[monitor] could not set {target}%: {error}"),
                }
            }
            match steps.recv_timeout(SESSION) {
                Ok(more) => pending = more,
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// `percent` moved by `steps` notches, landing on multiples of [`STEP`].
fn stepped(percent: u32, steps: i32) -> u32 {
    let below = (percent / STEP) as i32;
    let above = percent.div_ceil(STEP) as i32;
    let notch = if steps > 0 {
        below + steps
    } else {
        above + steps
    };
    (notch.max(0) as u32 * STEP).min(100)
}

/// From the monitor's own scale to percent, and back.
fn to_percent(value: u32, min: u32, max: u32) -> u32 {
    if max <= min {
        return 100;
    }
    ((value.clamp(min, max) - min) * 100 + (max - min) / 2) / (max - min)
}

fn from_percent(percent: u32, min: u32, max: u32) -> u32 {
    min + (percent.min(100) * max.saturating_sub(min) + 50) / 100
}

/// The physical monitors behind the island's monitor that answer over DDC/CI.
/// There is more than one when the screen is duplicated.
struct Monitors {
    all: Vec<PHYSICAL_MONITOR>,
    /// Index in `all`, minimum and maximum of each one that answered.
    usable: Vec<(usize, u32, u32)>,
    /// The brightness of the first one.
    percent: u32,
}

impl Monitors {
    fn find(hwnd: isize) -> Result<Self> {
        // SAFETY: the array is as long as Windows said; the handles in it are
        // destroyed once, in `drop`.
        unsafe {
            let monitor = MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTOPRIMARY);
            let mut count = 0;
            GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count)?;
            let mut all = vec![PHYSICAL_MONITOR::default(); count as usize];
            GetPhysicalMonitorsFromHMONITOR(monitor, &mut all)?;
            let mut monitors = Self {
                all,
                usable: Vec::new(),
                percent: 0,
            };
            for (index, physical) in monitors.all.iter().enumerate() {
                let (mut min, mut current, mut max) = (0, 0, 0);
                if GetMonitorBrightness(physical.hPhysicalMonitor, &mut min, &mut current, &mut max)
                    != 0
                {
                    if monitors.usable.is_empty() {
                        monitors.percent = to_percent(current, min, max);
                    }
                    monitors.usable.push((index, min, max));
                }
            }
            if monitors.usable.is_empty() {
                return Err(Error::from_thread());
            }
            Ok(monitors)
        }
    }

    fn set(&self, percent: u32) -> Result<()> {
        let mut result = Ok(());
        for &(index, min, max) in &self.usable {
            let value = from_percent(percent, min, max);
            let handle = self.all[index].hPhysicalMonitor;
            // SAFETY: the handle stays valid until `drop`. DDC/CI is not
            // reliable, so a failed write is tried once more.
            unsafe {
                if SetMonitorBrightness(handle, value) == 0
                    && SetMonitorBrightness(handle, value) == 0
                {
                    result = Err(Error::from_thread());
                }
            }
        }
        result
    }
}

impl Drop for Monitors {
    fn drop(&mut self) {
        // SAFETY: these handles came from GetPhysicalMonitorsFromHMONITOR.
        unsafe {
            let _ = DestroyPhysicalMonitors(&self.all);
        }
    }
}

fn post(hwnd: isize, percent: u32) {
    // SAFETY: posting is allowed from any thread; it just fails if the window
    // is gone.
    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd as *mut _)),
            WM_MONITOR_BRIGHTNESS,
            WPARAM(percent as usize),
            LPARAM(0),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_land_on_multiples_of_five() {
        assert_eq!(stepped(50, 1), 55);
        assert_eq!(stepped(50, -1), 45);
        assert_eq!(stepped(52, 1), 55);
        assert_eq!(stepped(52, -1), 50);
        assert_eq!(stepped(52, 3), 65);
        assert_eq!(stepped(52, -3), 40);
        assert_eq!(stepped(98, 1), 100);
        assert_eq!(stepped(100, 4), 100);
        assert_eq!(stepped(3, -1), 0);
        assert_eq!(stepped(0, -2), 0);
        assert_eq!(stepped(70, 0), 70);
    }

    #[test]
    fn converts_the_monitor_scale() {
        assert_eq!(to_percent(100, 0, 100), 100);
        assert_eq!(to_percent(25, 0, 50), 50);
        assert_eq!(to_percent(10, 10, 60), 0);
        assert_eq!(to_percent(5, 7, 9), 0);
        assert_eq!(to_percent(3, 5, 5), 100);
        for (min, max) in [(0, 100), (0, 50), (10, 60), (0, 255)] {
            for percent in (0..=100).step_by(5) {
                let value = from_percent(percent, min, max);
                assert!((min..=max).contains(&value));
                assert!(to_percent(value, min, max).abs_diff(percent) <= 1);
            }
        }
    }
}
