//! The file shelf's side of the window: files dragged onto the island, and
//! what can be done with the files on it.
//!
//! Drag and drop calls arrive on the window's thread while the window isn't
//! busy, so they reach the app directly.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
use windows::Foundation::Collections::IIterable;
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile};
use windows::Win32::UI::Shell::IDataTransferManagerInterop;
use windows::core::{AgileReference, Interface, factory};

use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND, LPARAM, POINT, POINTL, WPARAM};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE,
    IDropTarget, IDropTarget_Impl, ReleaseStgMedium,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{
    BHID_DataObject, DragQueryFileW, HDROP, ILCreateFromPathW, ILFree, IShellItem,
    SHCreateItemFromParsingName, SHDoDragDrop, SHOpenFolderAndSelectItems, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, MF_SEPARATOR, MF_STRING, PostMessageW,
    SW_SHOWNORMAL, SetForegroundWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_NULL,
};
use windows::core::{HSTRING, PCWSTR, Ref, Result, implement, w};

use super::{App, with_app};
use crate::widgets::shelf::display_name;

/// What the menu of a file on the shelf offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileCommand {
    Open,
    ShowInFolder,
    Share,
    CopyPath,
    Remove,
    Clear,
}

const COMMANDS: [(FileCommand, PCWSTR); 5] = [
    (FileCommand::Open, w!("Open")),
    (FileCommand::ShowInFolder, w!("Show in folder")),
    (FileCommand::Share, w!("Share")),
    (FileCommand::CopyPath, w!("Copy path")),
    (FileCommand::Remove, w!("Remove from shelf")),
];

/// Shows the menu of a file at the pointer and returns what was picked.
///
/// The menu runs its own modal loop, so call this while the app state is
/// not borrowed.
pub fn show_menu(hwnd: HWND) -> Option<FileCommand> {
    // SAFETY: a temporary menu owned and destroyed here, shown for our window.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for (id, (_, label)) in COMMANDS.iter().enumerate() {
            let _ = AppendMenuW(menu, MF_STRING, id + 1, *label);
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, COMMANDS.len() + 1, w!("Clear shelf"));
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        // Without this the menu doesn't close when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            None,
            hwnd,
            None,
        )
        .0 as usize;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match picked {
            0 => None,
            n if n == COMMANDS.len() + 1 => Some(FileCommand::Clear),
            n => COMMANDS.get(n - 1).map(|(command, _)| *command),
        }
    }
}

/// Drags a file out of the shelf, as Explorer would: the files are copied,
/// or linked, never moved. Returns when it was dropped or cancelled.
pub fn drag_out(hwnd: HWND, file: &Path) {
    // SAFETY: plain shell calls; the drag runs its own modal loop and the
    // data object lives until it returns.
    let result = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(file.as_os_str()), None)
            .and_then(|item| item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
            .and_then(|data| {
                SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK)
            })
    };
    if let Err(error) = result {
        eprintln!("[shelf] could not drag {}: {error}", file.display());
    }
}

/// Opens Windows' share window for a file.
pub fn share(hwnd: HWND, file: &Path) {
    if let Err(error) = try_share(hwnd, file) {
        eprintln!("[shelf] could not share {}: {error}", file.display());
    }
}

thread_local! {
    /// The handler that fills the share window, removed before the next.
    static SHARING: RefCell<Option<(DataTransferManager, i64)>> = const { RefCell::new(None) };
}

fn try_share(hwnd: HWND, file: &Path) -> Result<()> {
    let item: IStorageItem = StorageFile::GetFileFromPathAsync(&HSTRING::from(file.as_os_str()))?
        .join()?
        .cast()?;
    let items = AgileReference::new(&IIterable::<IStorageItem>::from_marshaled(vec![Some(
        item,
    )])?)?;
    let title = HSTRING::from(display_name(file));
    let interop = factory::<DataTransferManager, IDataTransferManagerInterop>()?;
    // SAFETY: our own window.
    let manager: DataTransferManager = unsafe { interop.GetForWindow(hwnd)? };
    let handler =
        TypedEventHandler::<DataTransferManager, DataRequestedEventArgs>::new(move |_, args| {
            if let Some(args) = args.as_ref() {
                let data = args.Request()?.Data()?;
                data.Properties()?.SetTitle(&title)?;
                data.SetStorageItemsReadOnly(&items.resolve()?)?;
            }
            Ok(())
        });
    let token = manager.DataRequested(&handler)?;
    SHARING.with(|sharing| {
        if let Some((manager, token)) = sharing.replace(Some((manager, token))) {
            let _ = manager.RemoveDataRequested(token);
        }
    });
    // SAFETY: our own window. Windows only shows the share window for the
    // window in front, which the island never is on its own.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
        interop.ShowShareUIForWindow(hwnd)
    }
}

/// Opens a file with its app, as a double click in Explorer would.
pub fn open(file: &Path) {
    // SAFETY: plain shell call with valid strings.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(file.as_os_str()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    // Values up to 32 are errors.
    if result.0 as usize <= 32 {
        eprintln!("[shelf] could not open {}", file.display());
    }
}

/// Opens the file's folder in Explorer, with the file selected.
pub fn show_in_folder(file: &Path) {
    // SAFETY: the item list is freed below; the call copies what it needs.
    unsafe {
        let item = ILCreateFromPathW(&HSTRING::from(file.as_os_str()));
        if item.is_null() {
            return;
        }
        if let Err(error) = SHOpenFolderAndSelectItems(item, None, 0) {
            eprintln!("[shelf] could not show {}: {error}", file.display());
        }
        ILFree(Some(item));
    }
}

/// Puts the file's path on the clipboard, as text.
pub fn copy_path(hwnd: HWND, file: &Path) {
    if let Err(error) = set_clipboard_text(hwnd, &file.display().to_string()) {
        eprintln!("[shelf] could not copy the path: {error}");
    }
}

fn set_clipboard_text(hwnd: HWND, text: &str) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the memory is filled while locked, then owned by the clipboard
    // once set; it is freed here only if setting it failed.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
        let target = GlobalLock(memory).cast::<u16>();
        if target.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(windows::core::Error::from_thread());
        }
        target.copy_from_nonoverlapping(wide.as_ptr(), wide.len());
        let _ = GlobalUnlock(memory);
        OpenClipboard(Some(hwnd))?;
        let _ = EmptyClipboard();
        let set = SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0)));
        let _ = CloseClipboard();
        if set.is_err() {
            let _ = GlobalFree(Some(memory));
        }
        set.map(|_| ())
    }
}

/// Accepts files dragged onto the island.
#[implement(IDropTarget)]
pub struct DropTarget;

const FILES: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};

/// The shelf keeps links to the files: the effect says so, when the source
/// allows it.
fn effect(allowed: DROPEFFECT) -> DROPEFFECT {
    if allowed.contains(DROPEFFECT_LINK) {
        DROPEFFECT_LINK
    } else if allowed.contains(DROPEFFECT_COPY) {
        DROPEFFECT_COPY
    } else {
        DROPEFFECT_NONE
    }
}

impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect_out: *mut DROPEFFECT,
    ) -> Result<()> {
        // A file dragged out of the shelf passes over the island first, and
        // without the shelf nothing is taken.
        let ours = with_app(|app| app.dragging_out || !app.accepts_files()).unwrap_or(true);
        // SAFETY: a plain query on the object Windows lends us.
        let files = !ours
            && data
                .as_ref()
                .is_some_and(|data| unsafe { data.QueryGetData(&FILES) }.is_ok());
        // SAFETY: Windows passes a valid pointer to the allowed effects.
        unsafe {
            *effect_out = if files {
                effect(*effect_out)
            } else {
                DROPEFFECT_NONE
            };
        }
        if files {
            with_app(|app| app.on_drag_files(true));
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect_out: *mut DROPEFFECT,
    ) -> Result<()> {
        let dragging = with_app(|app| app.dragging_files).unwrap_or(false);
        // SAFETY: as above.
        unsafe {
            *effect_out = if dragging {
                effect(*effect_out)
            } else {
                DROPEFFECT_NONE
            };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        with_app(|app| app.on_drag_files(false));
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect_out: *mut DROPEFFECT,
    ) -> Result<()> {
        let files = data.as_ref().map(dropped_files).unwrap_or_default();
        // SAFETY: as above.
        unsafe {
            *effect_out = if files.is_empty() {
                DROPEFFECT_NONE
            } else {
                effect(*effect_out)
            };
        }
        with_app(|app| app.on_files_dropped(&files));
        Ok(())
    }
}

/// The paths of the files in a drop.
fn dropped_files(data: &IDataObject) -> Vec<PathBuf> {
    // SAFETY: the medium is released below; the drop handle is only read
    // while it is held.
    unsafe {
        let Ok(mut medium) = data.GetData(&FILES) else {
            return Vec::new();
        };
        let drop = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(drop, u32::MAX, None);
        let files = (0..count)
            .filter_map(|index| {
                let length = DragQueryFileW(drop, index, None) as usize;
                let mut path = vec![0u16; length + 1];
                let copied = DragQueryFileW(drop, index, Some(&mut path)) as usize;
                (copied > 0).then(|| PathBuf::from(String::from_utf16_lossy(&path[..copied])))
            })
            .collect();
        ReleaseStgMedium(&mut medium);
        files
    }
}

impl App {
    /// The menu of a file on the shelf was used.
    pub(super) fn on_file_command(&mut self, index: usize, command: FileCommand) {
        let Some(file) = self.shelf.files().get(index).cloned() else {
            return;
        };
        match command {
            FileCommand::Open => open(&file),
            FileCommand::ShowInFolder => show_in_folder(&file),
            FileCommand::Share => share(self.hwnd, &file),
            FileCommand::CopyPath => copy_path(self.hwnd, &file),
            FileCommand::Remove => {
                self.shelf.remove(index);
                self.refresh_shelf();
            }
            FileCommand::Clear => {
                self.shelf.clear();
                self.refresh_shelf();
            }
        }
    }
}
