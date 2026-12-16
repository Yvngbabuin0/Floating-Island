//! The battery level and whether the charger is plugged in.
//!
//! Windows notifies the window when either changes. The notification doesn't
//! say both, so the whole status is read each time.

use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, HPOWERNOTIFY, RegisterPowerSettingNotification, SYSTEM_POWER_STATUS,
    UnregisterPowerSettingNotification,
};
use windows::Win32::System::SystemServices::{
    GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING,
};
use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_WINDOW_HANDLE, WM_APP};
use windows::core::GUID;

/// Posted by the window to itself on `WM_POWERBROADCAST`, which may arrive
/// while it is busy.
pub const WM_BATTERY: u32 = WM_APP + 9;

/// Falling to one of these is worth a warning.
const LOW: [u32; 2] = [20, 10];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// From 0 to 100.
    pub percent: u32,
    pub plugged: bool,
}

impl Battery {
    /// The current status; `None` without a battery.
    pub fn read() -> Option<Self> {
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: the out pointer is a local.
        unsafe { GetSystemPowerStatus(&mut status).ok()? };
        Self::from_status(&status)
    }

    fn from_status(status: &SYSTEM_POWER_STATUS) -> Option<Self> {
        const NO_BATTERY: u8 = 128;
        const UNKNOWN: u8 = 255;
        // An unknown flag has every bit set, `NO_BATTERY` included.
        if status.BatteryFlag & NO_BATTERY != 0 || status.BatteryLifePercent == UNKNOWN {
            return None;
        }
        Some(Self {
            percent: status.BatteryLifePercent.min(100).into(),
            plugged: status.ACLineStatus == 1,
        })
    }

    pub fn is_low(&self) -> bool {
        !self.plugged && self.percent <= LOW[0]
    }

    /// Whether the change from `before` deserves attention: the charger, or
    /// falling to a low level. The level alone changes all the time.
    pub fn is_news(&self, before: &Battery) -> bool {
        let fell_to = |limit| before.percent > limit && self.percent <= limit;
        self.plugged != before.plugged || (!self.plugged && LOW.into_iter().any(fell_to))
    }
}

/// Asks Windows to send `WM_POWERBROADCAST` to the window until dropped.
pub struct BatteryWatcher(Vec<HPOWERNOTIFY>);

impl BatteryWatcher {
    pub fn new(hwnd: HWND) -> Self {
        let register = |setting: &GUID| {
            // SAFETY: our own window, which outlives the registration.
            unsafe {
                RegisterPowerSettingNotification(
                    HANDLE(hwnd.0),
                    setting,
                    DEVICE_NOTIFY_WINDOW_HANDLE,
                )
            }
            .inspect_err(|error| eprintln!("[battery] not available: {error}"))
            .ok()
        };
        let settings = [&GUID_ACDC_POWER_SOURCE, &GUID_BATTERY_PERCENTAGE_REMAINING];
        Self(settings.into_iter().filter_map(register).collect())
    }
}

impl Drop for BatteryWatcher {
    fn drop(&mut self) {
        for &registration in &self.0 {
            // SAFETY: undoes a registration made in `new`.
            unsafe {
                let _ = UnregisterPowerSettingNotification(registration);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(percent: u32, plugged: bool) -> Battery {
        Battery { percent, plugged }
    }

    #[test]
    fn reads_the_status_and_spots_a_missing_battery() {
        let status = |flag, percent, line| SYSTEM_POWER_STATUS {
            ACLineStatus: line,
            BatteryFlag: flag,
            BatteryLifePercent: percent,
            ..Default::default()
        };
        // 8 is "charging" and 0 is "not charging, neither high nor low".
        let read = Battery::from_status;
        assert_eq!(read(&status(8, 64, 1)), Some(battery(64, true)));
        assert_eq!(read(&status(0, 50, 0)), Some(battery(50, false)));
        assert_eq!(read(&status(128, 255, 1)), None);
        assert_eq!(read(&status(255, 255, 255)), None);
    }

    #[test]
    fn only_the_charger_and_low_levels_are_news() {
        assert!(battery(50, true).is_news(&battery(50, false)));
        assert!(battery(50, false).is_news(&battery(50, true)));
        assert!(!battery(49, false).is_news(&battery(50, false)));
        assert!(!battery(51, true).is_news(&battery(50, true)));

        // Each limit warns once, even if the exact value is skipped.
        assert!(battery(20, false).is_news(&battery(21, false)));
        assert!(!battery(19, false).is_news(&battery(20, false)));
        assert!(battery(9, false).is_news(&battery(11, false)));
        // Not while charging.
        assert!(!battery(20, true).is_news(&battery(21, true)));
    }
}
