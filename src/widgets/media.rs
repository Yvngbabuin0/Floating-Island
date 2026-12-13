//! What is playing, from Windows' media sessions (Spotify, browsers, the
//! Windows media player and anything else that shows up in the system's own
//! media controls).
//!
//! A background thread owns the WinRT objects, because reading a song's
//! details is asynchronous and can be slow if the player is busy. It sleeps
//! until Windows reports a change (no polling), then stores the new value and
//! posts [`WM_MEDIA`] to the island window.

use std::fmt;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::Result;

use crate::widgets::artwork::Artwork;

/// Tells the island window that [`MediaWatcher::now_playing`] changed.
pub const WM_MEDIA: u32 = WM_APP + 4;

/// The song or video in the system's current media session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    /// Empty when the player doesn't report one.
    pub artist: String,
    /// `false` while paused or stopped.
    pub playing: bool,
    /// `None` when the player doesn't provide one.
    pub artwork: Option<Arc<Artwork>>,
}

impl fmt::Display for NowPlaying {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = if self.playing { "playing" } else { "paused" };
        write!(f, "{state}: {}", self.title)?;
        if !self.artist.is_empty() {
            write!(f, " - {}", self.artist)?;
        }
        Ok(())
    }
}

/// Wakes the background thread up.
enum Signal {
    /// Another app became the current media session, or the last one closed.
    SessionChanged,
    /// The current session's song or playback state changed.
    Changed,
    SetPaused(bool),
    Stop,
}

/// Follows the current media session until dropped.
pub struct MediaWatcher {
    signals: Sender<Signal>,
    latest: Arc<Mutex<Option<NowPlaying>>>,
}

impl MediaWatcher {
    /// Starts listening, or waits for `set_paused(false)` if `paused`.
    pub fn new(hwnd: HWND, paused: bool) -> Self {
        let (signals, receiver) = channel();
        let latest = Arc::new(Mutex::new(None));
        let publisher = Publisher {
            hwnd: hwnd.0 as isize,
            latest: Arc::clone(&latest),
        };
        let _ = signals.send(Signal::SetPaused(paused));
        let sender = signals.clone();
        let thread = std::thread::Builder::new()
            .name("media".into())
            .spawn(move || {
                if let Err(error) = listen(sender, receiver, publisher) {
                    eprintln!("[media] not available: {error}");
                }
            });
        if let Err(error) = thread {
            eprintln!("[media] could not start: {error}");
        }
        Self { signals, latest }
    }

    /// The current song or video; `None` when there is nothing to show.
    pub fn now_playing(&self) -> Option<NowPlaying> {
        self.latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Stops listening while a game is in front, and catches up afterwards.
    pub fn set_paused(&self, paused: bool) {
        let _ = self.signals.send(Signal::SetPaused(paused));
    }
}

impl Drop for MediaWatcher {
    fn drop(&mut self) {
        // Not joined: a frozen player could hold the thread and delay quitting.
        let _ = self.signals.send(Signal::Stop);
    }
}

/// Hands new values over to the window's thread.
struct Publisher {
    /// An `HWND`, as a number so it can move to the background thread.
    hwnd: isize,
    latest: Arc<Mutex<Option<NowPlaying>>>,
}

impl Publisher {
    /// Players often report the same song several times: only a real change
    /// wakes the window.
    fn publish(&self, value: Option<NowPlaying>) {
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        if *latest == value {
            return;
        }
        *latest = value;
        drop(latest);
        // SAFETY: posting is allowed from any thread; it just fails if the
        // window is gone.
        unsafe {
            let _ = PostMessageW(
                Some(HWND(self.hwnd as *mut _)),
                WM_MEDIA,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

/// The background thread: sleeps until a signal arrives.
fn listen(signals: Sender<Signal>, receiver: Receiver<Signal>, publisher: Publisher) -> Result<()> {
    // SAFETY: first COM call on this thread, which nothing else uses.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
    let manager = Manager::RequestAsync()?.join()?;
    let mut subscription: Option<ManagerEvents> = None;
    let mut session: Option<SessionEvents> = None;

    while let Ok(first) = receiver.recv() {
        let mut find_session = false;
        // One song change fires several events: handle them all at once.
        for signal in std::iter::once(first).chain(receiver.try_iter()) {
            match signal {
                Signal::Stop => return Ok(()),
                Signal::Changed => {}
                Signal::SessionChanged => find_session = true,
                Signal::SetPaused(true) => {
                    subscription = None;
                    session = None;
                }
                Signal::SetPaused(false) => {
                    if subscription.is_none() {
                        subscription = Some(ManagerEvents::new(&manager, &signals)?);
                    }
                    find_session = true;
                }
            }
        }
        if subscription.is_none() {
            continue;
        }
        if find_session {
            // Fails when no app has a media session.
            session = manager
                .GetCurrentSession()
                .ok()
                .and_then(|current| SessionEvents::new(current, &signals).ok());
        }
        // A session can close while we read it; then there is nothing to show.
        let value = session
            .as_ref()
            .and_then(|events| read(&events.session).ok().flatten());
        publisher.publish(value);
    }
    Ok(())
}

fn read(session: &Session) -> Result<Option<NowPlaying>> {
    let properties = session.TryGetMediaPropertiesAsync()?.join()?;
    let status = session.GetPlaybackInfo()?.PlaybackStatus()?;
    let song = describe(
        &properties.Title()?.to_string_lossy(),
        &properties.Artist()?.to_string_lossy(),
        &properties.AlbumArtist()?.to_string_lossy(),
        status,
    );
    Ok(song.map(|song| NowPlaying {
        // Optional: a missing or broken image must not hide the song.
        artwork: properties
            .Thumbnail()
            .and_then(|thumbnail| Artwork::load(&thumbnail))
            .ok()
            .map(Arc::new),
        ..song
    }))
}

/// Turns what a player reports into what we show. Players leave fields empty
/// while they load, and some only fill in the album's artist.
fn describe(title: &str, artist: &str, album_artist: &str, status: Status) -> Option<NowPlaying> {
    let title = title.trim();
    if title.is_empty() || status == Status::Closed {
        return None;
    }
    let artist = match artist.trim() {
        "" => album_artist.trim(),
        artist => artist,
    };
    Some(NowPlaying {
        title: title.to_owned(),
        artist: artist.to_owned(),
        playing: status == Status::Playing,
        artwork: None,
    })
}

/// Tells us when another app becomes the current session. Unsubscribes on drop.
struct ManagerEvents {
    manager: Manager,
    token: i64,
}

impl ManagerEvents {
    fn new(manager: &Manager, signals: &Sender<Signal>) -> Result<Self> {
        let signals = signals.clone();
        let token = manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = signals.send(Signal::SessionChanged);
            Ok(())
        }))?;
        Ok(Self {
            manager: manager.clone(),
            token,
        })
    }
}

impl Drop for ManagerEvents {
    fn drop(&mut self) {
        let _ = self.manager.RemoveCurrentSessionChanged(self.token);
    }
}

/// Tells us when one session's song or state changes. Unsubscribes on drop.
struct SessionEvents {
    session: Session,
    /// Song and playback tokens; `None` if subscribing failed.
    tokens: (Option<i64>, Option<i64>),
}

impl SessionEvents {
    fn new(session: Session, signals: &Sender<Signal>) -> Result<Self> {
        let mut events = Self {
            session,
            tokens: (None, None),
        };
        let sender = signals.clone();
        events.tokens.0 = Some(
            events
                .session
                .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = sender.send(Signal::Changed);
                    Ok(())
                }))?,
        );
        let sender = signals.clone();
        events.tokens.1 = Some(events.session.PlaybackInfoChanged(&TypedEventHandler::new(
            move |_, _| {
                let _ = sender.send(Signal::Changed);
                Ok(())
            },
        ))?);
        Ok(events)
    }
}

impl Drop for SessionEvents {
    fn drop(&mut self) {
        if let Some(token) = self.tokens.0 {
            let _ = self.session.RemoveMediaPropertiesChanged(token);
        }
        if let Some(token) = self.tokens.1 {
            let _ = self.session.RemovePlaybackInfoChanged(token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_what_is_playing() {
        let song = describe("Song", "Artist", "Album artist", Status::Playing).unwrap();
        assert_eq!(song.to_string(), "playing: Song - Artist");
        let song = describe("Song", "Artist", "", Status::Paused).unwrap();
        assert_eq!(song.to_string(), "paused: Song - Artist");
    }

    #[test]
    fn missing_artist_falls_back_to_the_album_artist() {
        let song = describe("Song", " ", "Album artist", Status::Playing).unwrap();
        assert_eq!(song.artist, "Album artist");
        let video = describe("Video", "", "", Status::Playing).unwrap();
        assert_eq!(video.to_string(), "playing: Video");
    }

    #[test]
    fn nothing_to_show_without_a_title_or_session() {
        assert_eq!(describe("  ", "Artist", "", Status::Playing), None);
        assert_eq!(describe("Song", "Artist", "", Status::Closed), None);
    }
}
