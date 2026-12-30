//! Where Windows keeps a person's own folders. Documents and Downloads
//! can be moved (to another drive, or into OneDrive), so their place is
//! asked for, never guessed from the home folder.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    FOLDERID_Documents, FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
};
use windows::core::GUID;

/// The person's Documents folder; `None` if Windows does not say.
#[must_use]
pub fn documents() -> Option<PathBuf> {
    known(&FOLDERID_Documents)
}

/// The person's Downloads folder; `None` if Windows does not say.
#[must_use]
pub fn downloads() -> Option<PathBuf> {
    known(&FOLDERID_Downloads)
}

#[allow(
    unsafe_code,
    reason = "a known folder is a Win32 call with no safe route (standing approval, rule 13)"
)]
fn known(id: &GUID) -> Option<PathBuf> {
    // SAFETY: `id` is a valid GUID that outlives the call, and no token is
    // passed, which asks for the person running Sue. The call answers a
    // string it allocated, freed below.
    let text = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?;
    // SAFETY: on success `text` is a valid string ended by a zero, read
    // before it is freed.
    let path = OsString::from_wide(unsafe { text.as_wide() });
    // SAFETY: the string came from the call above, which has its caller
    // free it with CoTaskMemFree, and nothing refers to it any more.
    unsafe { CoTaskMemFree(Some(text.0.cast())) };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_says_where_documents_and_downloads_are() {
        let documents = documents().expect("every person has a Documents folder");
        let downloads = downloads().expect("every person has a Downloads folder");
        assert!(documents.is_absolute() && downloads.is_absolute());
        assert_ne!(documents, downloads);
    }
}
