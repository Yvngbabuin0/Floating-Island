//! The system volume, from Core Audio.
//!
//! Windows calls us from its own threads when the volume changes or another
//! output becomes the default. The callbacks only post a message: everything
//! else happens on the window's thread.

use windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, EDataFlow, ERole, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{PCWSTR, Result, implement};

/// The volume changed: [`Volume::from_message`] reads it.
pub const WM_VOLUME: u32 = WM_APP + 5;
/// Another output (headphones, speakers) became the default one.
pub const WM_VOLUME_DEVICE: u32 = WM_APP + 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    /// 0 to 1, as Windows shows it (0 to 100).
    pub level: f32,
    pub muted: bool,
}

impl Volume {
    /// The number Windows shows.
    pub fn percent(&self) -> u32 {
        (self.level.clamp(0.0, 1.0) * 100.0).round() as u32
    }

    /// Nothing can be heard.
    pub fn is_silent(&self) -> bool {
        self.muted || self.percent() == 0
    }

    fn to_message(self) -> (WPARAM, LPARAM) {
        (
            WPARAM(self.level.to_bits() as usize),
            LPARAM(self.muted.into()),
        )
    }

    pub fn from_message(wparam: WPARAM, lparam: LPARAM) -> Self {
        Self {
            level: f32::from_bits(wparam.0 as u32),
            muted: lparam.0 != 0,
        }
    }
}

/// Follows the default output's volume until dropped.
pub struct VolumeWatcher {
    hwnd: HWND,
    devices: IMMDeviceEnumerator,
    device_callback: IMMNotificationClient,
    /// `None` when there is no audio output.
    output: Option<Output>,
}

/// One output with its callback registered.
struct Output {
    endpoint: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl VolumeWatcher {
    /// COM must be initialized on this thread.
    pub fn new(hwnd: HWND) -> Result<Self> {
        let target = Target(hwnd.0 as isize);
        // SAFETY: plain COM creation; the callback is unregistered on drop.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device_callback: IMMNotificationClient = DeviceCallback(target).into();
            devices.RegisterEndpointNotificationCallback(&device_callback)?;
            let mut watcher = Self {
                hwnd,
                devices,
                device_callback,
                output: None,
            };
            watcher.follow_default_output();
            Ok(watcher)
        }
    }

    /// Switches to the current default output. Returns its volume, or `None`
    /// if there isn't one.
    pub fn follow_default_output(&mut self) -> Option<Volume> {
        self.output = None;
        match Output::open(&self.devices, self.hwnd) {
            Ok(output) => self.output = Some(output),
            Err(error) => eprintln!("[volume] no audio output: {error}"),
        }
        self.volume()
    }

    pub fn volume(&self) -> Option<Volume> {
        let endpoint = &self.output.as_ref()?.endpoint;
        // SAFETY: plain queries.
        unsafe {
            Some(Volume {
                level: endpoint.GetMasterVolumeLevelScalar().ok()?,
                muted: endpoint.GetMute().ok()?.as_bool(),
            })
        }
    }
}

impl Drop for VolumeWatcher {
    fn drop(&mut self) {
        // SAFETY: undoes the registration made in `new`.
        unsafe {
            let _ = self
                .devices
                .UnregisterEndpointNotificationCallback(&self.device_callback);
        }
    }
}

impl Output {
    fn open(devices: &IMMDeviceEnumerator, hwnd: HWND) -> Result<Self> {
        // SAFETY: plain COM calls; the callback is unregistered on drop.
        unsafe {
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let callback: IAudioEndpointVolumeCallback =
                VolumeCallback(Target(hwnd.0 as isize)).into();
            endpoint.RegisterControlChangeNotify(&callback)?;
            Ok(Self { endpoint, callback })
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: undoes the registration made in `open`.
        unsafe {
            let _ = self.endpoint.UnregisterControlChangeNotify(&self.callback);
        }
    }
}

/// The island's `HWND`, as a number so callbacks can use it from any thread.
#[derive(Clone, Copy)]
struct Target(isize);

impl Target {
    fn post(self, message: u32, (wparam, lparam): (WPARAM, LPARAM)) {
        // SAFETY: posting is allowed from any thread; it just fails if the
        // window is gone.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.0 as *mut _)), message, wparam, lparam);
        }
    }
}

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback(Target);

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        // SAFETY: Windows passes a valid pointer for the duration of the call.
        if let Some(data) = unsafe { data.as_ref() } {
            let volume = Volume {
                level: data.fMasterVolume,
                muted: data.bMuted.as_bool(),
            };
            self.0.post(WM_VOLUME, volume.to_message());
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceCallback(Target);

impl IMMNotificationClient_Impl for DeviceCallback_Impl {
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _id: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole {
            self.0.post(WM_VOLUME_DEVICE, (WPARAM(0), LPARAM(0)));
        }
        Ok(())
    }

    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_the_trip_through_a_message() {
        for volume in [
            Volume {
                level: 0.37,
                muted: false,
            },
            Volume {
                level: 1.0,
                muted: true,
            },
        ] {
            let (wparam, lparam) = volume.to_message();
            assert_eq!(Volume::from_message(wparam, lparam), volume);
        }
    }

    #[test]
    fn percent_matches_windows_and_silence() {
        let volume = |level, muted| Volume { level, muted };
        // Core Audio doesn't report exact hundredths.
        assert_eq!(volume(0.5799, false).percent(), 58);
        assert_eq!(volume(0.5801, false).percent(), 58);
        assert_eq!(volume(1.2, false).percent(), 100);
        assert!(volume(0.0, false).is_silent());
        assert!(volume(0.5, true).is_silent());
        assert!(!volume(0.01, false).is_silent());
    }
}
