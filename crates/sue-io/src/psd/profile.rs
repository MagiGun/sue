//! Photoshop image resources 1039 (embedded ICC) and 1041 (untagged).
//! Walk headers only so the thumbnail path can skip even very large
//! unrelated previews and metadata without loading their contents.
use crate::press::MAX_PROFILE_BYTES;
use std::io::{Read, Seek, SeekFrom};

#[derive(Default)]
pub(super) enum Profile {
    #[default]
    None,
    Unsupported,
    Embedded(Vec<u8>),
}

impl Profile {
    pub fn read<R: Read + Seek + ?Sized>(
        input: &mut R,
        length: u64,
        cancelled: impl Fn() -> bool,
    ) -> Self {
        // An invalid resource directory cannot be used for color decisions.
        scan(input, length, cancelled).unwrap_or(Self::Unsupported)
    }
    pub fn convert<'a>(
        &self,
        planes: impl IntoIterator<Item = (&'a mut [u8], &'a mut [i8])>,
    ) -> Result<bool, String> {
        if let Self::Embedded(bytes) = self {
            super::deep::to_srgb(bytes, planes)
        } else {
            Ok(false)
        }
    }
    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Embedded(bytes) => Some(bytes),
            Self::None | Self::Unsupported => None,
        }
    }
    pub fn present(&self) -> bool {
        !matches!(self, Self::None)
    }
}

fn scan<R: Read + Seek + ?Sized>(
    input: &mut R,
    length: u64,
    cancelled: impl Fn() -> bool,
) -> Option<Profile> {
    if length == 0 {
        return Some(Profile::None);
    }
    let start = input.stream_position().ok()?;
    let end = start.checked_add(length)?;
    let mut offset = start;
    let mut found = Profile::None;
    let mut untagged = false;
    // Limit seeks on documents with long chains of tiny resources.
    for _ in 0..8192 {
        if cancelled() {
            return None;
        }
        if offset == end {
            return Some(if untagged { Profile::None } else { found });
        }
        if end.checked_sub(offset)? < 12 {
            return None;
        }
        input.seek(SeekFrom::Start(offset)).ok()?;
        let mut tag = [0; 7];
        input.read_exact(&mut tag).ok()?;
        if &tag[..4] != b"8BIM" {
            return None;
        }
        let id = u16::from_be_bytes([tag[4], tag[5]]);
        let name = (u64::from(tag[6]) + 1).next_multiple_of(2);
        let header = offset.checked_add(6 + name)?;
        let body = header.checked_add(4)?;
        if body > end {
            return None;
        }
        input.seek(SeekFrom::Start(header)).ok()?;
        let mut size = [0; 4];
        input.read_exact(&mut size).ok()?;
        let size = u64::from(u32::from_be_bytes(size));
        offset = body.checked_add(size.next_multiple_of(2))?;
        if offset > end {
            return None;
        }
        match id {
            1039 => {
                if !matches!(found, Profile::None)
                    || !(132..=MAX_PROFILE_BYTES as u64).contains(&size)
                {
                    found = Profile::Unsupported;
                } else {
                    let mut bytes = vec![0; size as usize];
                    input.read_exact(&mut bytes).ok()?;
                    found = Profile::Embedded(bytes);
                }
            }
            1041 => {
                if size != 1 {
                    return None;
                }
                let mut flag = [0];
                input.read_exact(&mut flag).ok()?;
                match flag[0] {
                    0 => {}
                    1 => untagged = true,
                    _ => return None,
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn item(tag: u16, name: &[u8], content: &[u8]) -> Vec<u8> {
        let mut out = b"8BIM".to_vec();
        out.extend(tag.to_be_bytes());
        out.push(name.len() as u8);
        out.extend(name);
        out.resize(out.len().next_multiple_of(2), 0);
        out.extend((content.len() as u32).to_be_bytes());
        out.extend(content);
        out.resize(out.len().next_multiple_of(2), 0);
        out
    }
    fn inspect(data: &[u8]) -> Profile {
        Profile::read(&mut Cursor::new(data), data.len() as u64, || false)
    }
    #[test]
    fn names_alignment_untagged_and_duplicates_are_respected() {
        let a = item(1005, b"wide", &[22; 17]);
        let b = item(1039, b"tag", &[9; 141]);
        let c = item(1041, b"", &[1]);
        assert!(matches!(inspect(&a), Profile::None));
        assert!(
            matches!(inspect(&[a.clone(),b.clone()].concat()),Profile::Embedded(bytes) if bytes==vec![9;141])
        );
        assert!(matches!(
            inspect(&[a, b.clone(), b.clone()].concat()),
            Profile::Unsupported
        ));
        assert!(matches!(
            inspect(&[b.clone(), c.clone()].concat()),
            Profile::None
        ));
        assert!(matches!(inspect(&[c, b.clone()].concat()), Profile::None));
        assert!(matches!(inspect(&b[..b.len() - 2]), Profile::Unsupported));
    }
}
