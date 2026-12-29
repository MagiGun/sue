//! Use Sue's exact rate pair on the wire. Decimal names are presets only.

use super::{Json, json};
use sue_core::Rate;

#[cfg(test)]
mod timeline;

pub(super) fn schema() -> Json {
    json!({
        "type":"array", "minItems":2, "maxItems":2,
        "items":{"type":"integer", "minimum":1, "maximum":u32::MAX},
        "description":"Exact [numerator, denominator] in frames per second. Use instead of fps, with the same range. For example, [30000,1001] and [2997,100] are distinct."
    })
}

pub(super) fn pair(rate: Rate) -> [u32; 2] {
    [rate.numerator(), rate.denominator()]
}

pub(super) fn read(args: &Json, max: u32) -> Result<Option<Rate>, String> {
    let invalid = || {
        format!(
            "Choose a rate from 1 to {max} fps. Use whole fps, 23.976, 29.97, 59.94 or an exact rate pair."
        )
    };
    let rate = match (args.get("fps"), args.get("rate")) {
        (None, None) => return Ok(None),
        (Some(_), Some(_)) => return Err("Supply either fps or rate.".into()),
        (Some(value), None) => {
            let fps = value.as_f64().ok_or_else(invalid)?;
            if fps.fract() == 0.0 && (1.0..=f64::from(max)).contains(&fps) {
                Rate::new(fps as u32, 1)
            } else {
                [
                    (23.976, Rate::FPS_23_976),
                    (29.97, Rate::FPS_29_97),
                    (59.94, Rate::FPS_59_94),
                ]
                .into_iter()
                .find(|(label, rate)| fps == *label || fps == rate.as_f64())
                .map(|(_, rate)| rate)
                .ok_or_else(invalid)?
            }
        }
        (None, Some(value)) => {
            let Some([n, d]) = value.as_array().map(Vec::as_slice) else {
                return Err("Use rate as [numerator, denominator].".into());
            };
            let part = |value: &Json| {
                value
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
                    .filter(|&v| v > 0)
                    .ok_or("Both rate entries must be positive 32-bit integers.")
            };
            Rate::new(part(n)?, part(d)?)
        }
    };
    let [n, d] = pair(rate);
    if n < d || n > d.saturating_mul(max) {
        return Err(invalid());
    }
    Ok(Some(rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_presets_and_exact_pairs_do_not_substitute_for_each_other() {
        for (fps, rate) in [
            (23.976, Rate::FPS_23_976),
            (29.97, Rate::FPS_29_97),
            (59.94, Rate::FPS_59_94),
            (24.0, Rate::FPS_24),
        ] {
            for args in [
                json!({"fps":fps}),
                json!({"fps":rate.as_f64()}),
                json!({"rate":pair(rate)}),
            ] {
                assert_eq!(read(&args, 120), Ok(Some(rate)));
            }
        }
        assert_eq!(read(&json!({}), 120), Ok(None));
        assert_eq!(
            read(&json!({"rate":[5994,200]}), 120),
            Ok(Some(Rate::new(2997, 100)))
        );
        assert_eq!(
            read(&json!({"rate":[480,2]}), 240),
            Ok(Some(Rate::new(240, 1)))
        );
        for invalid in [
            json!({"fps":null}),
            json!({"fps":29.5}),
            json!({"fps":24,"rate":[24,1]}),
            json!({"rate":null}),
            json!({"rate":"24/1"}),
            json!({"rate":[24]}),
            json!({"rate":[0,1]}),
            json!({"rate":[1,0]}),
            json!({"rate":[1,2]}),
            json!({"rate":[1,-1]}),
            json!({"rate":[24,1,0]}),
            json!({"rate":[24.5,1]}),
            json!({"rate":[4294967296_u64,4294967295_u64]}),
            json!({"rate":[241,2]}),
        ] {
            assert!(read(&invalid, 120).is_err(), "{invalid}");
        }
    }
}
