//! The `.suerice` format number. Sue reads only files of the current
//! format; a file from an older release is refused, not converted.

use crate::RiceError;

/// The format of [`crate::DEFAULT_RICE`], declared in its header as
/// `# sue-rice format 8`.
pub const RICE_FORMAT: u32 = 8;

const MARKER: &str = "# sue-rice format ";

/// The format a `.suerice` text declares in its header; a file without the
/// marker is format 1.
#[must_use]
pub fn format_of(text: &str) -> u32 {
    text.lines()
        .take_while(|line| line.trim_start().starts_with('#') || line.trim().is_empty())
        .find_map(|line| line.trim().strip_prefix(MARKER)?.trim().parse().ok())
        .unwrap_or(1)
}

/// Refuses a file written by an older release.
///
/// # Errors
/// [`RiceError::OldFormat`] when `text` declares a format below
/// [`RICE_FORMAT`].
pub fn check_format(text: &str) -> Result<(), RiceError> {
    let found = format_of(text);
    if found < RICE_FORMAT {
        return Err(RiceError::OldFormat {
            found,
            current: RICE_FORMAT,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DEFAULT_RICE;

    #[test]
    fn the_shipped_default_is_current() {
        assert_eq!(format_of(DEFAULT_RICE), RICE_FORMAT);
        assert!(check_format(DEFAULT_RICE).is_ok());
    }

    #[test]
    fn an_older_format_is_refused() {
        let old = DEFAULT_RICE.replacen("# sue-rice format 8", "# sue-rice format 7", 1);
        assert_eq!(
            check_format(&old),
            Err(RiceError::OldFormat {
                found: 7,
                current: 8
            })
        );
        assert!(check_format("[layout]\n").is_err(), "no marker is format 1");
    }
}
