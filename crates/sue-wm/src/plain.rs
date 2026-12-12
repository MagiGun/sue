//! Errors in words people can act on. A failed save or open says what
//! happened and what to do next ("The disk is full. Free some space, or
//! save somewhere else.") instead of the operating system's message and
//! code. Anything else keeps its own words.

use std::any::Any;
use std::fmt::Display;
use std::io;

/// `error` as a sentence people can act on: a lack of permission, a full
/// disk, a read-only disk, a file another program holds, a file that is
/// gone or a damaged file read as such; any other error as it says
/// itself. Works for an [`io::Error`] and for any error or text that
/// carries one's `(os error N)`.
#[must_use]
pub fn plain_error<E: Display + 'static>(error: &E) -> String {
    let text = error.to_string();
    let any: &dyn Any = error;
    let io = any.downcast_ref::<io::Error>().map_or_else(
        || os_error(&text).map(io::Error::from_raw_os_error),
        |io| {
            Some(
                io.raw_os_error()
                    .map_or_else(|| io::Error::from(io.kind()), io::Error::from_raw_os_error),
            )
        },
    );
    io.and_then(|io| sentence(&io)).unwrap_or(text)
}

/// The sentence for `error`, when it is a kind people can do something
/// about.
fn sentence(error: &io::Error) -> Option<String> {
    use io::ErrorKind as Kind;
    if sue_platform::fs::in_use(error) {
        return Some(tr!("error-in-use"));
    }
    Some(match error.kind() {
        Kind::PermissionDenied => tr!("error-permission-denied"),
        Kind::StorageFull | Kind::QuotaExceeded => tr!("error-disk-full"),
        Kind::ReadOnlyFilesystem => tr!("error-read-only"),
        Kind::NotFound => tr!("error-not-found"),
        Kind::InvalidData | Kind::UnexpectedEof => tr!("error-damaged"),
        _ => return None,
    })
}

/// The `N` of an `(os error N)` in `text`.
fn os_error(text: &str) -> Option<i32> {
    let start = text.rfind("(os error ")? + "(os error ".len();
    let rest = &text[start..];
    rest[..rest.find(')')?].trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_io_errors_read_as_what_to_do() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let plain = |kind| plain_error(&io::Error::from(kind));
        assert_eq!(
            plain(io::ErrorKind::PermissionDenied),
            "Sue is not allowed to use that file or folder. Pick another place, or check its permissions."
        );
        assert_eq!(
            plain(io::ErrorKind::StorageFull),
            "The disk is full. Free some space, or save somewhere else."
        );
        assert_eq!(
            plain(io::ErrorKind::ReadOnlyFilesystem),
            "That disk or folder is read-only. Pick another place."
        );
        assert_eq!(
            plain(io::ErrorKind::ResourceBusy),
            "Another program has the file open. Close it there and try again."
        );
        assert_eq!(
            plain(io::ErrorKind::NotFound),
            "The file or its folder is not there any more."
        );
        assert_eq!(
            plain(io::ErrorKind::InvalidData),
            "The file is damaged or is not what its name says."
        );
        // Kept as text (a wrapped error) it still reads plainly.
        let wrapped = format!("writing: {}", io::Error::from_raw_os_error(2));
        assert_eq!(
            plain_error(&wrapped),
            "The file or its folder is not there any more."
        );
        // What it cannot place keeps its own words.
        assert_eq!(plain_error(&"no layers"), "no layers");
        assert_eq!(
            plain_error(&io::Error::other("the encoder gave up")),
            "the encoder gave up"
        );
    }
}
