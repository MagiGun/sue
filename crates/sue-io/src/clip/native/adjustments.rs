//! Native records observed in the local all-features Clip Studio fixture.
//! Sue's interpolation, color math and outline coverage can differ. Keep
//! the original blobs in the layer columns for an unchanged export.

use super::{be_real_at, be32, name_at, top};
use crate::clip::{ClipCorrection, Columns, column};
use crate::sqlite::Value;

const FILTER_LAYER: i64 = 4098;

pub(crate) fn correction(layer_type: i64, columns: &Columns) -> Option<ClipCorrection> {
    if layer_type != FILTER_LAYER {
        return None;
    }
    filter(column(columns, "FilterLayerInfo")?.bytes()?)
}

/// The first two words are the kind and the number of bytes that follow.
/// Check the known layout before using any counts inside the payload.
fn filter(data: &[u8]) -> Option<ClipCorrection> {
    let payload = data.get(8..)?;
    if usize::try_from(be32(data, 4)?).ok()? != payload.len() {
        return None;
    }
    let signed = |at, limit: i32| {
        let value = be32(payload, at)?.cast_signed();
        (-limit..=limit).contains(&value).then_some(value as f32)
    };
    match (be32(data, 0)?, payload.len()) {
        (1, 8) => Some(ClipCorrection::BrightnessContrast {
            brightness: signed(0, 100)?,
            contrast: signed(4, 100)?,
        }),
        (2, 320) => levels(payload),
        (3, 4160) => curves(payload),
        (4, 12) => Some(ClipCorrection::HueSaturationLuminosity {
            hue: signed(0, 180)?,
            saturation: signed(4, 100)?,
            luminosity: signed(8, 100)?,
        }),
        _ => None,
    }
}

fn word(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

/// The first four of 32 fixed slots describe master, red, green and blue.
/// The middle handle is an input mapped to half the output range.
fn levels(data: &[u8]) -> Option<ClipCorrection> {
    let unit = |value: u16| f32::from(value) / 65535.0;
    let mut sets = [[0.0; 5]; 4];
    for (i, set) in sets.iter_mut().enumerate() {
        let start = i * 10;
        let black = word(data, start)?;
        let middle = word(data, start + 2)?;
        let white = word(data, start + 4)?;
        if !(black < middle && middle < white) {
            return None;
        }
        let lower = middle - black;
        let upper = white - middle;
        // Neutral midpoints may round to either adjacent integer.
        let gamma = if lower.abs_diff(upper) <= 1 {
            1.0
        } else {
            -(f32::from(lower) / f32::from(white - black)).log2()
        };
        *set = [
            unit(black),
            unit(white),
            gamma,
            unit(word(data, start + 6)?),
            unit(word(data, start + 8)?),
        ];
    }
    if sets[1..]
        .iter()
        .all(|set| *set == [0.0, 1.0, 1.0, 0.0, 1.0])
    {
        let [black, white, gamma, low, high] = sets[0];
        return Some(ClipCorrection::Levels {
            input: [black * 255.0, white * 255.0],
            gamma,
            output: [low * 255.0, high * 255.0],
        });
    }
    Some(ClipCorrection::ChannelLevels { sets })
}

/// Each of 32 slots holds a count followed by space for 32 (input, output)
/// pairs. Store all the points even when Sue's editor will fit fewer.
fn curves(data: &[u8]) -> Option<ClipCorrection> {
    let mut curves: [Vec<[f32; 2]>; 4] = Default::default();
    for (i, points) in curves.iter_mut().enumerate() {
        let start = i * 130;
        let count = usize::from(word(data, start)?);
        if !(2..=32).contains(&count) {
            return None;
        }
        for index in 0..count {
            let at = start + 2 + index * 4;
            let x = f32::from(word(data, at)?) / 257.0;
            let y = f32::from(word(data, at + 2)?) / 257.0;
            if points.last().is_some_and(|prev| prev[0] >= x) {
                return None;
            }
            points.push([x, y]);
        }
    }
    Some(ClipCorrection::ToneCurve { curves })
}

/// Only the observed version 2 layout with EffectEdge as its first
/// section. Bound name decoding to the section itself.
pub(crate) fn border(columns: &Columns) -> Option<(f32, [u8; 4])> {
    if column(columns, "LayerEffectAttached").and_then(Value::int) != Some(1) {
        return None;
    }
    let data = column(columns, "LayerEffectInfo")?.bytes()?;
    if usize::try_from(be32(data, 0)?).ok()? != data.len()
        || be32(data, 4)? != 2
        || name_at(data.get(..32)?, 8)?.0 != "EffectEdge"
        || be32(data, 32)? != 1
    {
        return None;
    }
    let width = be_real_at(data, 36)? as f32;
    if !(width > 0.0 && width <= 200.0) {
        return None;
    }
    let rgb = [
        top(be32(data, 44)?),
        top(be32(data, 48)?),
        top(be32(data, 52)?),
    ];
    Some((width, [rgb[0], rgb[1], rgb[2], 255]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{ClipBitmap, ClipContent, ClipDocument, ClipLayer, parts, read, write};

    fn record(kind: u32, payload: &[u8]) -> Vec<u8> {
        let mut bytes = kind.to_be_bytes().to_vec();
        bytes.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        bytes.extend_from_slice(payload);
        bytes
    }

    fn numbers(kind: u32, values: &[i32]) -> Vec<u8> {
        record(
            kind,
            &values
                .iter()
                .flat_map(|n| n.to_be_bytes())
                .collect::<Vec<_>>(),
        )
    }

    fn edge(width: f64, enabled: u32) -> Columns {
        let mut bytes: Vec<_> = [56_u32, 2, 10]
            .into_iter()
            .flat_map(u32::to_be_bytes)
            .collect();
        bytes.extend("EffectEdge".encode_utf16().flat_map(u16::to_be_bytes));
        bytes.extend(enabled.to_be_bytes());
        bytes.extend(width.to_be_bytes());
        bytes.extend(
            [0x1414_1414_u32, 0x4242_4242, 0xcaca_caca]
                .into_iter()
                .flat_map(u32::to_be_bytes),
        );
        vec![
            ("LayerEffectAttached".into(), Value::Integer(1)),
            ("LayerEffectInfo".into(), Value::Blob(bytes)),
        ]
    }

    #[test]
    fn signed_adjustments_and_outlines_survive_a_file_round_trip() {
        let mut doc = ClipDocument::new(16, 16, 72.0);
        let raw = numbers(4, &[-137, 65, -19]);
        let mut hue = ClipLayer::raster("Hue", 0, 0, ClipBitmap::color(16, 16, &[]));
        hue.layer_type = FILTER_LAYER;
        hue.columns
            .push(("FilterLayerInfo".into(), Value::Blob(raw.clone())));
        let mut ink = ClipLayer::raster("Ink", 0, 0, ClipBitmap::color(16, 16, &[]));
        ink.columns = edge(2.5, 1);
        ink.lock = 17;
        doc.root.children = vec![ink, hue];
        for _ in 0..2 {
            doc = read(&write(&doc).unwrap()).unwrap();
            let layers = doc.layers();
            assert_eq!(layers[0].lock, 17);
            assert_eq!(
                layers[0].effects.as_ref().unwrap().border,
                Some((2.5, [20, 66, 202, 255]))
            );
            assert_eq!(
                layers[1].content,
                Some(ClipContent::Correction(
                    ClipCorrection::HueSaturationLuminosity {
                        hue: -137.0,
                        saturation: 65.0,
                        luminosity: -19.0
                    }
                ))
            );
            assert_eq!(
                column(&layers[1].columns, "FilterLayerInfo").and_then(Value::bytes),
                Some(raw.as_slice())
            );
        }
        assert_eq!(
            filter(&numbers(1, &[-47, -36])),
            Some(ClipCorrection::BrightnessContrast {
                brightness: -47.0,
                contrast: -36.0
            })
        );
    }

    #[test]
    fn levels_retain_independent_channels_and_keep_the_older_master_encoding() {
        let mut payload = vec![0_u8; 320];
        let neutral: Vec<_> = [0_u16, 32768, 65535, 0, 65535]
            .into_iter()
            .flat_map(u16::to_be_bytes)
            .collect();
        for channel in payload.as_chunks_mut::<10>().0 {
            channel.copy_from_slice(&neutral);
        }
        let decoded = filter(&record(2, &payload)).unwrap();
        assert_eq!(
            decoded,
            ClipCorrection::Levels {
                input: [0.0, 255.0],
                gamma: 1.0,
                output: [0.0, 255.0]
            }
        );
        payload[12..14].copy_from_slice(&16384_u16.to_be_bytes());
        let decoded = filter(&record(2, &payload)).unwrap();
        let ClipCorrection::ChannelLevels { sets } = &decoded else {
            panic!("separate red levels");
        };
        assert!((sets[1][2] - 2.0).abs() < 0.001);
        assert_eq!(sets[0], sets[2]);
        let content = ClipContent::Correction(decoded);
        let encoded = parts::encode_content(&content);
        assert_eq!(encoded[0], 9);
        assert_eq!(
            parts::decode_content("correction", &encoded).unwrap(),
            content
        );
        assert!(parts::decode_content("correction", &encoded[..encoded.len() - 1]).is_err());
        payload[12..14].fill(0);
        assert!(filter(&record(2, &payload)).is_none());
    }

    #[test]
    fn curve_slots_are_bounded_and_monotone_on_input_only() {
        let mut payload = vec![0_u8; 4160];
        for channel in payload.as_chunks_mut::<130>().0 {
            channel[..10].copy_from_slice(&[0, 2, 0, 0, 255, 255, 255, 255, 0, 0]);
        }
        let Some(ClipCorrection::ToneCurve { curves }) = filter(&record(3, &payload)) else {
            panic!("four curves");
        };
        assert!(
            curves
                .iter()
                .all(|curve| curve == &[[0.0, 255.0], [255.0, 0.0]])
        );
        payload[1] = 33;
        assert!(filter(&record(3, &payload)).is_none());
        payload[1] = 2;
        payload[6..8].fill(0);
        assert!(filter(&record(3, &payload)).is_none());
    }

    #[test]
    fn reject_unknown_truncated_or_disabled_records() {
        let signed = numbers(1, &[30, -19]);
        for n in 0..signed.len() {
            assert!(filter(&signed[..n]).is_none());
        }
        for bytes in [
            numbers(1, &[0, 101]),
            numbers(4, &[-181, 0, 0]),
            numbers(4, &[1, 2]),
            numbers(15, &[1, 2]),
        ] {
            assert!(filter(&bytes).is_none());
        }
        let cols = vec![("FilterLayerInfo".into(), Value::Blob(signed))];
        assert!(correction(1, &cols).is_none());
        assert!(border(&edge(4.0, 0)).is_none());
        for bad in [f64::NAN, f64::INFINITY, -1.0, 0.0, 1e100] {
            assert!(border(&edge(bad, 1)).is_none());
        }
        let mut cols = edge(3.0, 1);
        cols[0].1 = Value::Integer(0);
        assert!(border(&cols).is_none());
        cols[0].1 = Value::Integer(1);
        if let Value::Blob(bytes) = &mut cols[1].1 {
            bytes[8..12].fill(255);
        }
        assert!(border(&cols).is_none());
    }

    /// Optional, read-only check on test_export_all_features.clip. No
    /// third-party files are bundled. Do not allocate full-canvas rasters.
    #[test]
    fn clip_studio_all_features_fixture() {
        let Some(path) = std::env::var_os("SUE_CLIP_FIXTURE") else {
            return;
        };
        let doc = read(&std::fs::read(path).unwrap()).unwrap();
        let all = doc.all_layers();
        let layer = |id| all.iter().copied().find(|layer| layer.id == id).unwrap();
        assert_eq!(all.iter().filter(|layer| layer.lock != 0).count(), 7);
        assert_eq!((layer(5).lock, layer(10).lock, layer(12).lock), (16, 17, 1));
        assert_eq!(
            all.iter()
                .filter(|layer| matches!(layer.content, Some(ClipContent::Correction(_))))
                .count(),
            6
        );
        let adjustment = |id| match layer(id).content.as_ref().unwrap() {
            ClipContent::Correction(filter) => filter,
            _ => panic!("expected correction {id}"),
        };
        assert_eq!(
            adjustment(353),
            &ClipCorrection::BrightnessContrast {
                brightness: -47.0,
                contrast: -36.0
            }
        );
        assert_eq!(
            adjustment(347),
            &ClipCorrection::HueSaturationLuminosity {
                hue: -137.0,
                saturation: 65.0,
                luminosity: -19.0
            }
        );
        assert!(matches!(adjustment(4), ClipCorrection::Levels { .. }));
        assert!(matches!(
            adjustment(355),
            ClipCorrection::ChannelLevels { .. }
        ));
        assert!(
            matches!(adjustment(351), ClipCorrection::ToneCurve { curves } if curves[2].len() == 11)
        );
        assert!(
            matches!(adjustment(349), ClipCorrection::ToneCurve { curves } if curves[0][0] == [0.0, 255.0])
        );
        for (id, expected_width, expected_color) in [
            (331, 2.401, [7, 19, 84, 255]),
            (330, 1.201, [39, 5, 5, 255]),
        ] {
            let (width, color) = layer(id).effects.as_ref().unwrap().border.unwrap();
            assert!((width - expected_width).abs() < 0.001);
            assert_eq!(color, expected_color);
        }
    }
}
