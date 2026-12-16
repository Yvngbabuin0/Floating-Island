//! The file shelf: files dropped on the island, kept for later.
//!
//! The shelf only holds paths, never the files themselves. It is saved next
//! to the config file, one path per line, newest first.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::config;
use crate::widgets::artwork::Artwork;

/// Posted when icons loaded by [`load_icons`] are ready.
pub const WM_SHELF_ICONS: u32 = WM_APP + 12;

/// Files with their icon, or `None` if the shell had none.
pub type Icons = Vec<(PathBuf, Option<Artwork>)>;

/// Loads the icons of `files` on a thread: the shell can take a few hundred
/// milliseconds. They are added to `inbox`, then the window is told.
pub fn load_icons(hwnd: HWND, files: Vec<PathBuf>, inbox: Arc<Mutex<Icons>>) {
    let hwnd = hwnd.0 as isize;
    let thread = std::thread::Builder::new()
        .name("shelf icons".into())
        .spawn(move || {
            // SAFETY: this thread's own COM apartment, undone below.
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            let icons: Icons = files
                .into_iter()
                .map(|file| {
                    let icon = Artwork::of_file(&file).ok();
                    (file, icon)
                })
                .collect();
            if com {
                // SAFETY: pairs with the call above; nothing COM is left.
                unsafe { CoUninitialize() };
            }
            if let Ok(mut inbox) = inbox.lock() {
                inbox.extend(icons);
            }
            // SAFETY: posts to the island's window; harmless if it's gone.
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as _)), WM_SHELF_ICONS, WPARAM(0), LPARAM(0));
            }
        });
    if let Err(error) = thread {
        eprintln!("[shelf] could not load icons: {error}");
    }
}

/// As many as fit in one row of the expanded view.
pub const MAX_FILES: usize = 6;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shelf {
    files: Vec<PathBuf>,
}

impl Shelf {
    /// The saved shelf, without the files that no longer exist.
    pub fn load() -> Self {
        let Some(path) = file() else {
            return Self::default();
        };
        let text = fs::read_to_string(&path).unwrap_or_default();
        let mut shelf = Self::parse(&text);
        shelf.forget_missing();
        shelf
    }

    fn parse(text: &str) -> Self {
        let mut shelf = Self::default();
        let files = text.lines().map(str::trim).filter(|line| !line.is_empty());
        shelf.files = files.map(PathBuf::from).take(MAX_FILES).collect();
        shelf
    }

    fn save(&self) {
        let Some(path) = file() else {
            return;
        };
        let text: String = self
            .files
            .iter()
            .map(|file| format!("{}\n", file.display()))
            .collect();
        if let Err(error) = fs::write(&path, text) {
            eprintln!("[shelf] could not save {}: {error}", path.display());
        }
    }

    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Puts files at the front. One already there moves to the front; past
    /// [`MAX_FILES`] the oldest go. Returns how many went.
    pub fn add(&mut self, files: &[PathBuf]) -> usize {
        let dropped = self.put(files);
        self.save();
        dropped
    }

    fn put(&mut self, files: &[PathBuf]) -> usize {
        for file in files.iter().rev() {
            self.files.retain(|kept| !same_path(kept, file));
            self.files.insert(0, file.clone());
        }
        let dropped = self.files.len().saturating_sub(MAX_FILES);
        self.files.truncate(MAX_FILES);
        dropped
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.files.len() {
            self.files.remove(index);
            self.save();
        }
    }

    pub fn clear(&mut self) {
        self.files.clear();
        self.save();
    }

    /// Drops the files deleted or moved since they were added. Returns
    /// whether any went.
    pub fn forget_missing(&mut self) -> bool {
        let before = self.files.len();
        self.files.retain(|file| file.exists());
        let changed = self.files.len() != before;
        if changed {
            self.save();
        }
        changed
    }
}

/// Where the shelf is saved: next to the config file.
fn file() -> Option<PathBuf> {
    Some(config::path()?.with_file_name("shelf.txt"))
}

/// Windows paths ignore case.
fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

/// The name to show under a file's icon.
pub fn display_name(file: &Path) -> String {
    file.file_name()
        .unwrap_or(file.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf(files: &[&str]) -> Shelf {
        Shelf {
            files: files.iter().map(PathBuf::from).collect(),
        }
    }

    fn names(shelf: &Shelf) -> Vec<String> {
        shelf
            .files
            .iter()
            .map(|f| f.display().to_string())
            .collect()
    }

    #[test]
    fn newest_first_without_repeats() {
        let mut s = shelf(&[r"C:\a.txt", r"C:\b.txt"]);
        assert_eq!(s.put(&[PathBuf::from(r"C:\c.txt")]), 0);
        assert_eq!(names(&s), [r"C:\c.txt", r"C:\a.txt", r"C:\b.txt"]);
        // Paths ignore case; dropped together, they keep their order.
        s.put(&[PathBuf::from(r"c:\B.TXT"), PathBuf::from(r"C:\d.txt")]);
        assert_eq!(
            names(&s),
            [r"c:\B.TXT", r"C:\d.txt", r"C:\c.txt", r"C:\a.txt"]
        );
    }

    #[test]
    fn the_oldest_go_when_full() {
        let mut s = shelf(&[r"C:\1", r"C:\2", r"C:\3", r"C:\4", r"C:\5"]);
        let new = [PathBuf::from(r"C:\6"), PathBuf::from(r"C:\7")];
        assert_eq!(s.put(&new), 1);
        assert_eq!(
            names(&s),
            [r"C:\6", r"C:\7", r"C:\1", r"C:\2", r"C:\3", r"C:\4"]
        );
    }

    #[test]
    fn reads_one_path_per_line() {
        let s = Shelf::parse("C:\\a.txt\r\n\r\n  D:\\b c\\d.png  \n");
        assert_eq!(names(&s), [r"C:\a.txt", r"D:\b c\d.png"]);
        let many: String = (0..10).map(|i| format!("C:\\{i}.txt\n")).collect();
        assert_eq!(Shelf::parse(&many).files.len(), MAX_FILES);
    }

    #[test]
    fn names_to_show() {
        assert_eq!(
            display_name(Path::new(r"C:\Users\me\informe final.pdf")),
            "informe final.pdf"
        );
        assert_eq!(display_name(Path::new(r"C:\Users\me\Fotos")), "Fotos");
    }
}
