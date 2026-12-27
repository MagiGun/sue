//! Keep native timeline settings with the picture. Only accept an
//! unambiguous, active animation scene. Print guides also use CropFrame.
use crate::anim::{
    self,
    setup::{self, OutputFrame, Settings},
};
use crate::doc::Edit;
use sue_core::{Arena, EntityId, txn::SetProperty};
use sue_io::clip::ClipDocument;
use sue_io::sqlite::Value;

fn field<'a>(doc: &'a ClipDocument, name: &str) -> Option<&'a Value> {
    if doc.canvas_columns.len() > 1024 {
        return None;
    }
    let mut matches = doc
        .canvas_columns
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name));
    let (_, value) = matches.next()?;
    matches.next().is_none().then_some(value)
}

fn output(doc: &ClipDocument) -> Option<OutputFrame> {
    doc.native_scene()?;
    let number = |name| field(doc, name)?.real();
    if number("CropFrameUnitKind")? != 0.
        || number("CropFrameShow")? != 1.
        || number("CropFrameWidth")? != f64::from(doc.width)
        || number("CropFrameHeight")? != f64::from(doc.height)
        || number("CropFrameInnerOffsetBasePosition")? != 4.
        || [
            "CropFrameInnerOffsetX",
            "CropFrameInnerOffsetY",
            "CropFrameCropOffsetX",
            "CropFrameCropOffsetY",
            "CropFrameDitch",
            "CropFrameMergeDitch",
            "SafeFrameShow",
            "CropFrameDesignationType",
        ]
        .iter()
        .any(|key| number(key) != Some(0.))
    {
        return None;
    }
    let inner = |key, max| {
        let v = number(key)?;
        (v.fract() == 0. && (1.0..=f64::from(max)).contains(&v)).then_some(v as u32)
    };
    let w = inner("CropFrameInnerWidth", doc.width)?;
    let h = inner("CropFrameInnerHeight", doc.height)?;
    let dx = doc.width - w;
    let dy = doc.height - h;
    Some(OutputFrame {
        blank: [dy / 2, dy - dy / 2, dx / 2, dx - dx / 2],
        ..OutputFrame::filling([w, h])
    })
}

fn onion(doc: &ClipDocument) -> Option<anim::Onion> {
    doc.native_scene()?;
    let value = |key| match field(doc, key)? {
        Value::Integer(n) => u32::try_from(*n).ok(),
        _ => None,
    };
    if value("OnionSkinSettingRegisted")? != 1 {
        return None;
    }
    let color = |r, g, b| -> Option<[u8; 3]> {
        let channel = |key| Some((value(key)? >> 24) as u8);
        Some([channel(r)?, channel(g)?, channel(b)?])
    };
    let opacity = match value("OnionSkinUseOpacity")? {
        0 => None,
        1 => {
            let start = value("OnionSkinStartOpacity")?;
            let step = value("OnionSkinStepOpaciy")?;
            if start > 100 || step > 100 {
                return None;
            }
            Some((start as f32 / 100., step as f32 / 100.))
        }
        _ => return None,
    };
    let before = value("OnionSkinPrevDisplayCount")?;
    let after = value("OnionSkinNextDisplayCount")?;
    if before > 10 || after > 10 {
        return None;
    }
    Some(anim::Onion {
        before,
        after,
        mode: match (value("OnionSkinUseColor")?, value("OnionSkinHalfColor")?) {
            (0, 0 | 1) => 0,
            (1, 1) => 1,
            (1, 0) => 2,
            _ => return None,
        },
        before_color: color(
            "OnionSkinFrontColorRed",
            "OnionSkinFrontColorGreen",
            "OnionSkinFrontColorBlue",
        )?,
        after_color: color(
            "OnionSkinBehindColorRed",
            "OnionSkinBehindColorGreen",
            "OnionSkinBehindColorBlue",
        )?,
        opacity,
    })
}

pub(in crate::clip_io) fn restore(
    doc: &ClipDocument,
    picture: EntityId,
    settings: &mut Settings,
    mut edit: Edit,
) -> Edit {
    if let Some([scene, shot, division]) = doc.native_scene() {
        settings.scene = scene;
        settings.shot = shot;
        settings.division = division;
        if let Some(crop) = output(doc) {
            edit = edit.then(crop.apply(picture));
        }
        if let Some(guides) = onion(doc) {
            edit = edit.then(SetProperty::new(picture, anim::ONION, guides.to_text()));
        }
    }
    edit
}

// Leave unsupported metadata in place. Mark any difference as lossy so
// the export review can protect the original.
pub(in crate::clip_io) fn unmatched(
    doc: &ClipDocument,
    arena: &Arena,
    picture: EntityId,
    settings: &Settings,
) -> bool {
    let defaults = Settings::named("");
    let indices = doc
        .native_scene()
        .unwrap_or([defaults.scene, defaults.shot, defaults.division]);
    let Ok(entity) = arena.get_by_id(picture) else {
        return true;
    };
    indices != [settings.scene, settings.shot, settings.division]
        || output(doc).as_ref().map(OutputFrame::to_text).as_deref()
            != entity
                .property(setup::OUTPUT)
                .and_then(sue_core::Value::as_str)
        || onion(doc).as_ref().map(anim::Onion::to_text).as_deref()
            != entity
                .property(anim::ONION)
                .and_then(sue_core::Value::as_str)
}

pub(in crate::clip_io) fn update(doc: &mut ClipDocument, arena: &Arena, picture: EntityId) {
    let Some(old) = doc.native_scene() else {
        return;
    };
    if anim::timeline(arena, picture).is_none() {
        return;
    }
    let settings = Settings::of(arena, picture);
    let next = [settings.scene, settings.shot, settings.division];
    if next != old {
        doc.set_native_scene(next);
    }
    if let (Some(previous), Some(live @ OutputFrame { size: [w, h], .. })) =
        (output(doc), OutputFrame::of(arena, picture))
        && previous != live
        && live.overflow.is_none()
        && !live.title_safe
        && (1..=doc.width).contains(&w)
        && (1..=doc.height).contains(&h)
    {
        let dx = doc.width - w;
        let dy = doc.height - h;
        if live.blank == [dy / 2, dy - dy / 2, dx / 2, dx - dx / 2] {
            for (name, value) in &mut doc.canvas_columns {
                if name.eq_ignore_ascii_case("CropFrameInnerWidth") {
                    *value = Value::Real(f64::from(w));
                }
                if name.eq_ignore_ascii_case("CropFrameInnerHeight") {
                    *value = Value::Real(f64::from(h));
                }
            }
        }
    }
}
