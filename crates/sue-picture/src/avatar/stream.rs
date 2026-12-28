//! A portable browser source. Only the runtime itself is executable.
//! Artwork and parameters live in a separate inert JSON block. The optional
//! VTube Studio connection uses its loopback API after a user click.
//! Driving one loaded animation folder requires a separate selection and click.

use std::collections::HashSet;
use std::io::{self, Write};

use sha2::{Digest, Sha256};
use sue_io::publish::base64;

use super::model::{Part, Puppet};

#[cfg(test)]
mod tests;

const MAX_BYTES: usize = 96 * 1024 * 1024;
const MAX_PIXELS: u64 = 64 * 1024 * 1024;
const PAGE: &str = include_str!("stream/page.html");
const CODE: &str = concat!(
    "(() => {\n'use strict';\n",
    include_str!("stream/model.js"),
    "\n",
    include_str!("stream/webgl.js"),
    "\n",
    include_str!("stream/canvas.js"),
    "\n",
    include_str!("stream/motion.js"),
    "\n",
    include_str!("stream/voice.js"),
    "\n",
    include_str!("stream/tracking.js"),
    "\n",
    include_str!("stream/item.js"),
    "\n",
    include_str!("stream/controls.js"),
    "\n@@TAKE@@\n",
    "\n@@VMC@@\n",
    include_str!("stream/player.js"),
    "\n})();"
);

/// Export a self-contained HTML file for a local browser source. The
/// exported page opens with transparent surroundings and no visible UI.
/// Click the canvas or press H to show the controls.
///
/// # Errors
/// Rejects malformed mesh or binding data, invalid PNG headers, and
/// artwork that exceeds the browser export budget.
pub fn encode(puppet: &Puppet) -> Result<Vec<u8>, String> {
    encode_with_expressions(puppet, &[])
}

/// As [`encode`], with the artist's own expressions available beside
/// the built-in faces. Poses follow the exported parameter order.
///
/// # Errors
/// In addition to [`encode`] errors, rejects invalid expression names
/// and more than [`super::MAX_EXPRESSIONS`] expressions.
pub fn encode_with_expressions(
    puppet: &Puppet,
    expressions: &[(String, super::Pose)],
) -> Result<Vec<u8>, String> {
    encode_with_take(puppet, expressions, &super::Take::default())
}

/// As [`encode_with_expressions`], with a looping performance sampled at
/// numbered frames. An empty take adds no playback controls. Use #take=1
/// in a browser source to play a nonempty take on opening the page.
///
/// # Errors
/// Returns the same errors as [`encode_with_expressions`].
pub fn encode_with_take(
    puppet: &Puppet,
    expressions: &[(String, super::Pose)],
    take: &super::Take,
) -> Result<Vec<u8>, String> {
    hosted(puppet, expressions, take, false)
}

pub(super) fn hosted(
    puppet: &Puppet,
    expressions: &[(String, super::Pose)],
    take: &super::Take,
    vmc: bool,
) -> Result<Vec<u8>, String> {
    validate(puppet)?;
    let mut names = HashSet::new();
    if expressions.len() > super::MAX_EXPRESSIONS
        || expressions.iter().any(|(name, _)| {
            name.trim().is_empty() || name.chars().count() > 80 || !names.insert(name)
        })
    {
        return Err(tr!("avatar-stream-expressions"));
    }
    build(puppet, expressions, take, vmc).map_err(|_| tr!("avatar-stream-limit"))
}

fn validate(puppet: &Puppet) -> Result<(), String> {
    let invalid = || tr!("avatar-stream-invalid");
    if puppet.parts.is_empty() || puppet.size.contains(&0) {
        return Err(invalid());
    }
    let mut ids = HashSet::new();
    for p in &puppet.parameters {
        if p.id.is_empty()
            || !ids.insert(&p.id)
            || p.axis.iter().any(|v| !v.is_finite())
            || p.axis.windows(2).any(|w| w[0] >= w[1])
            || !p.axis.contains(&p.default)
        {
            return Err(invalid());
        }
    }
    let mut pixels = MAX_PIXELS;
    for (index, part) in puppet.parts.iter().enumerate() {
        let area = png_area(&part.png).ok_or_else(invalid)?;
        pixels = pixels
            .checked_sub(area)
            .ok_or_else(|| tr!("avatar-stream-limit"))?;
        let count = part.vertices.len();
        if !(3..=65536).contains(&count)
            || part.uvs.len() != count
            || part.triangles.is_empty()
            || part
                .triangles
                .iter()
                .flatten()
                .any(|&i| usize::from(i) >= count)
            || part.vertices.iter().flatten().any(|v| !v.is_finite())
            || part.uvs.iter().flatten().any(|v| !(0.0..=1.0).contains(v))
            || !(0.0..=1.0).contains(&part.opacity)
            || part
                .clip_to
                .is_some_and(|base| base >= index || puppet.parts[base].clip_to.is_some())
        {
            return Err(invalid());
        }
        let mut bound = HashSet::new();
        for binding in &part.bindings {
            let parameter = puppet
                .parameters
                .get(binding.parameter)
                .ok_or_else(invalid)?;
            if !bound.insert(binding.parameter) || binding.forms.len() != parameter.axis.len() {
                return Err(invalid());
            }
            for form in &binding.forms {
                if !(0.0..=1.0).contains(&form.opacity)
                    || (!form.deltas.is_empty() && form.deltas.len() != count)
                    || form.deltas.iter().flatten().any(|v| !v.is_finite())
                {
                    return Err(invalid());
                }
            }
        }
    }
    Ok(())
}

// These are the picture engine's RGBA8 exports. Avoid decoding a second
// copy of all of the textures just to account for the browser's load.
fn png_area(bytes: &[u8]) -> Option<u64> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || bytes.get(24..26)? != [8, 6]
        || !bytes.ends_with(b"\0\0\0\0IEND\xaeB\x60\x82")
    {
        return None;
    }
    let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
    (width > 0 && height > 0).then_some(u64::from(width) * u64::from(height))
}

fn build(
    puppet: &Puppet,
    expressions: &[(String, super::Pose)],
    take: &super::Take,
    vmc: bool,
) -> io::Result<Vec<u8>> {
    let (controls, playback) = if take.is_empty() {
        ("", "")
    } else {
        (
            include_str!("stream/take.html"),
            include_str!("stream/take.js"),
        )
    };
    // HTML parsing normalizes CRLF, including on Windows checkouts.
    let (bridge, panel, source) = if vmc {
        (
            include_str!("stream/vmc.js"),
            include_str!("stream/vmc.html"),
            " 'self'",
        )
    } else {
        ("const localInput = null;", "", "")
    };
    let code = CODE
        .replace("@@TAKE@@", playback)
        .replace("@@VMC@@", bridge)
        .replace("\r\n", "\n");
    let hash = base64(&Sha256::digest(code.as_bytes()));
    let (head, rest) = PAGE.split_once("@@PUPPET@@").expect("puppet slot");
    let (middle, tail) = rest.split_once("@@PLAYER@@").expect("runtime slot");
    let mut page = Page(Vec::new());
    page.write_all(
        head.replace("@@HASH@@", &hash)
            .replace("@@TAKE@@", controls)
            .replace("@@VMC@@", panel)
            .replace("@@SOURCE@@", source)
            .as_bytes(),
    )?;
    page.write_all(br#"{"name":"#)?;
    page.text(&puppet.name)?;
    write!(
        page,
        r#","size":[{},{}],"parameters":["#,
        puppet.size[0], puppet.size[1]
    )?;
    for (index, p) in puppet.parameters.iter().enumerate() {
        page.comma(index)?;
        page.write_all(br#"{"id":"#)?;
        page.text(&p.id)?;
        page.write_all(br#","name":"#)?;
        page.text(&p.name)?;
        page.write_all(br#","axis":"#)?;
        serde_json::to_writer(&mut page, &p.axis)?;
        write!(page, r#","default":{}}}"#, p.default)?;
    }
    page.write_all(br#"],"expressions":["#)?;
    for (index, (name, pose)) in expressions.iter().enumerate() {
        page.comma(index)?;
        page.write_all(br#"{"name":"#)?;
        page.text(name)?;
        page.write_all(br#","values":"#)?;
        page.pose(puppet, pose)?;
        page.write_all(b"}")?;
    }
    page.write_all(b"]")?;
    if !take.is_empty() {
        write!(page, r#","take":{{"fps":{},"frames":["#, take.fps())?;
        for frame in 1..=take.frames() {
            if frame > 1 {
                page.write_all(b",")?;
            }
            page.pose(puppet, &take.sample(f64::from(frame)))?;
        }
        page.write_all(b"]}")?;
    }
    page.write_all(br#","parts":["#)?;
    for (index, part) in puppet.parts.iter().enumerate() {
        page.comma(index)?;
        page.part(part)?;
    }
    page.write_all(b"]}")?;
    page.write_all(middle.as_bytes())?;
    page.write_all(code.as_bytes())?;
    page.write_all(tail.as_bytes())?;
    Ok(page.0)
}

// Stream directly into the output. A whole JSON value with arrays of
// individual numbers and copies of the PNGs can dwarf a large puppet.
struct Page(Vec<u8>);

impl Write for Page {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_BYTES - self.0.len() {
            return Err(io::Error::other("avatar size"));
        }
        let end = self.0.len() + bytes.len();
        if end > self.0.capacity() {
            let capacity = (self.0.capacity() * 2).clamp(end, MAX_BYTES);
            self.0
                .try_reserve_exact(capacity - self.0.len())
                .map_err(io::Error::other)?;
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// A script of type application/json is still parsed as raw text. Escape
// every '<' as serde writes it, even inside a very long artist name.
struct ScriptText<'a>(&'a mut Page);

impl Write for ScriptText<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        for (i, part) in bytes.split(|b| *b == b'<').enumerate() {
            if i > 0 {
                self.0.write_all(br"\u003c")?;
            }
            self.0.write_all(part)?;
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl Page {
    fn comma(&mut self, index: usize) -> io::Result<()> {
        if index != 0 {
            self.write_all(b",")?;
        }
        Ok(())
    }

    fn text(&mut self, text: &str) -> io::Result<()> {
        serde_json::to_writer(ScriptText(self), text)?;
        Ok(())
    }

    fn pose(&mut self, puppet: &Puppet, pose: &super::Pose) -> io::Result<()> {
        self.write_all(b"[")?;
        for (i, p) in puppet.parameters.iter().enumerate() {
            self.comma(i)?;
            let value = super::Channel::named(&p.id).map_or(p.default, |channel| pose.get(channel));
            write!(self, "{value}")?;
        }
        self.write_all(b"]")
    }

    // Numeric arrays are little endian and ready to become typed arrays.
    // All non-final chunks must contain a multiple of three bytes.
    fn pairs(&mut self, pairs: &[[f32; 2]]) -> io::Result<()> {
        for chunk in pairs.chunks(6144) {
            let bytes: Vec<_> = chunk
                .iter()
                .flatten()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            self.write_all(base64(&bytes).as_bytes())?;
        }
        Ok(())
    }

    fn part(&mut self, part: &Part) -> io::Result<()> {
        write!(self, r#"{{"opacity":{},"clip_to":"#, part.opacity)?;
        serde_json::to_writer(&mut *self, &part.clip_to)?;
        self.write_all(br#","texture":"data:image/png;base64,"#)?;
        for chunk in part.png.chunks(48 * 1024) {
            self.write_all(base64(chunk).as_bytes())?;
        }
        self.write_all(br#"","vertices":""#)?;
        self.pairs(&part.vertices)?;
        self.write_all(br#"","uvs":""#)?;
        self.pairs(&part.uvs)?;
        self.write_all(br#"","triangles":""#)?;
        for chunk in part.triangles.chunks(8192) {
            let bytes: Vec<_> = chunk
                .iter()
                .flatten()
                .flat_map(|v| v.to_le_bytes())
                .collect();
            self.write_all(base64(&bytes).as_bytes())?;
        }
        self.write_all(br#"","bindings":["#)?;
        for (index, binding) in part.bindings.iter().enumerate() {
            self.comma(index)?;
            write!(self, r#"{{"parameter":{},"forms":["#, binding.parameter)?;
            for (j, form) in binding.forms.iter().enumerate() {
                self.comma(j)?;
                write!(self, r#"{{"opacity":{},"deltas":""#, form.opacity)?;
                self.pairs(&form.deltas)?;
                self.write_all(br#""}"#)?;
            }
            self.write_all(b"]}")?;
        }
        self.write_all(b"]}")
    }
}
