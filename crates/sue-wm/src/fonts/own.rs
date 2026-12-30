//! The fonts added to Sue from a file. They live in a folder of Sue's own,
//! so a tablet or a browser, whose system takes no fonts, can letter a
//! comic in them too.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use super::{FontFace, FontFamilyInfo, Library, gather, is_font_file, library, read_faces};

/// Why a font could not be added.
#[derive(Debug)]
pub enum AddError {
    /// Sue has no folder to keep it in.
    NoFolder,
    /// The file holds no font Sue can draw.
    NotAFont,
    /// It could not be written.
    Write(io::Error),
}

impl fmt::Display for AddError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFolder => f.write_str(&tr!("font-no-folder")),
            Self::NotAFont => f.write_str(&tr!("font-not-a-font")),
            Self::Write(error) => error.fmt(f),
        }
    }
}

/// Where the added fonts are kept (call before the first look at the
/// library).
pub fn set_folder(dir: PathBuf) {
    library().own_dir = Some(dir);
}

/// The faces kept in `dir`.
pub(super) fn kept(dir: &Path) -> Vec<FontFace> {
    sue_platform::fs::list_dir(dir, false)
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| !entry.is_dir && is_font_file(&entry.path))
        .flat_map(|entry| read_faces(&entry.path))
        .collect()
}

/// `families` with the added faces `own` among them. A face the device
/// has too is listed once, as the device's.
pub(super) fn joined(families: &[FontFamilyInfo], own: &[FontFace]) -> Vec<FontFamilyInfo> {
    let mine = |face: &&FontFace| !own.iter().any(|known| known.path == face.path);
    gather(
        families
            .iter()
            .flat_map(|family| &family.faces)
            .filter(mine)
            .chain(own)
            .cloned(),
    )
}

/// Adds the font file `bytes`, called `file`, and answers its family. It is
/// in every font menu from the next frame. A font Sue has already is not
/// kept twice.
///
/// # Errors
/// If it is no font, or cannot be kept.
pub fn add(file: &Path, bytes: &[u8]) -> Result<String, AddError> {
    // A damaged file is found here, not in the middle of a page.
    if !is_font_file(file)
        || ttf_parser::Face::parse(bytes, 0).map_or(true, |face| face.number_of_glyphs() < 2)
    {
        return Err(AddError::NotAFont);
    }
    let mut library = library();
    library.poll();
    let dir = library.own_dir.clone().ok_or(AddError::NoFolder)?;
    let path = free_name(&dir, file);
    sue_platform::fs::create_dir_all(&dir).map_err(AddError::Write)?;
    sue_platform::fs::write_atomic(&path, bytes).map_err(AddError::Write)?;
    let faces = read_faces(&path);
    let Some(family) = faces.first().map(|face| face.family.clone()) else {
        let _ = sue_platform::fs::remove_file(&path);
        return Err(AddError::NotAFont);
    };
    if faces.iter().all(|face| library.knows(face)) {
        let _ = sue_platform::fs::remove_file(&path);
        return Ok(family);
    }
    library.own.extend(faces);
    library.join();
    Ok(family)
}

/// Whether `family` has faces added to Sue.
#[must_use]
pub fn is_added(family: &str) -> bool {
    library()
        .own
        .iter()
        .any(|face| face.family.eq_ignore_ascii_case(family))
}

/// Takes the added files of `family` away again. Fonts of the device stay.
///
/// # Errors
/// If a file cannot be deleted. The font stays then.
pub fn remove(family: &str) -> io::Result<()> {
    let mut library = library();
    let files: Vec<PathBuf> = library
        .own
        .iter()
        .filter(|face| face.family.eq_ignore_ascii_case(family))
        .map(|face| face.path.clone())
        .collect();
    for file in files {
        if sue_platform::fs::exists(&file) {
            sue_platform::fs::remove_file(&file)?;
        }
        library.own.retain(|face| face.path != file);
        library.files.remove(&file);
        let gone: Vec<FontFamilyInfo> = library.families.to_vec();
        library.families = gather(
            gone.into_iter()
                .flat_map(|family| family.faces)
                .filter(|face| face.path != file),
        )
        .into();
    }
    Ok(())
}

impl Library {
    fn knows(&self, face: &FontFace) -> bool {
        self.families
            .iter()
            .filter(|family| family.name.eq_ignore_ascii_case(&face.family))
            .flat_map(|family| &family.faces)
            .any(|known| known.weight == face.weight && known.italic == face.italic)
    }

    /// Lists the added faces with the others.
    pub(super) fn join(&mut self) {
        self.families = joined(&self.families, &self.own).into();
    }
}

/// The file's own name in `dir`, with a number when that is taken.
fn free_name(dir: &Path, file: &Path) -> PathBuf {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let extension = file.extension().unwrap_or_default().to_string_lossy();
    let mut path = dir.join(format!("{stem}.{extension}"));
    let mut count = 2;
    while sue_platform::fs::exists(&path) {
        path = dir.join(format!("{stem} {count}.{extension}"));
        count += 1;
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test, as every test of the crate shares one library.
    #[test]
    fn a_font_is_added_once_found_at_the_next_start_and_taken_away_again() {
        let dir = std::env::temp_dir().join(format!("sue-own-fonts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let font = super::super::M_PLUS;
        assert!(matches!(
            add(Path::new("Page.ttf"), b"not a font at all"),
            Err(AddError::NotAFont)
        ));
        assert!(matches!(
            add(Path::new("page.png"), font),
            Err(AddError::NotAFont)
        ));
        // A cut off file names its family but cannot be drawn.
        assert!(matches!(
            add(Path::new("Page.ttf"), &font[..200]),
            Err(AddError::NotAFont)
        ));
        set_folder(dir.clone());
        // No scan of the device: only what is added counts here.
        {
            let mut library = library();
            library.scan = super::super::Scan::Done;
            library.families = Vec::new().into();
        }
        let family = add(Path::new("Page.ttf"), font).unwrap();
        assert!(is_added(&family) && is_added(&family.to_uppercase()));
        assert!(super::super::find(&family).is_some());
        assert_eq!(kept(&dir).len(), 1);
        assert_eq!(add(Path::new("Page.ttf"), font).unwrap(), family);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "kept once");
        // As the next start finds it.
        let next = joined(&[], &kept(&dir));
        assert_eq!(next.len(), 1);
        assert_eq!(next[0].name, family);
        remove(&family).unwrap();
        assert!(!is_added(&family));
        assert!(super::super::find(&family).is_none());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
