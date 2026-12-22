//! Small original two-canvas fixture for live links and project swatches.
//! Everything in the sample is a normal Paint edit. Its preview and file
//! exercise the same compositor and project writer as an artist's work.

use super::{Tour, readme_art as art};
use sue_core::txn::{Rename, SetProperty};
use sue_core::{Color, EntityId};
use sue_paint::doc::{self, swatches};
use sue_paint::select::{Op, Selection};
use sue_wm::{AppletContext, ArenaEdit};

const BIRD: &str = r##"<svg width="448" height="320">
<path fill="#183353" d="M190 148 C125 104 123 66 105 17 C170 40 207 72 242 138 Z"/>
<path fill="#346078" d="M229 143 Q205 90 132 39 Q222 82 245 136 Z"/>
<path fill="#132643" d="M59 198 Q133 206 208 142 C244 118 281 115 329 123 Q357 124 373 136 L421 147 L370 152 C340 183 297 199 246 202 Q159 207 46 259 Q118 214 156 202 Q116 208 59 198 Z"/>
<path fill="#ffe2b6" d="M108 237 Q198 181 270 167 Q330 151 367 152 Q318 215 208 202 Q170 209 108 237 Z"/>
<path fill="#ed623f" d="M331 128 Q360 128 373 140 L347 143 L368 150 Q335 180 293 184 Q317 160 331 128 Z"/>
<path fill="#132643" d="M332 142 L377 142 L413 147 L376 150 L312 151 Z"/>
<path fill="#132643" d="M287 173 Q213 167 175 161 Q97 121 16 106 C68 160 106 177 147 180 L110 176 Q143 198 182 194 L151 202 Q212 213 287 173 Z"/>
<path fill="#346078" d="M257 175 Q145 157 48 121 Q114 162 175 170 L155 162 Z"/>
<path fill="#346078" d="M238 180 Q180 194 123 171 Q158 188 204 187 Z"/>
<circle fill="#f8ead0" cx="348" cy="140" r="5"/>
<circle fill="#132643" cx="349" cy="140" r="3"/>
</svg>"##;

fn bird(cx: &mut AppletContext<'_>, sky: EntityId) -> Option<EntityId> {
    let (page, paper, ink) = art::new_picture(cx, "Swallow study", 448, 320)?;
    let (edit, _) = swatches::new_fill(&cx.world.arena, page, Some(paper), sky)?;
    cx.apply(ArenaEdit(edit)).ok()?;
    art::rename(cx, ink, "Swallow");
    let svg = sue_io::svg::parse_svg(BIRD).ok()?;
    let edit = doc::rewrite(&cx.world.arena, ink, "Cut paper", |pixels, w, h| {
        let mut mask = Selection::new(w, h);
        for shape in svg.shapes {
            let Some([r, g, b]) = shape.fill else {
                continue;
            };
            mask.polygon(&shape.points, Op::Replace);
            for (rgba, alpha) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(mask.mask()) {
                if *alpha > 0 {
                    rgba.copy_from_slice(&[r, g, b, *alpha]);
                }
            }
        }
    })
    .ok()??;
    cx.apply(ArenaEdit(doc::Edit::new("Swallow").then(edit)))
        .ok()?;
    Some(ink)
}

const SIZE: [u32; 2] = [1280, 896];

fn scenery(
    cx: &mut AppletContext<'_>,
    page: EntityId,
    paper: EntityId,
    colors: &[EntityId],
) -> Option<EntityId> {
    let [w, h] = SIZE;
    let mut below = paper;
    let mut band = |index: usize, name: &str, shape: &str| -> Option<EntityId> {
        let (edit, layer) = swatches::new_fill(&cx.world.arena, page, Some(below), colors[index])?;
        cx.apply(ArenaEdit(edit.then(Rename::new(layer, name))))
            .ok()?;
        if !shape.is_empty() {
            let text = format!(r#"<svg width="{w}" height="{h}">{shape}</svg>"#);
            let mut mask = Selection::new(w, h);
            for entry in sue_io::svg::parse_svg(&text).ok()?.shapes {
                mask.polygon(&entry.points, Op::Add);
            }
            let (edit, _) =
                doc::new_mask(&cx.world.arena, layer, |x, y| mask.at(x as u32, y as u32)).ok()?;
            cx.apply(ArenaEdit(edit)).ok()?;
        }
        below = layer;
        Some(layer)
    };
    band(0, "Sky", "")?;
    band(1, "Sun", r#"<circle cx="859" cy="353" r="221"/>"#)?;
    band(
        2,
        "Cirrus",
        r#"
        <path d="M0 204 Q137 189 232 211 L475 220 L0 220 Z"/>
        <path d="M755 258 L923 239 Q983 217 1082 225 Q1182 214 1280 190 L1280 258 Z"/>
        <path d="M943 290 L1280 271 L1280 284 Z"/>
        <path d="M170 450 Q380 421 543 423 L769 437 Z"/>
        <path d="M0 454 L689 475 L0 490 Z"/>"#,
    )?;
    band(
        3,
        "Distant cliffs",
        r#"
        <path d="M0 370 Q132 372 260 487 L426 548 Q517 584 660 535 L734 513 L798 521 Q854 517 924 456 L950 436 L1030 407 L1156 334 L1195 339 L1280 316 V896 H0 Z"/>"#,
    )?;
    band(
        4,
        "Headland",
        r#"
        <path d="M0 425 Q95 441 215 526 L324 555 L362 574 L529 595 L707 601 L0 631 Z"/>
        <path d="M600 608 L878 564 L904 548 L944 555 Q1004 513 1123 494 L1170 451 L1210 448 L1280 398 V650 Z"/>"#,
    )?;
    band(
        5,
        "Sea",
        r#"<rect x="0" y="605" width="1280" height="291"/>"#,
    )?;
    band(
        2,
        "Reflected light",
        r#"
        <path d="M623 606 H1079 L824 618 Z"/>
        <path d="M760 631 L978 627 L902 636 Z"/>
        <path d="M631 666 L928 655 L1024 662 Z"/>
        <path d="M814 681 L991 680 L903 688 Z"/>
        <path d="M722 715 L915 708 L884 718 Z"/>
        <path d="M831 729 L1089 723 L939 735 Z"/>
        <path d="M810 772 L982 764 L950 773 Z"/>
        <path d="M733 808 L898 796 L1066 809 Z"/>
        <path d="M211 682 L465 674 L392 680 Z"/>
        <path d="M429 745 L591 733 L709 740 Z"/>"#,
    )?;
    band(
        6,
        "Shore",
        r#"
        <path d="M0 526 L102 559 L144 592 L277 620 L351 652 L573 666 L102 675 L0 661 Z"/>
        <path d="M0 713 L85 703 L232 744 L378 766 L432 807 L663 846 L894 880 L1130 896 H0 Z"/>
        <path d="M1280 714 L1140 756 L1032 834 L751 871 L635 896 H1280 Z"/>"#,
    )
}

fn project(cx: &mut AppletContext<'_>) -> Option<()> {
    let palette = [
        ("Sea glass", [126, 195, 193]),
        ("Persimmon", [249, 110, 73]),
        ("Warm paper", [255, 231, 182]),
        ("Morning mist", [102, 157, 169]),
        ("Indigo", [65, 105, 136]),
        ("Inlet", [69, 143, 157]),
        ("Midnight", [20, 44, 72]),
    ]
    .map(|(name, [r, g, b])| (name.to_owned(), Color::srgb8(r, g, b)));
    let (add, colors) = swatches::add(&cx.world.arena, &palette)?;
    cx.apply(ArenaEdit(add)).ok()?;
    let source = bird(cx, colors[0])?;
    let [w, h] = SIZE;
    let (page, paper, grain) = art::new_picture(cx, "Passage", w, h)?;
    let mut below = scenery(cx, page, paper, &colors)?;
    for (n, (x, y, scale, angle)) in [
        (895., 318., 0.18, -13.),
        (751., 359., 0.28, 8.),
        (542., 217., 0.43, -16.),
        (353., 356., 0.89, -8.),
    ]
    .into_iter()
    .enumerate()
    {
        let (edit, id) = doc::linked::paste(&cx.world.arena, page, Some(below), source).ok()?;
        cx.apply(ArenaEdit(
            edit.then(Rename::new(id, format!("Swallow {}", n + 1)))
                .then(SetProperty::new(id, doc::MATERIAL_X, x))
                .then(SetProperty::new(id, doc::MATERIAL_Y, y))
                .then(SetProperty::new(id, doc::MATERIAL_SCALE, scale))
                .then(SetProperty::new(id, doc::MATERIAL_ANGLE, angle)),
        ))
        .ok()?;
        below = id;
    }
    art::rename(cx, grain, "Ink");
    // A few windswept pines against the light.
    for (x, y, h) in [
        (40., 568., 140.),
        (109., 593., 70.),
        (157., 617., 88.),
        (271., 632., 40.),
        (1212., 785., 185.),
        (1158., 812., 120.),
    ] {
        let ink = [20. / 255., 44. / 255., 72. / 255.];
        let tip = [x - 0.1 * h, y - h];
        art::stroke(cx, grain, art::pen(5.), ink, &[[x, y], tip], "Pine");
        for n in 1..20 {
            let u = n as f32 / 21.;
            let side = if n % 2 == 0 { 1. } else { -1. };
            let span = h * (0.035 + 0.24 * u) * (0.8 + (n * 7 % 4) as f32 * 0.12);
            let at = [tip[0] + u * h * 0.1, tip[1] + h * u];
            let branch = art::curve(
                at,
                [at[0] + side * span * 0.4, at[1] + span * 0.5],
                [at[0] + side * span, at[1] + span * 0.68],
                8,
            );
            art::stroke(
                cx,
                grain,
                art::pen(3. + u * h * 0.065),
                ink,
                &branch,
                "Pine",
            );
        }
    }
    Some(())
}

pub(super) fn run(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1366, 768];
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, project)
        .ok_or("Could not create Passage")?;
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    tour.paint_command("view.fit");
    tour.paint_command("tool.pick.pen");
    tour.shoot_entering("passage", 16)?;
    let path = tour.dir.join("Passage.sue");
    if path.exists() {
        return Err("Passage.sue already exists".to_owned());
    }
    tour.runtime.save_project_to(&path)?;
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    let file = sue_core::SueFile::from_bytes(&bytes).map_err(|e| e.to_string())?;
    let arena = file
        .arena(&sue_model::registry())
        .map_err(|e| e.to_string())?;
    let palette = swatches::list(&arena);
    let links = arena
        .iter()
        .filter_map(|(_, entity)| doc::linked::source(&arena, entity.id()))
        .collect::<Vec<_>>();
    if palette.len() != 7
        || swatches::uses(&arena, palette[0]) != 2
        || links.len() != 4
        || links
            .iter()
            .any(|&id| id != links[0] || doc::linked::artwork(&arena, id).is_none())
    {
        return Err("Passage lost a live link or a shared swatch".to_owned());
    }
    tour.settle();
    tour.runtime.shell.clear_notices();
    tour.paint_command("color.project.show");
    tour.shoot_entering("project-colors", 12)?;
    tour.paint_command("sub_tool.find");
    tour.shoot_entering("finder", 12)?;
    tour.camera
        .input
        .push(vec![egui::Event::Text("swallow".to_owned())]);
    tour.shoot_entering("artwork-search", 6)?;
    for pressed in [true, false] {
        tour.camera.input.push(vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: Some(egui::Key::Escape),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    tour.settle();
    tour.paint_command("window.workspace.preset.concept_art");
    tour.paint_command("color.project.show");
    tour.settle();
    tour.runtime.shell.clear_notices();
    tour.shoot_entering("passage-layout", 12)?;
    // A real transfer through FilePick. The example is a named copy and
    // should not carry the sample's file path or its command bindings.
    let path = tour.dir.join("Passage.sueworkspace");
    if path.exists() {
        return Err("Passage.sueworkspace already exists".to_owned());
    }
    tour.request(sue_wm::ShellRequest::Picked {
        pick: sue_wm::FilePick::save(
            Some(tour.paint.clone()),
            "workspace-export",
            "Export",
            "Passage",
        ),
        path: path.clone(),
    });
    let workspace = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    if !workspace.starts_with("Sue Workspace 1\n[Passage]\n") || workspace.contains("Passage.sue") {
        return Err("Invalid layout sample".to_owned());
    }
    Ok(())
}
