//! PNGTube Remix v1.4.7 reads one Godot 4 FileAccess.store_var record.
//! See <https://github.com/MudkipWorld/PNGTuber-Remix/blob/v1.4.7/Main/Scripts/SaveAndLoad.gd>.
//! Emit plain values only, including for hotkeys. No serialized objects,
//! resources, script references, external files, or input device settings.

use super::{State, png, switches, title, validate};
use Field::{Bool, Bytes, Color, Dict, Float, Int, List, Nil, Text, Vector};

/// Encode a self-contained PNGTube Remix 1.4.7 `.pngRemix` model.
/// Supply untrimmed, aligned, straight-alpha RGBA8 canvases in idle,
/// talk, blink, talk-blink order.
///
/// # Errors
/// An invalid canvas, mismatched image, PNG error or oversized project.
pub fn remix(name: &str, size: [u32; 2], images: [&[u8]; 4]) -> Result<Vec<u8>, String> {
    validate(size, &images)?;
    let name = title(name);
    // A shared initial scale fits the player's 1280 x 720 scene, leaving
    // headroom. The full resolution artwork remains in the image manager.
    let scale = (1152.0 / size[0] as f32)
        .min(648.0 / size[1] as f32)
        .min(1.0);
    let labels = State::ALL.map(|state| {
        let label = state.filename().trim_end_matches(".png");
        format!("{name} - {label}")
    });
    let mut writer = File(vec![0; 4]); // length follows after streaming the PNGs
    writer.header(DICTIONARY, 6);
    writer.field("version", Text("1.4.7"));
    writer.write(Text("settings_dict"));
    settings(&mut writer, scale * size[1] as f32);
    writer.field(
        "input_array",
        List(&[Dict(&[("state_name", Text(&name)), ("hot_key", Nil)])]),
    );
    writer.field("throwable", Dict(&[]));

    // One model state, four reactive sprites. The two visibility tests
    // are independent, so exactly one sprite shows in Preview mode.
    writer.write(Text("sprites_array"));
    writer.header(ARRAY, State::ALL.len());
    for (i, state) in State::ALL.into_iter().enumerate() {
        let (speaking, blinking) = switches(state);
        sprite(&mut writer, i as i32, &labels[i], scale, speaking, blinking);
    }
    writer.write(Text("image_manager_data"));
    writer.header(ARRAY, images.len());
    for (i, image) in images.into_iter().enumerate() {
        let data = png(size, image)?;
        // ImageData.set_data loads runtime_texture directly from the
        // PNG buffer. Preserve straight RGB, including translucent edges.
        writer.write(Dict(&[
            ("id", Int(2001 + i as i32)),
            ("image_name", Text(&labels[i])),
            ("runtime_texture", Bytes(&data)),
            ("image_data", List(&[])),
            ("anim_texture", Nil),
            ("img_animated", Bool(false)),
            ("is_apng", Bool(false)),
            ("sprite_sheet", Bool(false)),
            ("trimmed", Bool(false)),
            ("offset", Vector([0., 0.])),
        ]));
    }
    writer.finish()
}

fn sprite(writer: &mut File, id: i32, name: &str, scale: f32, speaking: bool, blinking: bool) {
    let state = [
        ("position", Vector([0., 0.])),
        ("offset", Vector([0., 0.])),
        ("scale", Vector([scale, scale])),
        ("z_index", Int(0)),
        ("visible", Bool(true)),
        ("folder", Bool(false)),
        ("hframes", Int(1)),
        ("vframes", Int(1)),
        ("ignore_bounce", Bool(false)),
        ("shared_movement", Bool(true)),
        ("should_talk", Bool(true)),
        ("open_mouth", Bool(speaking)),
        ("should_blink", Bool(true)),
        ("open_eyes", Bool(!blinking)),
    ];
    writer.write(Dict(&[
        ("sprite_type", Text("Sprite2D")),
        ("sprite_id", Int(1001 + id)),
        ("sprite_name", Text(name)),
        ("parent_id", Int(0)),
        ("image_id", Int(2001 + id)),
        ("normal_id", Int(0)),
        ("states", List(&[Dict(&state)])),
        ("is_asset", Bool(false)),
        ("saved_event", Nil),
        ("was_active_before", Bool(true)),
        ("should_disappear", Bool(false)),
        ("saved_disappear", List(&[])),
        ("show_only", Bool(false)),
        ("hold_to_show", Bool(false)),
        ("is_collapsed", Bool(false)),
        ("updated_follow_movement", Bool(true)),
        ("rest_mode", Int(0)),
    ]));
}

fn settings(writer: &mut File, height: f32) {
    // v² / (2g) gives a rise of about 1.2% of the displayed height.
    // Match both gravities so ending a syllable mid-hop stays smooth.
    let rise = height * 0.012;
    let motion = [
        ("bounce_energy", Float(12.0 * rise)),
        ("bounce_gravity", Float(72.0 * rise)),
    ];
    let animation = [
        ("mouth_closed", Int(0)),
        ("mouth_open", Int(3)),
        ("current_mc_anim", Text("Idle")),
        ("current_mo_anim", Text("One Bounce")),
        ("bounce_state", Bool(false)),
        ("should_squish", Bool(false)),
        ("squish_amount", Float(1.0)),
        ("state_param_mc", Dict(&motion)),
        ("state_param_mo", Dict(&motion)),
        (
            "model_effects",
            Dict(&[("color_blindness_effect", Int(0)), ("effect_type", Int(0))]),
        ),
    ];
    writer.write(Dict(&[
        ("states", List(&[Dict(&animation)])),
        ("light_states", List(&[Dict(&[])])),
        ("saved_inputs", List(&[Nil])),
        ("cycles", List(&[])),
        ("is_transparent", Bool(true)),
        ("bg_color", Color([0.; 4])),
        ("blink_speed", Float(0.8)),
        ("blink_chance", Int(6)),
        ("anti_alias", Bool(true)),
        ("darken", Bool(false)),
        ("trimmed", Bool(false)),
        ("zoom", Vector([1., 1.])),
        ("pan", Vector([0., 0.])),
    ]));
}

// Godot 4.7 core/variant/variant.h and core/io/marshalls.cpp. Untyped
// arrays and dictionaries have no type qualifiers on the header word.
// Sizes are bounded by the fixed schema and the validated PNG canvases.
const DICTIONARY: u32 = 27;
const ARRAY: u32 = 28;

#[derive(Clone, Copy)]
enum Field<'a> {
    Nil,
    Bool(bool),
    Int(i32),
    Float(f32),
    Text(&'a str),
    Vector([f32; 2]),
    Color([f32; 4]),
    Dict(&'a [(&'a str, Field<'a>)]),
    List(&'a [Field<'a>]),
    Bytes(&'a [u8]),
}

struct File(Vec<u8>);

impl File {
    fn word(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    fn header(&mut self, tag: u32, count: usize) {
        self.word(tag);
        self.word(count as u32);
    }

    fn payload(&mut self, tag: u32, bytes: &[u8]) {
        self.header(tag, bytes.len());
        self.0.extend_from_slice(bytes);
        self.0.resize(self.0.len().next_multiple_of(4), 0);
    }

    fn field(&mut self, key: &str, value: Field<'_>) {
        self.write(Text(key));
        self.write(value);
    }

    fn write(&mut self, value: Field<'_>) {
        match value {
            Nil => self.word(0),
            Bool(flag) => {
                self.word(1);
                self.word(u32::from(flag));
            }
            Int(n) => {
                self.word(2);
                self.word(n as u32);
            }
            Float(x) => {
                self.word(3);
                self.word(x.to_bits());
            }
            Text(s) => self.payload(4, s.as_bytes()),
            Vector(xy) => {
                self.word(5);
                for x in xy {
                    self.word(x.to_bits());
                }
            }
            Color(rgba) => {
                self.word(20);
                for x in rgba {
                    self.word(x.to_bits());
                }
            }
            Dict(fields) => {
                self.header(DICTIONARY, fields.len());
                for &(key, item) in fields {
                    self.field(key, item);
                }
            }
            List(list) => {
                self.header(ARRAY, list.len());
                for &item in list {
                    self.write(item);
                }
            }
            Bytes(data) => self.payload(29, data),
        }
    }

    fn finish(mut self) -> Result<Vec<u8>, String> {
        let len = i32::try_from(self.0.len() - 4).map_err(|_| tr!("avatar-pngtuber-save"))?;
        self.0[..4].copy_from_slice(&len.to_le_bytes());
        Ok(self.0)
    }
}
