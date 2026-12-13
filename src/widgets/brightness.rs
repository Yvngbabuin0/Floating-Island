//! The brightness of a built-in screen (laptops and tablets), from WMI.
//!
//! WMI can only be waited on by blocking, so a background thread does it. It
//! sleeps until the brightness changes and then posts [`WM_BRIGHTNESS`]. It
//! ends by itself on computers without such a screen. External monitors don't
//! report changes, so they aren't supported.

use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Variant::{VARIANT, VariantToUInt32};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE, WbemLocator,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{BSTR, Error, PCWSTR, Result, w};

/// The brightness, from 0 to 100, in `wparam`. `lparam` is 0 for the value
/// read at startup and 1 for a change.
pub const WM_BRIGHTNESS: u32 = WM_APP + 8;

const NAMESPACE: &str = r"root\wmi";
const CURRENT: &str = "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE";
const CHANGES: &str = "SELECT Brightness FROM WmiMonitorBrightnessEvent WHERE Active = TRUE";

/// Follows the brightness until the process ends.
pub struct BrightnessWatcher {
    hwnd: isize,
    thread: Option<JoinHandle<()>>,
}

impl BrightnessWatcher {
    pub fn new(hwnd: HWND) -> Self {
        let mut watcher = Self {
            hwnd: hwnd.0 as isize,
            thread: None,
        };
        watcher.start();
        watcher
    }

    /// Looks for a built-in screen, unless it is already being followed. Call
    /// it when displays change: a laptop may have started with the lid closed.
    pub fn start(&mut self) {
        if self.thread.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        let hwnd = self.hwnd;
        let thread = std::thread::Builder::new()
            .name("brightness".into())
            .spawn(move || {
                if let Err(error) = listen(hwnd) {
                    eprintln!("[brightness] not available: {error}");
                }
            });
        match thread {
            Ok(thread) => self.thread = Some(thread),
            Err(error) => eprintln!("[brightness] could not start: {error}"),
        }
    }
}

fn listen(hwnd: isize) -> Result<()> {
    // SAFETY: first COM call on this thread, which nothing else uses.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let services = connect()?;
    // Subscribe first, so no change is missed in between.
    let changes = query(&services, CHANGES, true)?;
    // Fails here without a built-in screen.
    let current = query(&services, CURRENT, false)?;
    post(hwnd, next(&current, w!("CurrentBrightness"))?, false);
    drop(current);
    loop {
        post(hwnd, next(&changes, w!("Brightness"))?, true);
    }
}

fn connect() -> Result<IWbemServices> {
    // SAFETY: plain COM calls on this thread. WMI needs to impersonate the
    // user, which the proxy doesn't allow by default.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let empty = BSTR::new();
        let services = locator.ConnectServer(
            &BSTR::from(NAMESPACE),
            &empty,
            &empty,
            &empty,
            0,
            &empty,
            None,
        )?;
        const AUTHN_WINNT: u32 = 10;
        const AUTHZ_NONE: u32 = 0;
        CoSetProxyBlanket(
            &services,
            AUTHN_WINNT,
            AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        Ok(services)
    }
}

/// Runs a query for existing objects, or for future `events`.
fn query(services: &IWbemServices, wql: &str, events: bool) -> Result<IEnumWbemClassObject> {
    let (language, wql) = (BSTR::from("WQL"), BSTR::from(wql));
    let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
    // SAFETY: plain COM calls with valid strings.
    unsafe {
        if events {
            services.ExecNotificationQuery(&language, &wql, flags, None)
        } else {
            services.ExecQuery(&language, &wql, flags, None)
        }
    }
}

/// Waits for the next result and reads a number from it.
fn next(results: &IEnumWbemClassObject, property: PCWSTR) -> Result<u32> {
    let mut objects = [None];
    let mut count = 0;
    let mut value = VARIANT::default();
    // SAFETY: every out pointer is a local that outlives the call.
    unsafe {
        results.Next(WBEM_INFINITE, &mut objects, &mut count).ok()?;
        // `Next` also succeeds when there are no results left.
        let [Some(object)] = &objects else {
            return Err(Error::empty());
        };
        object.Get(property, 0, &mut value, None, None)?;
        VariantToUInt32(&value)
    }
}

fn post(hwnd: isize, percent: u32, changed: bool) {
    let percent = percent.min(100) as usize;
    // SAFETY: posting is allowed from any thread; it just fails if the window
    // is gone.
    unsafe {
        let _ = PostMessageW(
            Some(HWND(hwnd as *mut _)),
            WM_BRIGHTNESS,
            WPARAM(percent),
            LPARAM(changed.into()),
        );
    }
}
