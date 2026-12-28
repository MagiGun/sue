//! Self-contained four-pose files for PNGTuber Plus and PNGTube Remix.
//! Both players select a sprite with independent mouth and eye switches.
//! A model is one costume, not four manually selectable expressions.

use super::State;
use serde_json::json;
use sue_io::publish::base64;

mod project;
pub use project::remix;

#[cfg(test)]
mod tests;

// Stay within the source studio's per-frame limit and keep the PNGs
// sequential. An additional copy of all four encoded images gets costly.
fn validate([width, height]: [u32; 2], images: &[&[u8]; 4]) -> Result<(), String> {
    let pixels = u64::from(width) * u64::from(height);
    if pixels == 0 || pixels > 16 * 1024 * 1024 || width.max(height) > 8192 {
        return Err(tr!("avatar-pngtuber-size"));
    }
    if images
        .iter()
        .any(|image| image.len() != pixels as usize * 4)
    {
        return Err(tr!("avatar-pngtuber-pose"));
    }
    Ok(())
}

fn png([width, height]: [u32; 2], pixels: &[u8]) -> Result<Vec<u8>, String> {
    sue_io::encode_png_rgba(width, height, pixels).map_err(|_| tr!("avatar-pngtuber-png"))
}

// Also used as the label in the players' asset panels. Avoid exposing a
// local path if the document title is a filename supplied by an importer.
fn title(name: &str) -> String {
    let leaf = name.rsplit(['/', '\\', ':']).next().unwrap_or_default();
    let clean: String = leaf
        .chars()
        .filter(|&c| !c.is_control() && !matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        .take(64)
        .collect();
    let label = clean.trim().trim_matches('.').trim();
    if label.is_empty() {
        "Sue".into()
    } else {
        label.to_owned()
    }
}

fn switches(state: State) -> (bool, bool) {
    let speaking = matches!(state, State::Talk | State::TalkBlink);
    let blinking = matches!(state, State::Blink | State::TalkBlink);
    (speaking, blinking)
}

/// Encode a PNGTuber Plus 1.4.5 `.save` avatar. Supply equal, untrimmed
/// straight RGBA8 canvases in idle, talk, blink, talk-blink order.
/// Zoom, microphone, backdrop and bounce strength belong to the player.
///
/// # Errors
/// An invalid canvas, mismatched image or failure to encode a drawing.
pub fn plus(name: &str, size: [u32; 2], images: [&[u8]; 4]) -> Result<Vec<u8>, String> {
    validate(size, &images)?;
    let name = title(name);
    let mut out = vec![b'{'];
    for (index, (state, image)) in State::ALL.into_iter().zip(images).enumerate() {
        let (speaking, blinking) = switches(state);
        if index > 0 {
            out.push(b',');
        }
        out.extend_from_slice(format!("\"{index}\":").as_bytes());
        // Plus displays the last component of 'path' and tries it before
        // reading the embedded PNG. Give it an isolated virtual resource
        // name so an unrelated file on the artist's disk cannot win.
        // See kaiakairos/PNGTuber-Plus main_scenes/main.gd and
        // ui_scenes/selectedSprite/spriteObject.gd (load and talkBlink).
        let metadata = json!({
            "type": "sprite",
            "path": format!("res://sue-embedded/{name} - {}", state.filename()),
            "identification": 1001 + index, "parentId": null,
            "pos": "Vector2(0, 0)", "offset": "Vector2(0, 0)", "zindex": 0,
            "drag": 0, "rotDrag": 0, "rLimitMin": -180, "rLimitMax": 180,
            "xFrq": 0, "yFrq": 0, "xAmp": 0, "yAmp": 0,
            "showTalk": 1 + u8::from(speaking),
            "showBlink": 1 + u8::from(blinking),
            "costumeLayers": "[1, 1, 1, 1, 1, 1, 1, 1, 1, 1]",
            "ignoreBounce": false, "stretchAmount": 0,
            "clipped": false, "toggle": "null", "frames": 1, "animSpeed": 0
        });
        serde_json::to_writer(&mut out, &metadata).map_err(|_| tr!("avatar-pngtuber-save"))?;
        // Append the large, JSON-safe base64 value in multiples of three
        // bytes. Only the last chunk may introduce padding.
        out.pop(); // closing brace of the metadata object
        out.extend_from_slice(br#","imageData":""#);
        for chunk in png(size, image)?.chunks(48 * 1024) {
            out.extend_from_slice(base64(chunk).as_bytes());
        }
        out.extend_from_slice(br#""}"#);
    }
    out.extend_from_slice(b"}\n");
    Ok(out)
}
