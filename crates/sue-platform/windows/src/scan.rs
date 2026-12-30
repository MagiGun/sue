//! Pages from a scanner, through Windows Image Acquisition: the system's
//! own dialog chooses the scanner, shows the preview and the settings and
//! writes the pictures, so every scanner Windows knows works the same way.
//!
//! The dialog needs a thread with COM in a single threaded apartment. It
//! gets one of its own here, so nothing waits for the scanner.

use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use windows::Win32::Devices::ImageAcquisition::{
    IWiaDevMgr2, IWiaItem2, WIA_DEVICE_DIALOG_USE_COMMON_UI, WIA_ERROR_BUSY, WIA_ERROR_OFFLINE,
    WIA_ERROR_PAPER_EMPTY, WIA_ERROR_WARMING_UP, WIA_S_NO_DEVICE_AVAILABLE, WiaDevMgr2,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::core::BSTR;

/// Why nothing was scanned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanError {
    /// No scanner is connected.
    NoScanner,
    /// It is off, asleep or out of reach.
    Offline,
    /// It is warming up, or another program uses it.
    Busy,
    /// No paper in the feeder.
    NoPaper,
    /// Anything else: what Windows said.
    Failed(String),
}

impl From<windows::core::Error> for ScanError {
    fn from(error: windows::core::Error) -> Self {
        let code = error.code();
        if code == WIA_S_NO_DEVICE_AVAILABLE {
            Self::NoScanner
        } else if code == WIA_ERROR_OFFLINE {
            Self::Offline
        } else if code == WIA_ERROR_BUSY || code == WIA_ERROR_WARMING_UP {
            Self::Busy
        } else if code == WIA_ERROR_PAPER_EMPTY {
            Self::NoPaper
        } else {
            let said = error.message();
            Self::Failed(if said.trim().is_empty() {
                format!("0x{:08X}", code.0)
            } else {
                said.trim().to_owned()
            })
        }
    }
}

/// Sue's window in front, which the dialog belongs to (ask on the
/// window's thread); 0 if there is none.
#[allow(
    unsafe_code,
    reason = "the active window is a Win32 call with no safe route (standing approval, rule 13)"
)]
#[must_use]
pub fn window_in_front() -> isize {
    // SAFETY: takes nothing, and answers this thread's active window or
    // null.
    unsafe { GetActiveWindow() }.0 as isize
}

/// Shows Windows's scan dialog over the window `owner` and waits until it
/// closes. Its pictures are written into the folder `dir`, called `name`.
/// None of them if it was cancelled. Call it on a thread of its own.
///
/// # Errors
/// [`ScanError`], if there is no scanner or it did not scan.
#[allow(
    unsafe_code,
    reason = "Windows Image Acquisition is COM, with no safe route (standing approval, rule 13)"
)]
pub fn scan(owner: isize, dir: &Path, name: &str) -> Result<Vec<PathBuf>, ScanError> {
    let _com = Com::start()?;
    let manager = manager()?;
    let folder = BSTR::from(dir.to_string_lossy().as_ref());
    let name = BSTR::from(name);
    let mut count = 0_i32;
    let mut files: *mut BSTR = std::ptr::null_mut();
    let mut item: Option<IWiaItem2> = None;
    // SAFETY: the texts, `count`, `files` and `item` are locals that
    // outlive the call, which waits for the dialog; the last three are
    // valid places to write to. An empty device name lets the person
    // choose. `owner` is a window or null: Windows checks it.
    let shown = unsafe {
        manager.GetImageDlg(
            WIA_DEVICE_DIALOG_USE_COMMON_UI as i32,
            &BSTR::new(),
            HWND(owner as *mut _),
            &folder,
            &name,
            &mut count,
            &mut files,
            &mut item,
        )
    };
    let paths = if files.is_null() {
        Vec::new()
    } else {
        let count = usize::try_from(count).unwrap_or(0);
        // SAFETY: a list that is not null holds `count` texts, which are
        // the caller's to free. Each is moved out once and freed when it
        // is dropped; the list itself is freed below.
        (0..count)
            .map(|at| PathBuf::from(unsafe { files.add(at).read() }.to_string()))
            .collect()
    };
    if !files.is_null() {
        // SAFETY: the list came from the call above, which has its caller
        // free it with CoTaskMemFree. Its texts were moved out.
        unsafe { CoTaskMemFree(Some(files.cast())) };
    }
    shown?;
    Ok(paths)
}

/// Whether Windows's scan service answers. It shows nothing.
///
/// # Errors
/// If it does not run.
pub fn ready() -> Result<(), ScanError> {
    let _com = Com::start()?;
    manager().map(|_| ())
}

#[allow(
    unsafe_code,
    reason = "Windows Image Acquisition is COM, with no safe route (standing approval, rule 13)"
)]
fn manager() -> Result<IWiaDevMgr2, ScanError> {
    // SAFETY: COM runs on this thread (both callers hold a `Com`), the
    // class id is a constant and the interface asked for is the class's
    // own. The answer is counted and released when dropped.
    Ok(unsafe { CoCreateInstance(&WiaDevMgr2, None, CLSCTX_LOCAL_SERVER) }?)
}

/// COM in a single threaded apartment, for as long as this lives.
struct Com {
    /// Stays on the thread that made it.
    _thread: PhantomData<*const ()>,
}

impl Com {
    #[allow(
        unsafe_code,
        reason = "starting COM has no safe call (standing approval, rule 13)"
    )]
    fn start() -> Result<Self, ScanError> {
        // SAFETY: takes no pointer. A success is paired with
        // CoUninitialize in Drop, on this same thread; a failure (the
        // thread has COM in another apartment) owes nothing.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        Ok(Self {
            _thread: PhantomData,
        })
    }
}

impl Drop for Com {
    #[allow(
        unsafe_code,
        reason = "ending COM has no safe call (standing approval, rule 13)"
    )]
    fn drop(&mut self) {
        // SAFETY: pairs the successful start, on the same thread. The
        // interfaces made under it were declared after it, so they were
        // released first.
        unsafe { CoUninitialize() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_scanner_says_becomes_a_reason() {
        let reason =
            |code: windows::core::HRESULT| ScanError::from(windows::core::Error::from(code));
        assert_eq!(reason(WIA_S_NO_DEVICE_AVAILABLE), ScanError::NoScanner);
        assert_eq!(reason(WIA_ERROR_OFFLINE), ScanError::Offline);
        assert_eq!(reason(WIA_ERROR_WARMING_UP), ScanError::Busy);
        assert_eq!(reason(WIA_ERROR_PAPER_EMPTY), ScanError::NoPaper);
        let other = reason(windows::core::HRESULT(0x8021_7777_u32 as i32));
        assert_eq!(other, ScanError::Failed("0x80217777".to_owned()));
    }

    /// Asks for the service only, so no dialog opens on the machine that
    /// runs the tests. A server without the scan service is fine too.
    #[test]
    fn the_scan_service_is_asked_without_a_window() {
        std::thread::spawn(|| match ready() {
            Ok(()) => {}
            Err(error) => println!("no scan service here: {error:?}"),
        })
        .join()
        .unwrap();
    }
}
