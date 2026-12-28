//! Reopen the data independently of the serializer's field definitions.

use super::{plus, remix};
use serde_json::{Value, json};

const PIXELS: [[u8; 8]; 4] = [
    [223, 109, 84, 128, 0, 0, 0, 0],
    [170, 13, 65, 72, 115, 220, 190, 255],
    [200, 75, 27, 48, 33, 44, 55, 0],
    [255, 255, 255, 255, 19, 113, 207, 183],
];

fn frames() -> [&'static [u8]; 4] {
    std::array::from_fn(|i| PIXELS[i].as_slice())
}

#[test]
fn plus_uses_the_two_independent_switches_and_embeds_the_drawings() {
    let bytes = plus(r"C:\private\凛", [2, 1], frames()).unwrap();
    let sprites: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(sprites.as_object().unwrap().len(), 5);
    let grip = &sprites["0"];
    assert_eq!(grip["identification"], 1000);
    assert!(grip["parentId"].is_null());
    assert_eq!(grip["showTalk"], 0);
    assert_eq!(grip["showBlink"], 0);
    assert_eq!(grip["pos"], "Vector2(0, 0)");
    let empty = sue_io::encode_png_rgba(1, 1, &[0; 4]).unwrap();
    assert_eq!(grip["imageData"], sue_io::publish::base64(&empty));
    for (i, (talk, blink)) in [(1, 1), (2, 1), (1, 2), (2, 2)].into_iter().enumerate() {
        let item = &sprites[(i + 1).to_string()];
        assert_eq!(item["showTalk"], talk);
        assert_eq!(item["showBlink"], blink);
        assert_eq!(item["pos"], "Vector2(0, 0)");
        assert_eq!(item["offset"], item["pos"]);
        assert_eq!(item["parentId"], grip["identification"]);
        assert_eq!(item["identification"], i + 1001);
        assert!(
            item["path"]
                .as_str()
                .unwrap()
                .starts_with("res://sue-embedded/凛")
        );
        let png = sue_io::encode_png_rgba(2, 1, &PIXELS[i]).unwrap();
        assert_eq!(item["imageData"], sue_io::publish::base64(&png));
    }
}

struct Reader<'a> {
    rest: &'a [u8],
    images: Vec<&'a [u8]>,
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> &'a [u8] {
        let (bytes, rest) = self.rest.split_at(length);
        self.rest = rest;
        bytes
    }

    fn word(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }

    fn data(&mut self) -> &'a [u8] {
        let size = self.word() as usize;
        let body = self.take(size);
        assert!(self.take((4 - size % 4) % 4).iter().all(|&b| b == 0));
        body
    }

    fn value(&mut self) -> Value {
        match self.word() {
            0 => Value::Null,
            1 => Value::Bool(self.word() != 0),
            2 => Value::from(self.word() as i32),
            3 => Value::from(f32::from_bits(self.word())),
            4 => Value::from(std::str::from_utf8(self.data()).unwrap()),
            tag @ (5 | 20) => {
                let n = if tag == 5 { 2 } else { 4 };
                Value::Array(
                    (0..n)
                        .map(|_| Value::from(f32::from_bits(self.word())))
                        .collect(),
                )
            }
            27 => {
                let mut map = serde_json::Map::new();
                for _ in 0..self.word() {
                    let key = self.value().as_str().unwrap().to_owned();
                    assert!(map.insert(key, self.value()).is_none());
                }
                Value::Object(map)
            }
            28 => Value::Array((0..self.word()).map(|_| self.value()).collect()),
            29 => {
                let data = self.data();
                self.images.push(data);
                Value::from(self.images.len() - 1)
            }
            other => panic!("unexpected Godot variant {other}"),
        }
    }
}

#[test]
fn remix_has_one_reactive_state_with_four_aligned_full_color_textures() {
    let bytes = remix("/private/凛", [2, 1], frames()).unwrap();
    let mut reader = Reader {
        rest: &bytes,
        images: vec![],
    };
    assert_eq!(reader.word() as usize, bytes.len() - 4);
    let file = reader.value();
    assert!(reader.rest.is_empty());
    assert_eq!(file["version"], "1.4.7");
    assert_eq!(file["input_array"][0]["state_name"], "凛");
    assert_eq!(file["settings_dict"]["is_transparent"], true);
    let animation = &file["settings_dict"]["states"][0];
    assert_eq!(animation["current_mo_anim"], "One Bounce");
    assert_eq!(animation["mouth_open"], 3);
    assert_eq!(animation["mouth_closed"], 0);
    assert_eq!(file["sprites_array"].as_array().unwrap().len(), 4);
    assert_eq!(reader.images.len(), 4);
    for (i, pixels) in PIXELS.iter().enumerate() {
        let sprite = &file["sprites_array"][i];
        let texture = &file["image_manager_data"][i];
        assert_eq!(sprite["image_id"], texture["id"]);
        assert_eq!(sprite["states"].as_array().unwrap().len(), 1);
        let state = &sprite["states"][0];
        assert_eq!(state["should_blink"], true);
        assert_eq!(state["should_talk"], true);
        assert_eq!(state["open_eyes"], i < 2);
        assert_eq!(state["open_mouth"], i % 2 == 1);
        assert_eq!(state["offset"], json!([0., 0.]));
        assert_eq!(state["position"], state["offset"]);
        assert_eq!(state["scale"], json!([1., 1.]));
        let blob = texture["runtime_texture"].as_u64().unwrap() as usize;
        let tile = sue_io::decode_png(reader.images[blob]).unwrap().tile;
        assert_eq!(tile.bytes().unwrap(), pixels);
    }
}

#[test]
fn both_players_reject_incomplete_or_impossible_canvases() {
    for encode in [plus, remix] {
        assert!(encode("", [0, 0], [&[]; 4]).is_err());
        assert!(encode("", [u32::MAX, u32::MAX], frames()).is_err());
        let mut images = frames();
        images[3] = &[];
        assert!(encode("", [2, 1], images).is_err());
    }
}
