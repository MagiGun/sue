//! Palette files of other programs: lists of hex colors (`.hex`), JASC
//! and RIFF palettes (`.pal`), color tables (`.act`), GIMP palettes
//! (`.gpl`), Adobe swatches (`.ase`, `.aco`), and the palettes inside
//! Aseprite files, PNG and GIF pictures.
//!
//! Colors are sRGB. What a file keeps in another way (CMYK, Lab, gray) is
//! converted without a profile, since these files name none.

use std::fmt::Write as _;

/// A place of a palette: its color and the color's name, `None` for an
/// empty or a clear one.
pub type Cell = Option<([u8; 3], String)>;

/// A palette read from a file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Palette {
    /// What the file calls it.
    pub name: Option<String>,
    /// Its places, in order.
    pub cells: Vec<Cell>,
}

/// The kinds of palette Sue writes, in the order it offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A GIMP palette, the only one that keeps empty places.
    Gimp,
    /// A hex color on each line.
    Hex,
    /// The palette of Paint Shop Pro, as text.
    Jasc,
    /// The palette of Windows.
    Riff,
    /// A color table of 256 places.
    Table,
    /// Swatches that several Adobe programs share.
    Exchange,
    /// The swatches of Photoshop.
    Photoshop,
}

impl Kind {
    /// Every kind.
    pub const ALL: [Self; 7] = [
        Self::Gimp,
        Self::Hex,
        Self::Jasc,
        Self::Riff,
        Self::Table,
        Self::Exchange,
        Self::Photoshop,
    ];

    /// The extension of its files. Two kinds share `pal`, the first of
    /// them is the one written.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Gimp => "gpl",
            Self::Hex => "hex",
            Self::Jasc | Self::Riff => "pal",
            Self::Table => "act",
            Self::Exchange => "ase",
            Self::Photoshop => "aco",
        }
    }

    /// The kind that is written as `extension`.
    #[must_use]
    pub fn of(extension: &str) -> Option<Self> {
        let all = Self::ALL.into_iter();
        let mut named = all.filter(|kind| kind.extension().eq_ignore_ascii_case(extension));
        named.next()
    }
}

/// The comment line that stands for an empty place in a GIMP palette.
pub const GPL_EMPTY: &str = "# Sue: empty cell";

const SHORT: &str = "the palette file ends too early";
const NO_PALETTE: &str = "that picture has no palette";
/// More colors than any palette has, against files that only claim them.
const MOST: usize = 65_536;

/// Reads a palette file. `extension` is only needed for the two kinds
/// that do not say what they are, `.act` and `.aco`.
///
/// # Errors
/// A file that is damaged, or a picture without a palette.
pub fn read(extension: &str, bytes: &[u8]) -> Result<Palette, String> {
    let is = |wanted: &str| extension.eq_ignore_ascii_case(wanted);
    if bytes.starts_with(b"ASEF") {
        return exchange(bytes);
    }
    if crate::ase::sniff(bytes) {
        return aseprite(bytes);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return png(bytes);
    }
    if bytes.starts_with(b"GIF8") {
        return gif(bytes);
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"PAL ") {
        return riff(bytes);
    }
    if is("act") {
        return table(bytes);
    }
    if is("aco") {
        return photoshop(bytes);
    }
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    if text.starts_with("JASC-PAL") {
        return jasc(text);
    }
    Ok(list(text))
}

/// `cells` called `name`, as a file.
///
/// # Errors
/// More colors than the kind holds.
pub fn write(kind: Kind, name: &str, cells: &[Cell]) -> Result<Vec<u8>, String> {
    let name = name.replace(['\n', '\r'], " ");
    let colors: Vec<&([u8; 3], String)> = cells.iter().flatten().collect();
    let most = if kind == Kind::Table { 256 } else { 65_535 };
    if colors.len() > most || (kind == Kind::Table && used(cells) > most) {
        return Err("that is more colors than such a file holds".to_owned());
    }
    Ok(match kind {
        Kind::Gimp => gimp(&name, cells),
        Kind::Hex => {
            let mut text = String::new();
            for ([r, g, b], _) in colors {
                let _ = writeln!(text, "{r:02x}{g:02x}{b:02x}");
            }
            text.into_bytes()
        }
        Kind::Jasc => {
            let mut text = format!("JASC-PAL\r\n0100\r\n{}\r\n", colors.len());
            for ([r, g, b], _) in colors {
                let _ = write!(text, "{r} {g} {b}\r\n");
            }
            text.into_bytes()
        }
        Kind::Riff => {
            let body = 4 + colors.len() as u32 * 4;
            let mut out = b"RIFF".to_vec();
            out.extend((body + 12).to_le_bytes());
            out.extend(b"PAL data");
            out.extend(body.to_le_bytes());
            out.extend([0x00, 0x03]);
            out.extend((colors.len() as u16).to_le_bytes());
            for ([r, g, b], _) in colors {
                out.extend([*r, *g, *b, 0]);
            }
            out
        }
        Kind::Table => {
            let places = &cells[..used(cells)];
            let mut out: Vec<u8> = places
                .iter()
                .flat_map(|cell| cell.as_ref().map_or([0; 3], |(rgb, _)| *rgb))
                .collect();
            out.resize(256 * 3, 0);
            out.extend((places.len() as u16).to_be_bytes());
            let clear = places.iter().position(Option::is_none);
            out.extend(clear.map_or(u16::MAX, |clear| clear as u16).to_be_bytes());
            out
        }
        Kind::Exchange => {
            let mut out = b"ASEF\0\x01\0\0".to_vec();
            out.extend((colors.len() as u32 + 2).to_be_bytes());
            let group = counted_name(&name);
            block(&mut out, 0xC001, &group);
            for (rgb, name) in colors {
                let mut body = counted_name(&said(*rgb, name));
                body.extend(b"RGB ");
                for channel in rgb {
                    body.extend((f32::from(*channel) / 255.0).to_be_bytes());
                }
                // A color of its own, neither shared nor a spot color.
                body.extend(2_u16.to_be_bytes());
                block(&mut out, 0x0001, &body);
            }
            block(&mut out, 0xC002, &[]);
            out
        }
        Kind::Photoshop => {
            let mut out = Vec::new();
            // Once without names for old programs, and once with them.
            for version in [1_u16, 2] {
                out.extend(version.to_be_bytes());
                out.extend((colors.len() as u16).to_be_bytes());
                for (rgb, name) in &colors {
                    out.extend([0, 0]);
                    for channel in rgb {
                        out.extend([*channel, *channel]);
                    }
                    out.extend([0, 0]);
                    if version == 2 {
                        let name = units(&said(*rgb, name));
                        out.extend((name.len() as u32 / 2).to_be_bytes());
                        out.extend(name);
                    }
                }
            }
            out
        }
    })
}

/// How many places there are up to the last color.
fn used(cells: &[Cell]) -> usize {
    cells
        .iter()
        .rposition(Option::is_some)
        .map_or(0, |at| at + 1)
}

/// What a color without a name is called where each needs one.
fn said(rgb: [u8; 3], name: &str) -> String {
    if name.is_empty() {
        hex(rgb)
    } else {
        name.to_owned()
    }
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// A name from a file, `""` for one that only says the color again.
fn named(rgb: [u8; 3], name: &str) -> String {
    let name = name.trim_end_matches('\0').trim();
    let empty = name.eq_ignore_ascii_case("untitled")
        || name
            .trim_start_matches('#')
            .eq_ignore_ascii_case(&hex(rgb)[1..]);
    if empty {
        String::new()
    } else {
        name.to_owned()
    }
}

fn gimp(name: &str, cells: &[Cell]) -> Vec<u8> {
    let mut text = format!("GIMP Palette\nName: {name}\nColumns: 8\n#\n");
    for cell in cells {
        let _ = match cell {
            None => writeln!(text, "{GPL_EMPTY}"),
            Some((rgb, name)) => {
                let [r, g, b] = rgb;
                let name = said(*rgb, &name.replace(['\n', '\r'], " "));
                writeln!(text, "{r:3} {g:3} {b:3}\t{name}")
            }
        };
    }
    text.into_bytes()
}

/// A GIMP palette or a list of colors: on each line `R G B` with a name,
/// or a hex color.
fn list(text: &str) -> Palette {
    let mut out = Palette::default();
    for line in text.lines().map(str::trim) {
        if line == GPL_EMPTY {
            out.cells.push(None);
            continue;
        }
        if let Some(name) = line.strip_prefix("Name:") {
            let name = name.trim();
            if !name.is_empty() {
                out.name = Some(name.to_owned());
            }
            continue;
        }
        let Some(first) = line.split_whitespace().next() else {
            continue;
        };
        if let Some(rgb) = hex_of(first) {
            out.cells.push(Some((rgb, String::new())));
        } else if let Some((rgb, name)) = triple(line) {
            out.cells.push(Some((rgb, named(rgb, &name))));
        }
    }
    out
}

/// `#rrggbb`, `rrggbb`, the short `#rgb`, `#rrggbbaa` as web pages have
/// it, or `aarrggbb` as paint.net lists them.
fn hex_of(word: &str) -> Option<[u8; 3]> {
    let digits = word.trim_start_matches('#');
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let number = u32::from_str_radix(digits, 16).ok()?;
    let [first, r, g, b] = number.to_be_bytes();
    let marked = word.starts_with('#');
    match digits.len() {
        8 if marked => Some([first, r, g]),
        6 | 8 => Some([r, g, b]),
        3 if marked => Some([number >> 8, number >> 4, number].map(|part| (part & 15) as u8 * 17)),
        _ => None,
    }
}

/// Three numbers of 0 to 255 and what follows them.
fn triple(line: &str) -> Option<([u8; 3], String)> {
    let mut words = line.split_whitespace();
    let mut number = || words.next()?.parse::<u8>().ok();
    let rgb = [number()?, number()?, number()?];
    Some((rgb, words.collect::<Vec<_>>().join(" ")))
}

fn jasc(text: &str) -> Result<Palette, String> {
    let mut lines = text.lines().map(str::trim).skip(2);
    let count: usize = lines
        .next()
        .and_then(|line| line.parse().ok())
        .ok_or(SHORT)?;
    let mut cells = Vec::new();
    for line in lines.filter(|line| !line.is_empty()).take(count.min(MOST)) {
        let (rgb, alpha) = triple(line).ok_or(SHORT)?;
        // Some programs write how solid a color is as a fourth number.
        cells.push((alpha != "0").then(|| (rgb, String::new())));
    }
    if cells.is_empty() {
        return Err(SHORT.to_owned());
    }
    Ok(Palette { name: None, cells })
}

fn riff(bytes: &[u8]) -> Result<Palette, String> {
    // Chunks after the form's name, each padded to two bytes.
    let mut at = 12;
    while let Some(head) = bytes.get(at..at + 8) {
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        if &head[..4] == b"data" {
            let body = bytes.get(at + 8..).unwrap_or_default();
            let count = body.get(2..4).ok_or(SHORT)?;
            let count = usize::from(u16::from_le_bytes([count[0], count[1]]));
            let colors = body.get(4..4 + count * 4).ok_or(SHORT)?;
            return Ok(Palette {
                name: None,
                cells: plain(colors.as_chunks::<4>().0.iter().map(|c| [c[0], c[1], c[2]])),
            });
        }
        at = at
            .saturating_add(8)
            .saturating_add(size.saturating_add(size & 1));
    }
    Err(SHORT.to_owned())
}

fn plain(colors: impl Iterator<Item = [u8; 3]>) -> Vec<Cell> {
    colors.map(|rgb| Some((rgb, String::new()))).collect()
}

/// Leaves out the black that only fills a table up, where the colors
/// before it have a black already.
fn unfilled(cells: &mut Vec<Cell>) {
    let black = |cell: &Cell| cell.as_ref().is_some_and(|(rgb, _)| *rgb == [0; 3]);
    let end = cells
        .iter()
        .rposition(|cell| !black(cell))
        .map_or(0, |at| at + 1);
    let keep = usize::from(!cells[..end].iter().any(black));
    cells.truncate(end + keep);
}

fn table(bytes: &[u8]) -> Result<Palette, String> {
    let colors = bytes.get(..768).ok_or(SHORT)?;
    let mut cells = plain(colors.as_chunks::<3>().0.iter().copied());
    if let Some(end) = bytes.get(768..772) {
        let count = usize::from(u16::from_be_bytes([end[0], end[1]]));
        let clear = usize::from(u16::from_be_bytes([end[2], end[3]]));
        if (1..=256).contains(&count) {
            cells.truncate(count);
        }
        if let Some(cell) = cells.get_mut(clear) {
            *cell = None;
        }
    } else {
        unfilled(&mut cells);
    }
    Ok(Palette { name: None, cells })
}

/// Big-endian numbers from a file.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], String> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or(SHORT)?;
        self.0 = rest;
        Ok(taken)
    }

    fn short(&mut self) -> Result<u16, String> {
        let two = self.take(2)?;
        Ok(u16::from_be_bytes([two[0], two[1]]))
    }

    fn long(&mut self) -> Result<u32, String> {
        Ok(u32::from(self.short()?) << 16 | u32::from(self.short()?))
    }

    fn float(&mut self) -> Result<f32, String> {
        let value = f32::from_bits(self.long()?);
        Ok(if value.is_finite() { value } else { 0.0 })
    }

    /// `count` UTF-16 units.
    fn text(&mut self, count: usize) -> Result<String, String> {
        let pairs = self.take(count.checked_mul(2).ok_or(SHORT)?)?;
        let pairs = pairs.as_chunks::<2>().0.iter();
        let units: Vec<u16> = pairs.map(|pair| u16::from_be_bytes(*pair)).collect();
        Ok(String::from_utf16_lossy(&units))
    }
}

/// `text` in UTF-16 with the zero that ends it.
fn units(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().take(1000).chain([0]);
    units.flat_map(u16::to_be_bytes).collect()
}

fn counted_name(text: &str) -> Vec<u8> {
    let name = units(text);
    let mut out = (name.len() as u16 / 2).to_be_bytes().to_vec();
    out.extend(name);
    out
}

fn block(out: &mut Vec<u8>, kind: u16, body: &[u8]) {
    out.extend(kind.to_be_bytes());
    out.extend((body.len() as u32).to_be_bytes());
    out.extend(body);
}

fn exchange(bytes: &[u8]) -> Result<Palette, String> {
    let mut file = Bytes(bytes.get(8..).ok_or(SHORT)?);
    let count = file.long()?;
    let mut out = Palette::default();
    let mut groups = 0;
    for _ in 0..count {
        let kind = file.short()?;
        let length = file.long()? as usize;
        let mut body = Bytes(file.take(length)?);
        match kind {
            0xC001 => {
                let length = usize::from(body.short()?);
                let name = body.text(length)?;
                let name = name.trim_end_matches('\0').trim();
                groups += 1;
                // The name of all of it only if there is one group.
                out.name = (groups == 1 && !name.is_empty()).then(|| name.to_owned());
            }
            0x0001 => {
                let length = usize::from(body.short()?);
                let name = body.text(length)?;
                let model = body.take(4)?;
                let rgb = match model {
                    b"RGB " => [body.float()?, body.float()?, body.float()?].map(byte),
                    b"CMYK" => cmyk([body.float()?, body.float()?, body.float()?, body.float()?]),
                    b"LAB " | b"Lab " => lab([body.float()? * 100.0, body.float()?, body.float()?]),
                    b"Gray" | b"GRAY" => [byte(body.float()?); 3],
                    _ => continue,
                };
                out.cells.push(Some((rgb, named(rgb, &name))));
                if out.cells.len() >= MOST {
                    break;
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

fn photoshop(bytes: &[u8]) -> Result<Palette, String> {
    let mut file = Bytes(bytes);
    let mut cells = Vec::new();
    // The second part, when it is there, is the first one with names.
    while !file.0.is_empty() {
        let version = file.short()?;
        if !matches!(version, 1 | 2) {
            if cells.is_empty() {
                return Err("that is no swatch file of Photoshop".to_owned());
            }
            break;
        }
        let count = file.short()?;
        let mut part = Vec::new();
        for _ in 0..count {
            let space = file.short()?;
            let values = [file.short()?, file.short()?, file.short()?, file.short()?];
            let full = values.map(|value| f32::from(value) / 65_535.0);
            let of = |value: u16, whole: f32| f32::from(value as i16) / whole;
            let rgb = match space {
                0 => Some([full[0], full[1], full[2]].map(byte)),
                1 => Some(hsb([full[0], full[1], full[2]])),
                2 => Some(cmyk(full.map(|paper| 1.0 - paper))),
                7 => Some(lab([
                    of(values[0], 100.0),
                    of(values[1], 100.0),
                    of(values[2], 100.0),
                ])),
                8 => Some([byte(of(values[0], 10_000.0)); 3]),
                9 => Some(cmyk(values.map(|ink| of(ink, 10_000.0)))),
                // A color of a printed book, which only its maker knows.
                _ => None,
            };
            let name = if version == 2 {
                let length = file.long()? as usize;
                file.text(length)?
            } else {
                String::new()
            };
            if let Some(rgb) = rgb {
                part.push(Some((rgb, named(rgb, &name))));
            }
        }
        cells = part;
        if version == 2 {
            break;
        }
    }
    Ok(Palette { name: None, cells })
}

fn aseprite(bytes: &[u8]) -> Result<Palette, String> {
    let ase = crate::ase::read(bytes)?;
    let clear = (ase.mode == crate::ase::Mode::Indexed).then_some(usize::from(ase.clear));
    let mut cells: Vec<Cell> = ase
        .palette
        .into_iter()
        .enumerate()
        .map(|(at, swatch)| {
            let [r, g, b, alpha] = swatch.rgba;
            (alpha > 0 && Some(at) != clear).then_some(([r, g, b], swatch.name))
        })
        .collect();
    cells.truncate(used(&cells));
    Ok(Palette { name: None, cells })
}

fn png(bytes: &[u8]) -> Result<Palette, String> {
    let mut file = Bytes(&bytes[8..]);
    let mut cells: Vec<Cell> = Vec::new();
    loop {
        let length = file.long()? as usize;
        let kind = file.take(4)?;
        let body = file.take(length)?;
        file.take(4)?;
        match kind {
            // Only color type 3 draws with its palette.
            b"IHDR" if body.get(9) != Some(&3) => return Err(NO_PALETTE.to_owned()),
            b"PLTE" => cells = plain(body.as_chunks::<3>().0.iter().copied()),
            b"tRNS" => {
                for (cell, alpha) in cells.iter_mut().zip(body) {
                    if *alpha == 0 {
                        *cell = None;
                    }
                }
            }
            b"IDAT" | b"IEND" => break,
            _ => {}
        }
    }
    cells.truncate(used(&cells));
    Ok(Palette { name: None, cells })
}

/// The colors of the first picture of a GIF: its own, else the shared
/// ones, without the place that is clear.
fn gif(bytes: &[u8]) -> Result<Palette, String> {
    let mut file = Bytes(bytes);
    let head = file.take(13)?;
    // How many colors the table after such flags has.
    let table = |file: &mut Bytes<'_>, flags: u8| -> Result<Option<Vec<Cell>>, String> {
        if flags & 0x80 == 0 {
            return Ok(None);
        }
        let colors = file.take(3 << ((flags & 7) + 1))?;
        Ok(Some(plain(colors.as_chunks::<3>().0.iter().copied())))
    };
    let shared = table(&mut file, head[10])?;
    let mut clear = None;
    let own = loop {
        match file.take(1)?[0] {
            // An extension: its kind, then parts that each say their length.
            0x21 => {
                let kind = file.take(1)?[0];
                loop {
                    let length = usize::from(file.take(1)?[0]);
                    let part = file.take(length)?;
                    if length == 0 {
                        break;
                    }
                    if kind == 0xF9 && length >= 4 {
                        clear = (part[0] & 1 == 1).then_some(usize::from(part[3]));
                    }
                }
            }
            0x2C => {
                let picture = file.take(9)?;
                break table(&mut file, picture[8])?;
            }
            _ => break None,
        }
    };
    let mut cells = own.or(shared).ok_or(NO_PALETTE)?;
    if let Some(cell) = clear.and_then(|clear| cells.get_mut(clear)) {
        *cell = None;
    }
    // A table has 2, 4, 8 and so on places, the last ones often unused.
    unfilled(&mut cells);
    cells.truncate(used(&cells));
    Ok(Palette { name: None, cells })
}

/// 0 to 1 as a byte.
fn byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn cmyk([c, m, y, k]: [f32; 4]) -> [u8; 3] {
    [c, m, y].map(|ink| byte((1.0 - ink.clamp(0.0, 1.0)) * (1.0 - k.clamp(0.0, 1.0))))
}

/// Hue, saturation and brightness of 0 to 1.
fn hsb([hue, saturation, bright]: [f32; 3]) -> [u8; 3] {
    [5.0, 3.0, 1.0].map(|part| {
        let at = (part + hue * 6.0) % 6.0;
        let far = at.min(4.0 - at).clamp(0.0, 1.0);
        byte(bright * (1.0 - saturation * far))
    })
}

/// Lab under daylight of 5000 K, as these files have it.
fn lab([light, a, b]: [f32; 3]) -> [u8; 3] {
    let y = (light + 16.0) / 116.0;
    let [x, y, z] = [y + a / 500.0, y, y - b / 200.0].map(|at| {
        if at > 6.0 / 29.0 {
            at * at * at
        } else {
            (at - 4.0 / 29.0) * (108.0 / 841.0)
        }
    });
    let [x, z] = [x * 0.964_22, z * 0.825_21];
    // To sRGB, seen under 6500 K.
    let linear = [
        3.133_856 * x - 1.616_867 * y - 0.490_615 * z,
        -0.978_768 * x + 1.916_142 * y + 0.033_454 * z,
        0.071_945 * x - 0.228_991 * y + 1.405_243 * z,
    ];
    linear.map(|value| {
        byte(if value <= 0.003_130_8 {
            12.92 * value
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        })
    })
}

#[cfg(test)]
mod tests;
