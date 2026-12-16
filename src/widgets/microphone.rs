//! Which app uses the microphone, from Core Audio.
//!
//! Every app that records has an audio session on an input device, and the
//! session is active while it records. Windows says when sessions start,
//! change state or end, and when devices come and go. A thread waits for
//! that without using the CPU, then looks at all the sessions again.
//!
//! Windows also keeps when each app last used the microphone in the
//! registry, but since Windows 11 26H2 it no longer writes there.

use std::path::Path;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, PROPERTYKEY, WPARAM};
use windows::Win32::Media::Audio::{
    AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive, DEVICE_STATE,
    DEVICE_STATE_ACTIVE, EDataFlow, ERole, IAudioSessionControl, IAudioSessionControl2,
    IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2,
    IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{BOOL, GUID, Interface, PCWSTR, PWSTR, Ref, Result, implement};

/// Posted when [`MicrophoneWatcher::app`] changes.
pub const WM_MICROPHONE: u32 = WM_APP + 11;

/// Windows sends several events for one change: they are looked at together.
const SETTLE: Duration = Duration::from_millis(100);

enum Event {
    Changed,
    Stop,
}

/// Follows the microphone on a thread.
pub struct MicrophoneWatcher {
    app: Arc<Mutex<Option<String>>>,
    events: Sender<Event>,
    thread: Option<JoinHandle<()>>,
}

impl MicrophoneWatcher {
    pub fn new(hwnd: HWND) -> Option<Self> {
        let app = Arc::new(Mutex::new(None));
        let shared = Arc::clone(&app);
        let (events, receiver) = mpsc::channel();
        let sender = events.clone();
        let hwnd = hwnd.0 as isize;
        let thread = std::thread::Builder::new()
            .name("microphone".into())
            .spawn(move || run(hwnd, &shared, &sender, &receiver));
        match thread {
            Ok(thread) => Some(Self {
                app,
                events,
                thread: Some(thread),
            }),
            Err(error) => {
                eprintln!("[microphone] could not start: {error}");
                None
            }
        }
    }

    /// The app recording, by name; `None` when nothing records.
    pub fn app(&self) -> Option<String> {
        self.app.lock().ok().and_then(|app| app.clone())
    }
}

impl Drop for MicrophoneWatcher {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    hwnd: isize,
    shared: &Mutex<Option<String>>,
    sender: &Sender<Event>,
    events: &Receiver<Event>,
) {
    // SAFETY: this thread's own COM apartment, undone before it ends.
    // Session notifications need the multithreaded one.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        eprintln!("[microphone] no COM");
        return;
    }
    if let Err(error) = watch(hwnd, shared, sender, events) {
        eprintln!("[microphone] stopped: {error}");
    }
    // SAFETY: pairs with the CoInitializeEx above; every COM object of this
    // thread was dropped in `watch`.
    unsafe { CoUninitialize() };
}

fn watch(
    hwnd: isize,
    shared: &Mutex<Option<String>>,
    sender: &Sender<Event>,
    events: &Receiver<Event>,
) -> Result<()> {
    // SAFETY: plain COM creation; the callback is unregistered below.
    let devices: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let device_callback: IMMNotificationClient = Callback(sender.clone()).into();
    // SAFETY: unregistered before returning.
    unsafe { devices.RegisterEndpointNotificationCallback(&device_callback)? };
    let mut last = None;
    loop {
        let (app, inputs) = match look(&devices, sender) {
            Ok(found) => found,
            Err(error) => {
                eprintln!("[microphone] {error}");
                (None, Vec::new())
            }
        };
        if app != last {
            eprintln!("[microphone] {}", app.as_deref().unwrap_or("not in use"));
            if let Ok(mut shared) = shared.lock() {
                shared.clone_from(&app);
            }
            // SAFETY: posts to the island's window; harmless if it's gone.
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as _)), WM_MICROPHONE, WPARAM(0), LPARAM(0));
            }
            last = app;
        }
        let stop = match events.recv() {
            Ok(Event::Changed) => {
                std::thread::sleep(SETTLE);
                events.try_iter().any(|event| matches!(event, Event::Stop))
            }
            Ok(Event::Stop) | Err(_) => true,
        };
        // Unregisters every session callback before looking again.
        drop(inputs);
        if stop {
            break;
        }
    }
    // SAFETY: undoes the registration above.
    unsafe {
        let _ = devices.UnregisterEndpointNotificationCallback(&device_callback);
    }
    Ok(())
}

/// The app recording, and every input with its callbacks registered.
fn look(
    devices: &IMMDeviceEnumerator,
    sender: &Sender<Event>,
) -> Result<(Option<String>, Vec<Input>)> {
    // SAFETY: plain COM calls.
    let found = unsafe { devices.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)? };
    // SAFETY: as above.
    let count = unsafe { found.GetCount()? };
    // SAFETY: no arguments.
    let own = unsafe { GetCurrentProcessId() };
    let mut app = None;
    let mut inputs = Vec::new();
    for index in 0..count {
        // SAFETY: as above; the callbacks are unregistered when `Input` drops.
        let input = unsafe {
            let device = found.Item(index)?;
            let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
            // Windows only tells about new sessions after they were listed.
            let sessions = manager.GetSessionEnumerator()?;
            let notification: IAudioSessionNotification = Callback(sender.clone()).into();
            manager.RegisterSessionNotification(&notification)?;
            let mut input = Input {
                manager,
                notification,
                sessions: Vec::new(),
            };
            for index in 0..sessions.GetCount()? {
                let session = sessions.GetSession(index)?;
                let events: IAudioSessionEvents = Callback(sender.clone()).into();
                if session.RegisterAudioSessionNotification(&events).is_ok() {
                    input.sessions.push((session.clone(), events));
                }
                let active = session.GetState()? == AudioSessionStateActive;
                let process = session
                    .cast::<IAudioSessionControl2>()
                    .and_then(|session| session.GetProcessId())
                    .unwrap_or(0);
                if app.is_none() && active && process != 0 && process != own {
                    app = program_name(process);
                }
            }
            input
        };
        inputs.push(input);
    }
    Ok((app, inputs))
}

/// An input device, with callbacks for its sessions.
struct Input {
    manager: IAudioSessionManager2,
    notification: IAudioSessionNotification,
    sessions: Vec<(IAudioSessionControl, IAudioSessionEvents)>,
}

impl Drop for Input {
    fn drop(&mut self) {
        // SAFETY: undoes the registrations made in `look`.
        unsafe {
            for (session, events) in &self.sessions {
                let _ = session.UnregisterAudioSessionNotification(events);
            }
            let _ = self
                .manager
                .UnregisterSessionNotification(&self.notification);
        }
    }
}

/// The file name of a program, without ".exe".
fn program_name(process: u32) -> Option<String> {
    // SAFETY: the handle is closed below; the buffer is a local.
    let path = unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let mut path = [0u16; 1024];
        let mut length = path.len() as u32;
        let found = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(handle);
        found.ok()?;
        String::from_utf16_lossy(&path[..length as usize])
    };
    Some(name_of(&path))
}

fn name_of(path: &str) -> String {
    let path = Path::new(path);
    path.file_stem()
        .or(path.file_name())
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// Tells the thread that something changed. Windows calls it on its own
/// threads.
#[implement(IMMNotificationClient, IAudioSessionNotification, IAudioSessionEvents)]
struct Callback(Sender<Event>);

impl Callback {
    fn changed(&self) {
        let _ = self.0.send(Event::Changed);
    }
}

impl IMMNotificationClient_Impl for Callback_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.changed();
        Ok(())
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.changed();
        Ok(())
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.changed();
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

impl IAudioSessionNotification_Impl for Callback_Impl {
    fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> {
        self.changed();
        Ok(())
    }
}

impl IAudioSessionEvents_Impl for Callback_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }

    fn OnStateChanged(&self, _: AudioSessionState) -> Result<()> {
        self.changed();
        Ok(())
    }

    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        self.changed();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_names() {
        assert_eq!(
            name_of(r"C:\Users\me\AppData\Local\Discord\app-1.0.9262\Discord.exe"),
            "Discord"
        );
        assert_eq!(name_of(r"C:\Tools\obs64.EXE"), "obs64");
        assert_eq!(name_of(r"C:\Tools\tool"), "tool");
    }
}
