//! Personal lettering presets. They never store the text, its anchor,
//! direction, path or language. Applying one writes ordinary text properties.

use std::io::{ErrorKind, Read};
use std::path::Path;

use sue_io::DelimitedFormat;
use sue_type::raster::Justify;

use crate::color::{hex, parse_hex};
use crate::lettering::{Look, style_bits, text_style};

const NAME: &str = "lettering_styles.txt";
const HEADER: &str = "Sue Paint lettering styles 1";
const MAX: usize = 256;
const LIMIT: usize = 256 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Shelf(pub Vec<(String, Look)>);

fn number(value: &str, range: std::ops::RangeInclusive<f32>) -> Option<f32> {
    value.parse().ok().filter(|x| range.contains(x))
}

impl Shelf {
    pub fn add(&mut self, name: &str, mut look: Look) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty()
            || name.len() > 160
            || name.chars().any(char::is_control)
            || look.font.len() > 512
            || look.font.chars().any(char::is_control)
            || !(1.0..=4096.0).contains(&look.size)
            || !(-1.0..=8.).contains(&look.tracking)
            || !(0.0..=10.).contains(&look.leading)
            || self.0.len() >= MAX
        {
            return Err(tr!("lettering-name-invalid"));
        }
        let key = name.to_lowercase();
        if self.0.iter().any(|(n, _)| n.to_lowercase() == key) {
            return Err(tr!("lettering-name-taken"));
        }
        // These belong to each destination layer.
        look.center = false;
        look.vertical = false;
        self.0.push((name.to_owned(), look));
        Ok(())
    }

    fn encode(&self) -> Vec<u8> {
        let mut rows = vec![vec![HEADER.to_owned()]];
        for (name, look) in &self.0 {
            rows.push(vec![
                name.clone(),
                look.font.clone(),
                look.size.to_string(),
                hex(look.rgb),
                look.tracking.to_string(),
                look.leading.to_string(),
                (look.justify as u8).to_string(),
                style_bits(look.style).to_string(),
            ]);
        }
        DelimitedFormat::tsv().write_rows(&rows)
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > LIMIT || std::str::from_utf8(bytes).is_err() {
            return None;
        }
        let mut rows = DelimitedFormat::tsv()
            .read_rows_checked(bytes, MAX * 8 + 1)
            .ok()?
            .into_iter();
        if rows.next()? != [HEADER] {
            return None;
        }
        let mut shelf = Self::default();
        for row in rows {
            let [name, font, size, rgb, tracking, leading, justify, bits] = row.as_slice() else {
                return None;
            };
            let bits = bits.parse::<u8>().ok().filter(|n| *n < 16)?;
            shelf
                .add(
                    name,
                    Look {
                        font: font.clone(),
                        size: number(size, 1.0..=4096.)?,
                        rgb: parse_hex(rgb)?,
                        tracking: number(tracking, -1.0..=8.)?,
                        leading: number(leading, 0.0..=10.)?,
                        justify: match justify.as_str() {
                            "0" => Justify::Start,
                            "1" => Justify::Middle,
                            "2" => Justify::End,
                            _ => return None,
                        },
                        style: text_style(bits),
                        center: false,
                        vertical: false,
                    },
                )
                .ok()?;
        }
        Some(shelf)
    }

    pub fn load(folder: Option<&Path>) -> Result<Self, String> {
        let Some(folder) = folder else {
            return Ok(Self::default());
        };
        let file = match sue_platform::fs::open(folder.join(NAME)) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(_) => return Err(tr!("lettering-read-error")),
        };
        let mut bytes = Vec::new();
        file.take(LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| tr!("lettering-read-error"))?;
        Self::decode(&bytes).ok_or_else(|| tr!("lettering-read-error"))
    }

    /// Don't overwrite another instance's edits, or an unreadable file.
    pub fn replace(&mut self, folder: Option<&Path>, next: Self) -> Result<(), String> {
        let folder = folder.ok_or_else(|| tr!("lettering-write-error"))?;
        if Self::load(Some(folder))? != *self {
            return Err(tr!("lettering-shelf-changed"));
        }
        let bytes = next.encode();
        if bytes.len() > LIMIT {
            return Err(tr!("lettering-write-error"));
        }
        sue_platform::fs::create_dir_all(folder).map_err(|_| tr!("lettering-write-error"))?;
        sue_platform::write_atomic(&folder.join(NAME), &bytes)
            .map_err(|_| tr!("lettering-write-error"))?;
        *self = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lettering::Lettering;

    #[test]
    fn styles_round_trip_only_type_and_refuse_damaged_or_unsupported_shelves() {
        let mut text = Lettering::new([130., 120.], [12, 8, 245]);
        text.font = "A \"font\"".into();
        text.size = 15.25;
        text.center = true;
        text.vertical = true;
        text.tracking = -0.18;
        text.leading = 1.3;
        text.justify = Justify::End;
        text.style = text_style(13);
        text.content = "Private words".into();
        let mut shelf = Shelf::default();
        shelf.add(" 議論 ", Look::of(&text)).unwrap();
        assert!(shelf.add("議論", Look::of(&text)).is_err());
        let encoded = shelf.encode();
        assert!(!String::from_utf8_lossy(&encoded).contains("Private"));
        assert_eq!(Shelf::decode(&encoded), Some(shelf.clone()));
        assert!(!shelf.0[0].1.center && !shelf.0[0].1.vertical);
        assert!(Shelf::decode(b"Sue Paint lettering styles 2").is_none());
        assert!(Shelf::decode(&[0xff, 0xfe]).is_none());
        assert!(
            Shelf::decode(format!("{HEADER}\nstyle\tfont\tNaN\t#112233\t0\t1\t0\t4").as_bytes())
                .is_none()
        );
    }
}
