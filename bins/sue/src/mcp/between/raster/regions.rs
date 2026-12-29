//! Bound nested requests before allocating guides or polygons. Validate
//! the original JSON numbers before rounding to native f32 coordinates.
use super::{Json, between, input, json, model};

fn point(value: &Json, canvas: [u32; 2], bend: bool) -> Result<[f32; 2], String> {
    let parts = value
        .as_array()
        .filter(|p| p.len() == 2)
        .ok_or("Supply a pair of pixel coordinates.")?;
    let mut result = [0.; 2];
    for (i, coord) in result.iter_mut().enumerate() {
        let n = parts[i]
            .as_f64()
            .ok_or("Use numbers for pixel coordinates.")?;
        if bend {
            let limit = f64::from(between::MAX_OFFSET);
            if !(-limit..=limit).contains(&n) {
                return Err(format!(
                    "Use midpoint offsets from -{limit} to {limit} pixels."
                ));
            }
        } else if !(0.0..=f64::from(canvas[i])).contains(&n) {
            return Err("Keep all guide endpoints and mask vertices on the canvas.".into());
        }
        *coord = n as f32;
    }
    Ok(result)
}

fn mask(value: Option<&Json>, size: [u32; 2]) -> Result<Vec<[f32; 2]>, String> {
    let Some(raw) = value else {
        return Ok(Vec::new());
    };
    raw.as_array()
        .filter(|v| v.is_empty() || (3..=model::MAX_VERTICES).contains(&v.len()))
        .ok_or_else(|| {
            format!(
                "Use [] or a polygon with 3 to {} vertices.",
                model::MAX_VERTICES
            )
        })?
        .iter()
        .map(|v| point(v, size, false))
        .collect()
}

fn region(item: &Json, size: [u32; 2]) -> Result<model::Region, String> {
    input::fields(
        item,
        &[
            "guides",
            "first_mask",
            "last_mask",
            "switch_at",
            "turn_about",
        ],
    )?;
    let guides = item["guides"]
        .as_array()
        .filter(|v| v.len() <= model::MAX_GUIDES)
        .ok_or_else(|| format!("Supply an array of up to {} guides.", model::MAX_GUIDES))?
        .iter()
        .map(|g| {
            input::fields(g, &["from", "to", "offset"])?;
            Ok(model::Guide {
                from: point(&g["from"], size, false)?,
                to: point(&g["to"], size, false)?,
                offset: g
                    .get("offset")
                    .map_or(Ok([0.; 2]), |v| point(v, size, true))?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut region = model::Region {
        guides,
        first_mask: mask(item.get("first_mask"), size)?,
        last_mask: mask(item.get("last_mask"), size)?,
        ..model::Region::default()
    };
    if let Some(raw) = item.get("switch_at") {
        region.switch_at = raw
            .as_f64()
            .filter(|n| (0.0..=1.).contains(n))
            .ok_or("Use switch_at from 0 to 1.")? as f32;
    }
    if let Some(raw) = item.get("turn_about") {
        let pivot = raw
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&i| i < region.guides.len())
            .ok_or("Choose the zero-based index of a guide for turn_about.")?;
        if region
            .guides
            .iter()
            .enumerate()
            .any(|(i, g)| i != pivot && g.offset != [0.; 2])
        {
            return Err("Only the pivot can have a custom offset when fitting a turn.".into());
        }
        region.guides = region
            .turn_about(pivot)
            .ok_or("Use two or more distinct guides with a consistent turn and a smaller bend.")?;
    }
    Ok(region)
}

pub(super) fn decode(raw: &Json, size: [u32; 2]) -> Result<Vec<model::Region>, String> {
    raw.as_array()
        .filter(|v| (1..=model::MAX_REGIONS).contains(&v.len()))
        .ok_or_else(|| format!("Supply 1 to {} regions.", model::MAX_REGIONS))?
        .iter()
        .enumerate()
        .map(|(i, item)| region(item, size).map_err(|error| format!("Region {i}. {error}")))
        .collect()
}

// Keep the request objects separate from sampled positions so callers
// can submit the entire regions array without filtering output fields.
pub(super) fn encode(regions: &[model::Region]) -> Json {
    let entry = |region: &model::Region| {
        let guides = region
            .guides
            .iter()
            .map(|g| json!({"from":g.from,"to":g.to,"offset":g.offset}))
            .collect::<Vec<_>>();
        json!({
            "guides":guides,"first_mask":region.first_mask,
            "last_mask":region.last_mask,"switch_at":region.switch_at
        })
    };
    Json::Array(regions.iter().map(entry).collect())
}

pub(super) fn sample(regions: &[model::Region], weight: f32) -> Json {
    Json::Array(
        regions
            .iter()
            .map(|region| {
                let points = region
                    .guides
                    .iter()
                    .map(|g| g.point(weight))
                    .collect::<Vec<_>>();
                let last = weight > 0. && (weight == 1. || weight >= region.switch_at);
                json!({"source":if last {"last"} else {"first"},"points":points})
            })
            .collect(),
    )
}
