//! A new layered drawing, never a destructive conversion of the active one.
//! Empty cels share one blank backing store until each is first painted.
use super::{Pose, Rig, Role, Setup};
use crate::doc;
use Role::*;
use sue_core::{EntityId, PixelFormat, RasterTile2D, txn::SetProperty};
use sue_model::picture;

const DRAWINGS: [Role; 30] = [
    BackHair,
    Body,
    Neck,
    Chest,
    Ribbon,
    Badge,
    EarL,
    EarR,
    Face,
    Cheeks,
    Nose,
    EyeL,
    EyeR,
    IrisL,
    IrisR,
    LashesL,
    LashesR,
    BlinkL,
    BlinkR,
    BrowL,
    BrowR,
    MouthClosed,
    MouthOpen,
    MouthSmile,
    SideHairL,
    SideHairR,
    EarringL,
    EarringR,
    Bangs,
    Hat,
];

/// A new transparent portrait with separate ink layers for facial features,
/// hair and accessories. Returns the new picture and its Face layer.
///
/// # Errors
/// Invalid size or insufficient storage for the blank portrait.
pub fn template(name: &str, size: [u32; 2]) -> Result<(doc::Edit, EntityId, EntityId), String> {
    let [w, h] = size;
    if !(128..=4096).contains(&w) || !(128..=4096).contains(&h) {
        return Err(tr!("avatar-template-size"));
    }
    let blank = RasterTile2D::blank(w, h, PixelFormat::Rgba8).map_err(|e| e.to_string())?;
    let roles = DRAWINGS;
    let mut layers: Vec<_> = roles.iter().map(|r| (r.label(), blank.clone())).collect();
    let mut sketch = blank;
    guide(&mut sketch);
    layers.push((tr!("avatar-guide"), sketch));
    let spec = doc::NewPicture {
        width: w,
        height: h,
        name: name.to_owned(),
        paper: None,
        ..doc::NewPicture::default()
    };
    let (mut edit, picture, ids) = doc::create_stack(&spec, layers)?;
    let mut parts = Vec::with_capacity(ids.len());
    let mut face = None;
    for (role, id) in roles.into_iter().zip(ids.iter().copied()) {
        if matches!(role, BlinkL | BlinkR | MouthOpen | MouthSmile) {
            edit = edit.then(SetProperty::new(id, picture::VISIBLE, false));
        }
        if role == Face {
            face = Some(id);
        }
        parts.push(Setup::new(id, role));
    }
    let rig = Rig {
        parts,
        head: None,
        pose: Pose::default(),
        sort: false,
        expressions: Vec::new(),
        take: super::Take::default(),
    };
    let overlay = *ids.last().ok_or_else(|| tr!("avatar-empty"))?;
    edit = edit
        .then(SetProperty::new(overlay, picture::DRAFT, true))
        .then(SetProperty::new(
            picture,
            super::rig::PROPERTY,
            rig.encoded(),
        ));
    Ok((edit, picture, face.ok_or_else(|| tr!("avatar-empty"))?))
}

// A removable construction layer. Bilateral guide paths use the same
// compact portrait coordinate system regardless of the output aspect.
fn guide(tile: &mut RasterTile2D) {
    let [w, h] = [tile.width(), tile.height()];
    let Some(bytes) = tile.bytes_mut() else {
        return;
    };
    let scale = (w as f32 / 960.).min(h as f32 / 1080.);
    let dx = (w as f32 - 960. * scale) * 0.5;
    let dy = h as f32 - 1080. * scale;
    let weight = (scale * 1.4).max(0.8);
    let pad = weight.ceil() as i32 + 1;
    let mut line = |a: [f32; 2], b: [f32; 2], alpha: u8| {
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let n = (len * scale * 1.8).ceil().max(1.) as usize;
        for i in 0..=n {
            let f = i as f32 / n as f32;
            let x = dx + scale * (a[0] + (b[0] - a[0]) * f);
            let y = dy + scale * (a[1] + (b[1] - a[1]) * f);
            for v in (y as i32 - pad).max(0)..=(y as i32 + pad).min(h as i32 - 1) {
                for u in (x as i32 - pad).max(0)..=(x as i32 + pad).min(w as i32 - 1) {
                    let d = (x - u as f32 - 0.5).hypot(y - v as f32 - 0.5);
                    let opacity = (f32::from(alpha) * (weight + 0.5 - d).clamp(0., 1.)) as u8;
                    let k = (v as usize * w as usize + u as usize) * 4;
                    if bytes[k + 3] < opacity {
                        bytes[k..k + 4].copy_from_slice(&[77, 143, 193, opacity]);
                    }
                }
            }
        }
    };
    for i in 0..36 {
        let y = 30. + i as f32 * 28.;
        line([480., y], [480., y + 14.], 90);
    }
    for row in [367., 441., 580., 678., 804.] {
        line([158., row], [802., row], 50);
    }
    for side in [-1., 1.] {
        let point = |x: f32, y: f32| [480. + side * x, y];
        let mut path = |p: &[[f32; 2]], alpha| {
            for pair in p.windows(2) {
                let [x, y] = pair[0];
                let [a, b] = pair[1];
                line(point(x, y), point(a, b), alpha);
            }
        };
        path(
            &[
                [0., 111.],
                [78., 120.],
                [155., 151.],
                [207., 211.],
                [234., 299.],
                [232., 414.],
                [208., 530.],
                [176., 575.],
                [92., 639.],
                [25., 674.],
                [0., 678.],
            ],
            123,
        );
        path(
            &[
                [228., 423.],
                [249., 405.],
                [272., 415.],
                [271., 458.],
                [242., 500.],
                [214., 509.],
            ],
            103,
        );
        path(
            &[
                [48., 434.],
                [69., 405.],
                [109., 394.],
                [149., 398.],
                [177., 415.],
                [188., 407.],
            ],
            155,
        );
        path(&[[64., 472.], [94., 482.], [133., 478.], [159., 462.]], 117);
        path(
            &[[56., 361.], [105., 344.], [152., 345.], [171., 351.]],
            123,
        );
        path(&[[0., 581.], [23., 580.], [45., 575.]], 144);
        path(
            &[
                [73., 651.],
                [76., 734.],
                [105., 763.],
                [191., 798.],
                [324., 832.],
                [380., 881.],
                [432., 1079.],
            ],
            110,
        );
        path(&[[0., 824.], [69., 804.], [133., 776.]], 92);
        path(
            &[
                [0., 40.],
                [114., 54.],
                [224., 112.],
                [298., 216.],
                [314., 344.],
                [301., 497.],
                [329., 675.],
                [391., 791.],
            ],
            82,
        );
        path(
            &[
                [220., 173.],
                [201., 255.],
                [143., 316.],
                [48., 361.],
                [14., 386.],
                [32., 304.],
            ],
            79,
        );
        let oval: Vec<_> = (0..=36)
            .map(|i| {
                let a = std::f32::consts::TAU * i as f32 / 36.;
                [112. + 31. * a.cos(), 438. + 37. * a.sin()]
            })
            .collect();
        path(&oval, 100);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::{Arena, UndoStack};
    #[test]
    fn template_is_a_single_undoable_drawing_ready_to_paint() {
        let mut a = Arena::new();
        let mut h = UndoStack::new();
        let (edit, p, face) = template("Portrait", [256, 288]).unwrap();
        h.apply(&mut a, edit).unwrap();
        let setup = Rig::load(&a, p).unwrap();
        setup.check(&a, p).unwrap();
        assert_eq!(setup.part(face).unwrap().role, Face);
        let layers = doc::layers(&a, p);
        assert_eq!(layers.len(), 31);
        assert_eq!(layers.iter().filter(|i| !i.style.visible).count(), 4);
        let helper = layers.last().unwrap();
        assert!(helper.style.draft);
        assert_eq!(setup.part(helper.id).unwrap().role, Ignore);
        assert!(
            doc::raster(&a, helper.id)
                .unwrap()
                .bytes()
                .unwrap()
                .iter()
                .any(|v| *v != 0)
        );
        assert!(
            doc::raster(&a, face)
                .unwrap()
                .bytes()
                .unwrap()
                .iter()
                .all(|v| *v == 0)
        );
        h.undo(&mut a).unwrap();
        assert!(a.get_by_id(p).is_err());
        h.redo(&mut a).unwrap();
        assert_eq!(Rig::load(&a, p).unwrap(), setup);
        assert!(template("Tiny", [16, 16]).is_err());
    }
}
