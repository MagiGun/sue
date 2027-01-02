//! Sue Paint's side of manga (Clip Studio Paint's frame borders and
//! balloons): frame border layers made from a layout, panels drawn as
//! rectangles or divided by dragging a line, and balloon layers with
//! balloons and tails. Every edit is one undo step that keeps the shapes
//! and the drawing together.

use egui::Pos2;
use sue_core::txn::{ReplaceComponent, SetProperty, SpawnEntity};
use sue_core::{Arena, Entity, EntityId, PixelFormat, RasterTile2D, Relation, Value};
use sue_model::picture;
use sue_wm::AppletContext;

use crate::brush::AntiAlias;
use crate::doc;
use crate::manga::style::{self, Style};
use crate::manga::{self, BalloonStyle, Panel, Shape};
use crate::studio::{SuePaint, later};
use crate::tools::{FrameLayers, SubTool, Tool};

type Edit = sue_core::txn::Batch<Arena>;

mod edges;
mod styles;

/// The Balloon tool's sub tools by mode (the constants live with the
/// tools in the picture engine).
pub(crate) use crate::tools::{
    BALLOON_PEN, CLOUD_BALLOON, CURVE_BALLOON, ELLIPSE_BALLOON, FLASH_BALLOON, ROUNDED_BALLOON,
    THOUGHT_TAIL,
};

/// An Object tool drag on a frame border or effect line layer.
#[derive(Clone, Debug)]
pub(crate) enum ComicEdit {
    Boundary(Box<edges::Boundary>),
    /// A speech balloon, its tail tip, or just the words.
    Balloon(balloons::Drag),
    /// A panel moved, or one of its corners.
    Panel {
        layer: EntityId,
        base: Vec<Panel>,
        now: Vec<Panel>,
        panel: usize,
        corner: Option<usize>,
        start: [f32; 2],
    },
    /// Effect lines' ends moved: `handle` 0 or 1 one end, 2 both.
    Effect {
        layer: EntityId,
        base: manga::EffectLines,
        now: manga::EffectLines,
        handle: u8,
        start: [f32; 2],
    },
}

impl ComicEdit {
    /// The pointer is at `p` (picture pixels).
    pub(crate) fn to(&mut self, p: Pos2, snap: bool) {
        match self {
            Self::Boundary(edit) => edit.drag(p, snap),
            Self::Balloon(drag) => drag.to(p),
            Self::Panel {
                base,
                now,
                panel,
                corner,
                start,
                ..
            } => {
                let by = [p.x - start[0], p.y - start[1]];
                let mut moved = base.clone();
                if let Some(points) = moved.get_mut(*panel) {
                    if let Some(corner) = *corner {
                        shapes::move_corner(points, corner, by);
                    } else {
                        for point in points {
                            *point = [point[0] + by[0], point[1] + by[1]];
                        }
                    }
                }
                *now = moved;
            }
            Self::Effect {
                base,
                now,
                handle,
                start,
                ..
            } => {
                let by = [p.x - start[0], p.y - start[1]];
                let shift = |q: [f32; 2]| [q[0] + by[0], q[1] + by[1]];
                *now = *base;
                if *handle != 1 {
                    now.a = shift(base.a);
                }
                if *handle != 0 {
                    now.b = shift(base.b);
                }
            }
        }
    }

    /// What to outline on the canvas while dragging (closed shapes).
    pub(crate) fn outlines(&self) -> Vec<Vec<[f32; 2]>> {
        match self {
            Self::Boundary(edit) => edit.outlines(),
            Self::Balloon(drag) => drag.outlines(),
            Self::Panel { now, panel, .. } => now.get(*panel).cloned().into_iter().collect(),
            Self::Effect { now, .. } => vec![effect_outline(now)],
        }
    }
}

/// Effect lines' handles as drawn: the clear ellipse of saturated lines,
/// or the arrow of speed lines.
pub(crate) fn effect_outline(lines: &manga::EffectLines) -> Vec<[f32; 2]> {
    let (a, b) = (lines.a, lines.b);
    if lines.speed {
        return vec![a, b];
    }
    let (cx, cy) = ((a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0);
    let (rx, ry) = ((b[0] - a[0]).abs() / 2.0, (b[1] - a[1]).abs() / 2.0);
    (0..48)
        .map(|index| {
            let angle = index as f32 / 48.0 * std::f32::consts::TAU;
            [cx + rx * angle.cos(), cy + ry * angle.sin()]
        })
        .collect()
}

pub(crate) mod shapes;

/// A frame border layer's settings when it is made.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FrameSpec {
    /// A template from [`manga::LAYOUTS`], or one frame on the inner border.
    pub layout: Option<usize>,
    pub name: String,
    pub draw: bool,
    pub aa: AntiAlias,
    /// Border width in pixels.
    pub border: f32,
    /// Space from the page's edges in pixels.
    pub margin: f32,
    /// Gap between panels across, in pixels.
    pub gap: f32,
    /// Gap between rows, in pixels.
    pub gap_y: f32,
}

impl FrameSpec {
    /// Keep the name last so it can contain commas. The page bounds
    /// come from the destination picture when the action plays.
    pub(crate) fn action(&self) -> String {
        format!(
            "frame:{},{},{},{},{},{},{},{}",
            self.layout.map_or(0, |index| index + 1),
            self.draw,
            self.aa as usize,
            self.border,
            self.margin,
            self.gap,
            self.gap_y,
            self.name.replace(['\r', '\n', '\t'], " "),
        )
    }

    pub(crate) fn replay(&mut self, text: &str) -> bool {
        let read = || {
            let mut fields = text.splitn(8, ',');
            let index = fields.next()?.parse::<usize>().ok()?;
            if index > manga::LAYOUTS.len() {
                return None;
            }
            let bounded = |value: &str, max: f32| {
                let n = value.parse::<f32>().ok()?;
                (0.0..=max).contains(&n).then_some(n)
            };
            Some(Self {
                layout: index.checked_sub(1),
                draw: fields.next()?.parse().ok()?,
                aa: *AntiAlias::ALL.get(fields.next()?.parse::<usize>().ok()?)?,
                border: bounded(fields.next()?, 40.0)?,
                margin: bounded(fields.next()?, 400.0)?,
                gap: bounded(fields.next()?, 200.0)?,
                gap_y: bounded(fields.next()?, 200.0)?,
                name: fields.next()?.to_owned(),
            })
        };
        let Some(spec) = read() else { return false };
        *self = spec;
        true
    }
}

pub(crate) mod balloons;

/// How strongly a picked panel is tinted with the selection color, 0 to 1:
/// enough to see which panel is picked, little enough to see the drawing.
const SELECTION_TINT: f32 = 0.3;

/// Divide Frame Border Equally: panel `panel` of frame layer `layer` cut
/// into `across` by `down` panels, `gap_x` and `gap_y` apart (pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DivideSpec {
    pub layer: EntityId,
    pub panel: usize,
    pub across: f64,
    pub down: f64,
    pub gap_x: f64,
    pub gap_y: f64,
}

/// Divide Frame Border Equally's settings.
pub(crate) fn divide_frame_ui(
    ui: &mut egui::Ui,
    spec: &mut DivideSpec,
    theme: &sue_wm::Theme,
) -> crate::dialogs::Outcome {
    let px = tr!("px");
    sue_wm::ui::form_grid(ui, "sue-paint-divide-frame", theme, |form| {
        form.row(&tr!("panels-across"), |ui| {
            sue_wm::ui::number_field("sue-paint-divide-across", &mut spec.across)
                .range(1.0..=MOST_PANELS)
                .show(ui, theme);
        });
        form.row(&tr!("panels-down"), |ui| {
            sue_wm::ui::number_field("sue-paint-divide-down", &mut spec.down)
                .range(1.0..=MOST_PANELS)
                .show(ui, theme);
        });
        form.row(&tr!("pref-vertical-gutter"), |ui| {
            sue_wm::ui::number_field("sue-paint-divide-gap-x", &mut spec.gap_x)
                .range(0.0..=MOST_GUTTER)
                .suffix(&px)
                .show(ui, theme);
        });
        form.row(&tr!("pref-horizontal-gutter"), |ui| {
            sue_wm::ui::number_field("sue-paint-divide-gap-y", &mut spec.gap_y)
                .range(0.0..=MOST_GUTTER)
                .suffix(&px)
                .show(ui, theme);
        });
    });
    ui.add_space(theme.space(sue_wm::ui::Space::P8));
    let mut outcome = crate::dialogs::Outcome::Open;
    crate::dialogs::button_row(ui, |ui| {
        if sue_wm::ui::button("sue-paint-divide-cancel", &tr!("cancel"))
            .show(ui, theme)
            .clicked()
        {
            outcome = crate::dialogs::Outcome::Cancel;
        }
        if sue_wm::ui::button("sue-paint-divide-ok", &tr!("ok"))
            .primary()
            .show(ui, theme)
            .clicked()
        {
            outcome = crate::dialogs::Outcome::Ok;
        }
    });
    outcome
}

/// The most panels Divide Frame Border Equally makes each way.
const MOST_PANELS: f64 = 12.0;
/// The widest gutter it leaves, in pixels.
const MOST_GUTTER: f64 = 500.0;

pub(crate) const VERTICAL: &str = "sue_paint.vertical_gutter";
pub(crate) const HORIZONTAL: &str = "sue_paint.horizontal_gutter";

/// Vertical gutters run between columns. Horizontal gutters run between rows.
pub(crate) fn frame_gutters(cx: &AppletContext<'_>) -> [f32; 2] {
    let width = |key, default| {
        cx.rice()
            .get_i64(key)
            .unwrap_or(default)
            .clamp(0, MOST_GUTTER as i64) as f32
    };
    [width(VERTICAL, 20), width(HORIZONTAL, 40)]
}

fn cut_gutters(cx: &AppletContext<'_>, sub: &SubTool) -> [f32; 2] {
    if sub.preference_gutters {
        frame_gutters(cx)
    } else {
        sub.gutter
    }
}

/// The box round `panel`: `[left, top, right, bottom]`.
fn bounds(panel: &Panel) -> [f32; 4] {
    panel.iter().fold(
        [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        |[x0, y0, x1, y1], p| [x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1])],
    )
}

/// `pieces` each cut into `count` equal parts along `axis` (0 across, 1
/// down), `gap` apart, the earlier part first.
fn cut_equally(pieces: Vec<Panel>, count: usize, axis: usize, gap: f32) -> Vec<Panel> {
    let mut out = Vec::new();
    for piece in pieces {
        let [x0, y0, x1, y1] = bounds(&piece);
        let (start, length) = if axis == 0 {
            (x0, x1 - x0)
        } else {
            (y0, y1 - y0)
        };
        let cell = (length - gap * (count as f32 - 1.0)) / count as f32;
        if count < 2 || cell < 1.0 {
            out.push(piece);
            continue;
        }
        let mut done = Vec::new();
        let mut rest = piece;
        for step in 1..count {
            let at = start + step as f32 * cell + (step as f32 - 0.5) * gap;
            let (a, b) = if axis == 0 {
                ([at, y0 - 1.0], [at, y1 + 1.0])
            } else {
                ([x0 - 1.0, at], [x1 + 1.0, at])
            };
            let Some(mut two) = manga::divide(std::slice::from_ref(&rest), a, b, gap) else {
                break;
            };
            two.sort_by(|p, q| bounds(p)[axis].total_cmp(&bounds(q)[axis]));
            let Some(later) = two.pop() else {
                break;
            };
            done.extend(two);
            rest = later;
        }
        done.push(rest);
        out.extend(done);
    }
    out
}

/// `panel` cut into `across` columns and `down` rows of equal size,
/// `gap` (across, down) apart, in reading order: row by row, each left
/// to right.
pub(crate) fn divide_equally(
    panel: &Panel,
    across: usize,
    down: usize,
    gap: [f32; 2],
) -> Vec<Panel> {
    let rows = cut_equally(vec![panel.clone()], down, 1, gap[1]);
    cut_equally(rows, across, 0, gap[0])
}

/// `panels` with the panels at `picked` (two or more) made one: the
/// smallest convex panel holding them all, where the first of them was.
/// The panels after and the new one's index; `None` if fewer than two
/// of them exist.
pub(crate) fn combine_panels(panels: &[Panel], picked: &[usize]) -> Option<(Vec<Panel>, usize)> {
    if picked.iter().filter(|index| **index < panels.len()).count() < 2 {
        return None;
    }
    let first = *picked.iter().min()?;
    let mut points: Vec<[f32; 2]> = picked
        .iter()
        .filter_map(|index| panels.get(*index))
        .flatten()
        .copied()
        .collect();
    // Andrew's monotone chain: the convex hull, lower half then upper.
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    let turn = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut hull: Vec<[f32; 2]> = Vec::new();
    for upper in [false, true] {
        let start = hull.len();
        let mut walk = |point: [f32; 2]| {
            while hull.len() >= start + 2
                && turn(hull[hull.len() - 2], hull[hull.len() - 1], point) <= 0.0
            {
                hull.pop();
            }
            hull.push(point);
        };
        if upper {
            points.iter().rev().for_each(|point| walk(*point));
        } else {
            points.iter().for_each(|point| walk(*point));
        }
        hull.pop();
    }
    if hull.len() < 3 {
        return None;
    }
    let mut out: Vec<Panel> = Vec::new();
    let mut at = 0;
    for (index, panel) in panels.iter().enumerate() {
        if index == first {
            at = out.len();
            out.push(hull.clone());
        } else if !picked.contains(&index) {
            out.push(panel.clone());
        }
    }
    Some((out, at))
}

/// `true` when `panel` turns the same way at every corner.
fn is_convex(panel: &Panel) -> bool {
    let count = panel.len();
    let mut sign = 0.0_f32;
    for index in 0..count {
        let (a, b, c) = (
            panel[index],
            panel[(index + 1) % count],
            panel[(index + 2) % count],
        );
        let turn = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
        if turn.abs() < f32::EPSILON {
            continue;
        }
        if sign != 0.0 && turn.signum() != sign {
            return false;
        }
        sign = turn.signum();
    }
    count >= 3
}

/// `p` moved onto the edges of `border` (`[left, top, right, bottom]`)
/// that are within `reach` of it, each axis on its own.
pub(crate) fn snap_to_border(p: [f32; 2], border: [f32; 4], reach: f32) -> [f32; 2] {
    let snap = |value: f32, edges: [f32; 2]| {
        edges
            .into_iter()
            .filter(|edge| (edge - value).abs() <= reach)
            .min_by(|a, b| (a - value).abs().total_cmp(&(b - value).abs()))
            .unwrap_or(value)
    };
    [
        snap(p[0], [border[0], border[2]]),
        snap(p[1], [border[1], border[3]]),
    ]
}

pub(crate) fn next_frame_name(arena: &Arena, picture: EntityId) -> String {
    let layers = doc::layers(arena, picture);
    let mut number = layers
        .iter()
        .filter(|info| manga::is_frame_folder(arena, info.id))
        .count()
        + 1;
    loop {
        let name = tr!("frame-folder-name", value = number);
        if !layers.iter().any(|info| info.name == name) {
            return name;
        }
        number += 1;
    }
}

impl Default for FrameSpec {
    fn default() -> Self {
        Self {
            layout: None,
            name: String::new(),
            draw: true,
            aa: AntiAlias::Weak,
            border: 6.0,
            margin: 60.0,
            gap: 20.0,
            gap_y: 40.0,
        }
    }
}

/// The edit that makes a frame folder of `panels` in `picture`, and the
/// layer of its line.
fn frame_folder(
    arena: &Arena,
    picture: EntityId,
    current: Option<EntityId>,
    panels: &[Panel],
    spec: &FrameSpec,
    layers: FrameLayers,
    label: &str,
) -> Result<(Edit, EntityId), String> {
    // Beside the frame folder being worked in (never inside it), else
    // where a new layer goes.
    let in_frame = current.and_then(|layer| {
        std::iter::once(layer)
            .chain(doc::folders_around(arena, layer))
            .find(|id| manga::is_frame_folder(arena, *id))
    });
    let (keys, outer) = match in_frame {
        Some(folder) => (
            doc::keys_above(arena, picture, Some(folder), 4),
            doc::folder_of(arena, folder),
        ),
        None => doc::landing(arena, picture, current, 4),
    };
    let [back_key, draw_key, frame_key, folder_key] =
        <[_; 4]>::try_from(keys).ok().unwrap_or_default();
    let name = match spec.name.trim() {
        "" => next_frame_name(arena, picture),
        name => name.to_owned(),
    };
    let folder = Entity::empty(name, sue_model::class::FOLDER)
        .with_property(doc::OPEN, true)
        .with_property(doc::MASK_ON, true)
        .with_property(manga::FRAME_FOLDER, true);
    let folder_id = folder.id();
    let line = Style {
        width: if spec.draw { spec.border } else { 0.0 },
        color: [0; 3],
        edge: spec.aa.edge(),
    };
    let [ink, cover] = doc::comic::frame_folder_rasters(arena, picture, panels, line)?;
    let mask = Entity::new(tr!("mask"), cover).with_class(doc::MASK_CLASS);
    let mask_id = mask.id();
    let frame = Entity::new(tr!("frame"), ink)
        .with_class(manga::FRAME)
        .with_property(manga::PANELS, manga::encode_panels(panels))
        .with_property(manga::BORDER, f64::from(line.width))
        .with_property(style::EDGE, f64::from(line.edge))
        .with_property(manga::GUTTER, f64::from(spec.gap));
    let frame_id = frame.id();
    let child = |id: EntityId, key| Relation::new(picture, sue_core::CHILD, id).ordered(key);
    let member = |id: EntityId| Relation::new(folder_id, doc::MEMBER, id);
    let mut spawn_folder = SpawnEntity::new(folder).with_relation(child(folder_id, folder_key));
    if let Some(outer) = outer {
        spawn_folder = spawn_folder.with_relation(Relation::new(outer, doc::MEMBER, folder_id));
    }
    let mut edit = Edit::new(label)
        .then(spawn_folder)
        .then(SpawnEntity::new(mask).with_relation(Relation::new(folder_id, doc::MASK, mask_id)));
    if layers.fill {
        let [r, g, b] = doc::comic::paper(arena, picture);
        let back = Entity::empty(tr!("frame-paper"), doc::FILL_LAYER)
            .with_property(doc::FILL_COLOR, sue_core::Color::srgb8(r, g, b));
        let back_id = back.id();
        edit = edit.then(
            SpawnEntity::new(back)
                .with_relation(child(back_id, back_key))
                .with_relation(member(back_id)),
        );
    }
    if layers.raster {
        let (draw, draw_id) =
            doc::add_raster_layer_at(arena, picture, draw_key, tr!("frame-drawing-layer"), None)?;
        edit = edit.then(draw.with_relation(member(draw_id)));
    }
    let edit = edit.then(
        SpawnEntity::new(frame)
            .with_relation(child(frame_id, frame_key))
            .with_relation(member(frame_id)),
    );
    Ok((edit, frame_id))
}

impl SuePaint {
    /// The current picture, its size and its paper's color.
    pub(crate) fn page(&self, arena: &Arena) -> Option<(EntityId, [u32; 2], [u8; 3])> {
        let picture = self.picture()?;
        let size = picture::size(arena.get_by_id(picture).ok()?)?;
        Some((picture, size, doc::comic::paper(arena, picture)))
    }

    /// The topmost layer of class `class` in the current picture: the
    /// current layer if it is one.
    fn layer_of_class(&self, arena: &Arena, class: &str) -> Option<EntityId> {
        let picture = self.picture()?;
        let is = |id: EntityId| {
            arena
                .get_by_id(id)
                .is_ok_and(|entity| entity.class() == class)
        };
        self.doc()
            .and_then(|doc| doc.layer)
            .filter(|id| is(*id))
            .or_else(|| {
                doc::layers(arena, picture)
                    .into_iter()
                    .rev()
                    .map(|info| info.id)
                    .find(|id| is(*id))
            })
    }

    /// Spawns a layer of `class` drawn as `pixels`, on top, and makes it
    /// the current layer.
    pub(crate) fn spawn_drawn_layer(
        &mut self,
        cx: &mut AppletContext<'_>,
        name: &str,
        class: &str,
        pixels: Vec<u8>,
        properties: Vec<(&str, Value)>,
    ) -> Option<EntityId> {
        let (_, [width, height], _) = self.page(&cx.world.arena)?;
        let raster = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).ok()?;
        let mut layer = Entity::new(name, raster).with_class(class);
        for (key, value) in properties {
            layer = layer.with_property(key, value);
        }
        self.land_layer(cx, layer)
    }

    /// Adds `layer` to the picture, picked, as one step.
    pub(crate) fn land_layer(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: Entity,
    ) -> Option<EntityId> {
        let (picture, ..) = self.page(&cx.world.arena)?;
        let id = layer.id();
        let name = layer.name().to_owned();
        // Where every new layer goes: in the picked folder, or right
        // above the picked layer in its folder.
        let edit = Edit::new(tr!("new", name = name)).then(doc::landed(
            &cx.world.arena,
            picture,
            self.layer(),
            layer,
        ));
        if !Self::apply(cx, edit) {
            return None;
        }
        self.sync_docs(&cx.world.arena);
        if let Some(doc) = self.doc_mut() {
            doc.layer = Some(id);
        }
        Some(id)
    }

    /// Has `work` make an edit of a comic page, beside the interface where
    /// the page is large, and keeps it as one step. `then` is given what
    /// else `work` made.
    fn comic_step<T: Send + 'static>(
        &mut self,
        cx: &mut AppletContext<'_>,
        label: &str,
        work: impl Fn(&Arena) -> Result<(Edit, T), String> + Send + Sync + 'static,
        then: fn(&mut Self, &mut AppletContext<'_>, T),
    ) {
        let page = self.picture();
        let pixels = page.map_or(0, |page| later::picture_pixels(&cx.world.arena, page));
        self.later(cx, label, later::takes_long(pixels), move |arena, _| {
            let (edit, made) = work(arena)?;
            Ok(Box::new(move |paint, cx| {
                if !edit.is_empty() && Self::apply(cx, edit) {
                    then(paint, cx, made);
                }
            }))
        });
    }

    /// Makes `layer`, just made, the one worked on.
    fn take_comic_layer(&mut self, cx: &AppletContext<'_>, layer: EntityId) {
        self.sync_docs(&cx.world.arena);
        if let Some(doc) = self.doc_mut() {
            doc.layer = Some(layer);
            doc.picked.clear();
            doc.mask_edit = false;
        }
    }

    /// One masked frame ready to divide, or an explicit page template.
    pub(crate) fn add_frame_layer(&mut self, cx: &mut AppletContext<'_>, spec: FrameSpec) {
        let Some((picture, [width, height], _)) = self.page(&cx.world.arena) else {
            cx.fail(tr!("open-a-page-first"));
            return;
        };
        let size = [width as f32, height as f32];
        let Some(layout) = spec.layout else {
            let [left, top, right, bottom] = crate::story::borders(&cx.world.arena, picture)
                .map_or([0.0, 0.0, size[0], size[1]], |borders| borders.inner);
            self.add_frame_folder(
                cx,
                manga::rectangle([left, top], [right, bottom]),
                &spec,
                FrameLayers::default(),
                &tr!("new-frame-border-folder"),
                Self::pick_cutter,
            );
            return;
        };
        let rows = manga::LAYOUTS[layout.min(manga::LAYOUTS.len() - 1)].1;
        let panels = manga::layout(rows, size[0], size[1], spec.margin, spec.gap, spec.gap_y);
        self.add_layout(cx, panels, [spec.border, spec.gap]);
    }

    /// Picks the sub tool that cuts frames, where a tool layout of one's
    /// own has it.
    fn pick_cutter(&mut self) {
        let named =
            crate::commands::subtool::find(&self.toolbox, Tool::Frame, "Divide Frame Folder");
        let cutter = named.or_else(|| {
            let mut slots = self.toolbox.slots().iter().enumerate();
            slots.find_map(|(slot, entry)| {
                let cuts = |sub: &SubTool| sub.tool == Tool::Frame && sub.mode == 1;
                Some((slot, entry.subs().iter().position(cuts)?))
            })
        });
        if let Some(state) = cutter {
            self.set_tool_state(state);
        }
    }

    /// A new frame border layer of `panels`, the paper's color between
    /// them, with a line and a gutter of these widths.
    fn add_layout(
        &mut self,
        cx: &mut AppletContext<'_>,
        panels: Vec<Panel>,
        [border, gap]: [f32; 2],
    ) {
        let Some(picture) = self.picture() else {
            return;
        };
        let current = self.layer();
        let label = tr!("new", name = tr!("frame"));
        let line = Style {
            width: border,
            color: [0; 3],
            edge: 1.0,
        };
        self.comic_step(
            cx,
            &label.clone(),
            move |arena| {
                let raster = doc::comic::frame_raster(arena, picture, &panels, line)?;
                let layer = Entity::new(tr!("frame"), raster)
                    .with_class(manga::FRAME)
                    .with_property(manga::PANELS, manga::encode_panels(&panels))
                    .with_property(manga::BORDER, f64::from(border))
                    .with_property(manga::GUTTER, f64::from(gap));
                let id = layer.id();
                let spawn = doc::landed(arena, picture, current, layer);
                Ok((Edit::new(&label).then(spawn), id))
            },
            |paint, cx, layer| paint.take_comic_layer(cx, layer),
        );
    }

    /// Gives a drawn layer new shapes: the property and the drawing, as
    /// one undo step.
    fn redraw_layer(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        label: &str,
        key: &str,
        text: String,
        pixels: Vec<u8>,
    ) {
        let Some((_, [width, height], _)) = self.page(&cx.world.arena) else {
            return;
        };
        let Ok(raster) = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels) else {
            return;
        };
        let edit = Edit::new(label)
            .then(SetProperty::new(layer, key, Value::from(text)))
            .then(ReplaceComponent::new(layer, raster, label));
        Self::apply(cx, edit);
    }

    /// A Frame Border tool drag from `from` to `to` (picture pixels): a
    /// new rectangle panel, or a panel divided along the line.
    pub(crate) fn frame_drag(
        &mut self,
        from: Pos2,
        to: Pos2,
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) {
        let (a, b) = ([from.x, from.y], [to.x, to.y]);
        if sub.mode == 1 {
            self.cut_frame(cx, sub, &[a, b]);
            return;
        }
        if (b[0] - a[0]).abs() < 4.0 || (b[1] - a[1]).abs() < 4.0 {
            return;
        }
        if sub.adjust_angle
            && let Some(picture) = self.picture()
        {
            self.select_turn = Some(crate::studio::SelectTurn {
                picture,
                sub: Box::new(sub.clone()),
                op: crate::select::Op::Replace,
                from,
                to,
            });
            return;
        }
        self.frame_figure(cx, shapes::figure(sub, from, to, 0.0), sub);
    }

    pub(crate) fn frame_figure(&mut self, cx: &mut AppletContext<'_>, panel: Panel, sub: &SubTool) {
        let label = match sub.kind {
            1 => tr!("frame-ellipse"),
            2 => tr!("frame-polygon"),
            _ => tr!("rectangle-frame"),
        };
        self.add_panel(cx, panel, sub, &label);
    }

    /// Try the active frame first, then visible frames under the path.
    /// After one split the next cut can land on either side of it.
    pub(crate) fn cut_frame(
        &mut self,
        cx: &mut AppletContext<'_>,
        sub: &SubTool,
        path: &[[f32; 2]],
    ) {
        let [a, .., b] = path else { return };
        let arena = &cx.world.arena;
        let Some(picture) = self.picture() else {
            return;
        };
        let Some(active) = self.frame_layer_near(arena) else {
            cx.fail(tr!("make-frame-borders-first-layer-new"));
            return;
        };
        // The halfway point follows the bends. The middle of the chord
        // between the ends could fall in a different panel or a gutter.
        let length = |w: &[[f32; 2]]| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        let mut left = path.windows(2).map(length).sum::<f32>() * 0.5;
        let Some(middle) = path.windows(2).find_map(|w| {
            let segment = length(w);
            if segment > 0.0 && segment >= left {
                return Some(std::array::from_fn(|i| {
                    w[0][i] + (w[1][i] - w[0][i]) * (left / segment)
                }));
            }
            left -= segment;
            None
        }) else {
            cx.notify(tr!("drag-across-panel-divide"));
            return;
        };
        let mut layers = doc::layers(arena, picture);
        layers.reverse();
        layers.sort_by_key(|info| info.id != active);
        let hit = layers.iter().find_map(|info| {
            if !info.style.visible
                || info.locked
                || arena.get_by_id(info.id).ok()?.class() != manga::FRAME
                || doc::folders_around(arena, info.id).iter().any(|parent| {
                    layers
                        .iter()
                        .any(|f| f.id == *parent && (!f.style.visible || f.locked))
                })
            {
                return None;
            }
            let panels = doc::comic::panels(arena, info.id)?;
            let index = panels
                .iter()
                .position(|panel| manga::outside(panel, middle) < 0.0)?;
            Some((info.id, panels, index))
        });
        let Some((layer, mut panels, index)) = hit else {
            cx.notify(tr!("drag-across-panel-divide"));
            return;
        };
        // A downwards cut leaves a vertical gutter between adjacent panels.
        let vertical = (b[0] - a[0]).abs() < (b[1] - a[1]).abs();
        let gutter = cut_gutters(cx, sub)[usize::from(!vertical)];
        let Some(halves) = manga::divide_along(&panels[index], path, gutter) else {
            cx.notify(tr!("frame-invalid-cut"));
            return;
        };
        let label = tr!("divide-frame");
        let separate = sub.kind != 0
            && doc::folder_of(arena, layer).is_some_and(|folder| {
                manga::is_frame_folder(arena, folder) && doc::mask_of(arena, folder).is_some()
            });
        let Ok(source) = arena.get_by_id(layer) else {
            return;
        };
        let mut styles = style::read(source, panels.len());
        let (line, contents) = (styles[index], sub.kind == 1);
        let [first, second] = halves;
        // Apart, the second half gets a folder of its own.
        let apart = separate.then(|| second.clone());
        if separate {
            panels[index] = first;
        } else {
            panels.splice(index..=index, [first, second]);
            styles.insert(index, line);
        }
        self.comic_step(
            cx,
            &label.clone(),
            move |arena| {
                let mut edit = Edit::new(&label);
                if let Some(half) = &apart {
                    let name = next_frame_name(arena, picture);
                    let (copy, ids) =
                        doc::comic::copy_frame_folder(arena, picture, layer, name, contents)?;
                    let half = std::slice::from_ref(half);
                    let drawn =
                        doc::comic::set_frames(arena, layer, half, &[line], &label, Some(ids))?;
                    edit = edit.then(copy).then(drawn);
                }
                let drawn = doc::comic::set_frames(arena, layer, &panels, &styles, &label, None)?;
                Ok((edit.then(drawn), layer))
            },
            |paint, cx, layer| {
                paint.comic_picked = None;
                paint.take_comic_layer(cx, layer);
            },
        );
    }

    /// A Balloon tool drag: a new balloon of the sub tool's shape, or a
    /// tail (or thought bubbles) from the balloon under `from` to `to`.
    pub(crate) fn balloon_drag(
        &mut self,
        from: Pos2,
        to: Pos2,
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) {
        let (a, b) = ([from.x, from.y], [to.x, to.y]);
        let mut body = None;
        let new = match sub.mode {
            1 | THOUGHT_TAIL => {
                let Some((target, balloon)) = self.balloon_at(&cx.world.arena, a) else {
                    cx.fail(tr!("start-tail-inside-balloon"));
                    return;
                };
                body = Some(target);
                if sub.mode == THOUGHT_TAIL {
                    manga::bubbles(balloon, b)
                } else {
                    // A tail about a third as wide as the balloon it leaves.
                    let [x0, y0, x1, y1] = balloon;
                    vec![manga::tail(a, b, ((x1 - x0).min(y1 - y0) * 0.35).max(8.0))]
                }
            }
            _ => {
                if (b[0] - a[0]).abs() < 4.0 || (b[1] - a[1]).abs() < 4.0 {
                    return;
                }
                let rect = [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[0].max(b[0]),
                    a[1].max(b[1]),
                ];
                vec![match sub.mode {
                    ROUNDED_BALLOON => Shape::Rounded(rect),
                    CLOUD_BALLOON => Shape::Cloud(rect),
                    FLASH_BALLOON => Shape::Flash(rect),
                    _ => Shape::Ellipse(rect),
                }]
            }
        };
        if new.is_empty() {
            return;
        }
        let label = if matches!(sub.mode, 1 | THOUGHT_TAIL) {
            tr!("balloon-tail")
        } else {
            tr!("balloon")
        };
        self.add_balloon_shapes(cx, new, sub, &label, body);
    }

    /// The Balloon pen: a balloon in the outline drawn.
    pub(crate) fn balloon_drawn(
        &mut self,
        points: Vec<[f32; 2]>,
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) {
        // A few pixels apart is plenty for an outline.
        let mut outline: Vec<[f32; 2]> = Vec::new();
        for point in points {
            if outline
                .last()
                .is_none_or(|last| (last[0] - point[0]).hypot(last[1] - point[1]) >= 3.0)
            {
                outline.push(point);
            }
        }
        if outline.len() < 3 {
            return;
        }
        self.add_balloon_shapes(cx, vec![Shape::Drawn(outline)], sub, &tr!("balloon"), None);
    }

    /// The colors a new balloon of `sub` is drawn in: its Line color and
    /// Fill color, the drawing color, the other of the main and sub
    /// colors, or its own (by default the line in the drawing color and
    /// the inside in the other: black on white, as Clip Studio Paint's
    /// main and sub colors give).
    fn balloon_style(&self, sub: &SubTool) -> BalloonStyle {
        let (drawing, other) = if self.sub_active {
            (self.sub, self.main)
        } else {
            (self.main, self.sub)
        };
        BalloonStyle {
            line: sub.line_color.rgb(drawing, other),
            fill: sub.fill_color.rgb(drawing, other),
        }
    }

    /// A polyline or curve balloon closed with the corners `points`.
    pub(crate) fn balloon_corners(
        &mut self,
        points: Vec<[f32; 2]>,
        mode: u8,
        sub: SubTool,
        cx: &mut AppletContext<'_>,
    ) {
        let outline = if mode == CURVE_BALLOON {
            manga::smooth_closed(&points, 10)
        } else {
            points
        };
        self.add_balloon_shapes(cx, vec![Shape::Drawn(outline)], &sub, &tr!("balloon"), None);
    }

    /// A polyline frame closed with the corners `points`.
    pub(crate) fn frame_corners(
        &mut self,
        points: Vec<[f32; 2]>,
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) {
        self.add_panel(
            cx,
            shapes::polyline(sub, points),
            sub,
            &tr!("polyline-frame"),
        );
    }

    /// The Frame pen: a frame round the outline drawn, smoothed a little.
    pub(crate) fn frame_drawn(
        &mut self,
        points: Vec<[f32; 2]>,
        sub: &SubTool,
        cx: &mut AppletContext<'_>,
    ) {
        let outline = crate::correct::simplified_points(&points, 1.5);
        if outline.len() < 3 {
            return;
        }
        self.add_panel(cx, outline, sub, &tr!("frame-pen"));
    }

    /// Adds `panel` as one undo step called `label`: in a frame folder of
    /// its own when the sub tool's How to add says so (Clip Studio
    /// Paint's Create new folder), else to the frame border layer being
    /// worked on (a new one when there is none).
    fn add_panel(&mut self, cx: &mut AppletContext<'_>, panel: Panel, sub: &SubTool, label: &str) {
        let border = if sub.edge { sub.tip.size.max(0.5) } else { 0.0 };
        // How to add: Create new frame folder makes a folder for every
        // frame, one after another, even while the last one's frame
        // border layer is picked. Only a frame border layer of a layout
        // (an explicit template with all panels in one layer) takes
        // the panel in. Add to frame folder always puts the panel with
        // the frame border layer being worked on.
        let arena = &cx.world.arena;
        let on_layout = self.layer().is_some_and(|layer| {
            arena
                .get_by_id(layer)
                .is_ok_and(|entity| entity.class() == manga::FRAME)
                && !doc::folder_of(arena, layer)
                    .is_some_and(|folder| manga::is_frame_folder(arena, folder))
        });
        if sub.new_layer && !on_layout {
            let spec = FrameSpec {
                border,
                aa: sub.tip.aa,
                gap: sub.gutter[0],
                ..Default::default()
            };
            self.add_frame_folder(cx, panel, &spec, sub.frame_layers, label, |_| ());
            return;
        }
        match self.frame_layer_near(arena) {
            Some(layer) => {
                let Some(mut panels) = doc::comic::panels(arena, layer) else {
                    return;
                };
                panels.push(panel);
                self.redraw_frames(cx, layer, panels, label);
            }
            None => self.add_layout(cx, vec![panel], [border, sub.gutter[0]]),
        }
    }

    /// The frame border layer the Frame Border tool works on: the current
    /// layer when it is one, else the one in the current layer's frame
    /// folder, else the topmost.
    fn frame_layer_near(&self, arena: &Arena) -> Option<EntityId> {
        let picture = self.picture()?;
        let is_frame = |id: &EntityId| {
            arena
                .get_by_id(*id)
                .is_ok_and(|entity| entity.class() == manga::FRAME)
        };
        let current = self.layer()?;
        if is_frame(&current) {
            return Some(current);
        }
        let folder = if doc::is_folder(arena, current) {
            Some(current)
        } else {
            doc::folder_of(arena, current)
        };
        folder
            .filter(|folder| manga::is_frame_folder(arena, *folder))
            .and_then(|folder| {
                doc::members(arena, picture, folder)
                    .into_iter()
                    .find(|id| is_frame(id))
            })
            .or_else(|| self.layer_of_class(arena, manga::FRAME))
    }

    /// Make the masked folder and editable line as one undo step.
    /// The tool can include paper, an empty drawing layer, or both.
    fn add_frame_folder(
        &mut self,
        cx: &mut AppletContext<'_>,
        panel: Panel,
        spec: &FrameSpec,
        layers: FrameLayers,
        label: &str,
        then: fn(&mut Self),
    ) {
        let Some(picture) = self.picture() else {
            return;
        };
        let (current, spec, name) = (self.layer(), spec.clone(), label.to_owned());
        self.comic_step(
            cx,
            label,
            move |arena| {
                let panel = std::slice::from_ref(&panel);
                let (edit, line) =
                    frame_folder(arena, picture, current, panel, &spec, layers, &name)?;
                Ok((edit, (line, then)))
            },
            |paint, cx, (line, then)| {
                paint.take_comic_layer(cx, line);
                then(paint);
            },
        );
    }

    /// Whether the current layer is one the Object tool edits as comic
    /// parts (a frame border or effect line layer).
    pub(crate) fn on_comic_layer(&self, arena: &Arena) -> bool {
        self.layer()
            .is_some_and(|id| manga::is_frame_folder(arena, id))
            || self
                .layer()
                .and_then(|layer| arena.get_by_id(layer).ok())
                .is_some_and(|entity| matches!(entity.class(), manga::FRAME | manga::EFFECT))
    }

    /// The Object tool pressed at `p` on a frame border or effect line
    /// layer: a panel's corner or the panel under it to move, or effect
    /// lines' ends. `reach` is how near a handle counts (picture pixels).
    /// The panel pressed becomes the one picked; with `add` (Shift) it is
    /// added to the panels picked, or taken out of them.
    pub(crate) fn comic_object_at(
        &mut self,
        p: Pos2,
        reach: f32,
        add: bool,
        arena: &Arena,
    ) -> Option<crate::studio::Gesture> {
        let layer = self.layer()?;
        let entity = arena.get_by_id(layer).ok()?;
        let at = [p.x, p.y];
        let near = |q: [f32; 2]| (q[0] - at[0]).hypot(q[1] - at[1]) <= reach;
        let edit = if entity.class() == manga::FRAME || manga::is_frame_folder(arena, layer) {
            let active = self.focused_frame(arena)?;
            self.press_frame(arena, active, p, reach, add)?
        } else {
            let lines = Self::effect_of(arena, layer)?;
            let handle = if near(lines.a) {
                0
            } else if near(lines.b) {
                1
            } else {
                2
            };
            ComicEdit::Effect {
                layer,
                base: lines,
                now: lines,
                handle,
                start: at,
            }
        };
        Some(crate::studio::Gesture::Comic(Box::new(edit)))
    }

    /// Picks panel `panel` of frame layer `layer`; with `add`, adds it to
    /// the panels picked on that layer or takes it out of them.
    fn pick_panel(&mut self, layer: EntityId, panel: usize, add: bool) {
        match &mut self.comic_picked {
            Some((on, picked)) if add && *on == layer => {
                if let Some(at) = picked.iter().position(|known| *known == panel) {
                    picked.remove(at);
                } else {
                    picked.push(panel);
                }
            }
            _ => self.comic_picked = Some((layer, vec![panel])),
        }
    }

    /// The frame border layer to divide or combine on, and the panels
    /// picked on it that still exist, in order. A layer of one panel has
    /// that panel picked.
    pub(crate) fn picked_panels(&self, arena: &Arena) -> Option<(EntityId, Vec<usize>)> {
        let layer = self
            .focused_frame(arena)
            .or_else(|| self.layer_of_class(arena, manga::FRAME))?;
        let panels = doc::comic::panels(arena, layer)?;
        let mut picked: Vec<usize> = match &self.comic_picked {
            Some((on, picked)) if *on == layer => picked
                .iter()
                .copied()
                .filter(|panel| *panel < panels.len())
                .collect(),
            _ if panels.len() == 1 => vec![0],
            _ => Vec::new(),
        };
        picked.sort_unstable();
        picked.dedup();
        Some((layer, picked))
    }

    /// Layer, Ruler/Frame, Divide Frame Border Equally: asks how, for the
    /// one panel picked.
    pub(crate) fn ask_divide_frame(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let Some((layer, picked)) = self.picked_panels(arena) else {
            cx.fail(tr!("make-frame-borders-first-layer-new"));
            return;
        };
        let [panel] = picked[..] else {
            cx.notify(tr!("pick-one-panel-to-divide"));
            return;
        };
        let sub = self.toolbox.current();
        let [vertical, horizontal] = if sub.tool == Tool::Frame && sub.mode == 1 {
            cut_gutters(cx, sub)
        } else {
            frame_gutters(cx)
        };
        self.dialog = Some(crate::dialogs::Dialog::DivideFrame(DivideSpec {
            layer,
            panel,
            across: 2.0,
            down: 1.0,
            gap_x: f64::from(vertical),
            gap_y: f64::from(horizontal),
        }));
    }

    /// Divides the panel `spec` names as it says, as one undo step; the
    /// new panels are picked.
    pub(crate) fn divide_frame_ok(&mut self, cx: &mut AppletContext<'_>, spec: &DivideSpec) {
        let Some(mut panels) = doc::comic::panels(&cx.world.arena, spec.layer) else {
            return;
        };
        let Some(panel) = panels.get(spec.panel) else {
            return;
        };
        let pieces = divide_equally(
            panel,
            spec.across.round().max(1.0) as usize,
            spec.down.round().max(1.0) as usize,
            [spec.gap_x as f32, spec.gap_y as f32],
        );
        if pieces.len() < 2 {
            return;
        }
        let made = pieces.len();
        let Ok(source) = cx.world.arena.get_by_id(spec.layer) else {
            return;
        };
        let mut styles = style::read(source, panels.len());
        let original = styles[spec.panel];
        styles.splice(spec.panel..=spec.panel, std::iter::repeat_n(original, made));
        panels.splice(spec.panel..=spec.panel, pieces);
        let picked = (spec.panel..spec.panel + made).collect();
        let label = tr!("divide-frame-border-equally");
        self.set_frames(cx, spec.layer, panels, styles, &label, Some(picked));
    }

    /// Layer, Ruler/Frame, Combine Frames: the panels picked become one,
    /// the smallest convex panel holding them all, as one undo step.
    pub(crate) fn combine_frames(&mut self, cx: &mut AppletContext<'_>) {
        let Some((layer, picked)) = self.picked_panels(&cx.world.arena) else {
            return;
        };
        if picked.len() < 2 {
            cx.notify(tr!("pick-panels-to-combine"));
            return;
        }
        let Some(panels) = doc::comic::panels(&cx.world.arena, layer) else {
            return;
        };
        let Some((combined, at)) = combine_panels(&panels, &picked) else {
            return;
        };
        // The combined panel occupies the first picked panel's slot.
        let Ok(source) = cx.world.arena.get_by_id(layer) else {
            return;
        };
        let mut styles = style::read(source, panels.len());
        for &index in picked[1..].iter().rev() {
            styles.remove(index);
        }
        let label = tr!("combine-frames");
        self.set_frames(cx, layer, combined, styles, &label, Some(vec![at]));
    }

    /// Show the panels the Object tool picked.
    pub(crate) fn comic_overlay(
        &self,
        ui: &egui::Ui,
        viewport: egui::Rect,
        size: [u32; 2],
        cx: &AppletContext<'_>,
        theme: &sue_wm::Theme,
    ) {
        let Some(doc) = self.doc() else {
            return;
        };
        let view = doc.view;
        let screen = |p: [f32; 2]| view.to_screen(viewport, size, egui::pos2(p[0], p[1]));
        let painter = ui.painter().with_clip_rect(viewport);
        let stroke = egui::Stroke::new(theme.focus_stroke().width, theme.selection.to_opaque());
        let arena = &cx.world.arena;
        if self.toolbox.tool() == Tool::Operation && self.gesture.is_none() {
            self.balloon_handles(&painter, &screen, arena, theme);
        }
        if self.toolbox.tool() == crate::tools::Tool::Operation
            && self.on_comic_layer(arena)
            && let Some((layer, picked)) = self.picked_panels(arena)
            && self
                .comic_picked
                .as_ref()
                .is_some_and(|(on, _)| *on == layer)
            && let Some(panels) = doc::comic::panels(arena, layer)
        {
            for panel in picked.iter().filter_map(|index| panels.get(*index)) {
                let points: Vec<egui::Pos2> = panel.iter().map(|p| screen(*p)).collect();
                // Tinted as a selection is; a panel that is not convex
                // (a polyline frame) is outlined only, as a fill could
                // spill out of it.
                if is_convex(panel) {
                    painter.add(egui::Shape::convex_polygon(
                        points.clone(),
                        theme.selection.gamma_multiply(SELECTION_TINT),
                        egui::Stroke::NONE,
                    ));
                }
                painter.add(egui::Shape::closed_line(points, stroke));
                if picked.len() == 1
                    && self.toolbox.current().mode == 0
                    && self.toolbox.current().objects & crate::tools::PICKS_COMIC != 0
                    && self.focused_frame(arena) == Some(layer)
                {
                    edges::draw(
                        ui,
                        &painter,
                        panel,
                        screen,
                        self.grab_reach / view.zoom.max(0.01),
                        theme,
                        size,
                    );
                }
            }
        }
    }

    /// The Object tool let go: the moved panel or effect lines kept as one
    /// undo step.
    pub(crate) fn finish_comic_edit(&mut self, edit: ComicEdit, cx: &mut AppletContext<'_>) {
        match edit {
            ComicEdit::Boundary(change) => self.finish_boundary(*change, cx),
            ComicEdit::Balloon(drag) => self.finish_balloon_drag(drag, cx),
            ComicEdit::Panel {
                layer, base, now, ..
            } => {
                if now == base {
                    return;
                }
                self.redraw_frames(cx, layer, now, &tr!("edit-frame"));
            }
            ComicEdit::Effect {
                layer, base, now, ..
            } => {
                if now != base {
                    self.redraw_effect(cx, layer, &now);
                }
            }
        }
    }

    /// An effect line layer's settings.
    pub(crate) fn effect_of(arena: &Arena, layer: EntityId) -> Option<manga::EffectLines> {
        arena
            .get_by_id(layer)
            .ok()
            .filter(|entity| entity.class() == manga::EFFECT)?
            .property(manga::EFFECT_SPEC)
            .and_then(Value::as_str)
            .and_then(manga::EffectLines::decode)
    }

    /// Draws effect line layer `layer` again as `lines`, as one undo step.
    pub(crate) fn redraw_effect(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        lines: &manga::EffectLines,
    ) {
        let Some((_, [width, height], _)) = self.page(&cx.world.arena) else {
            return;
        };
        let pixels = lines.draw(width, height);
        self.redraw_layer(
            cx,
            layer,
            &tr!("edit-effect-lines"),
            manga::EFFECT_SPEC,
            lines.encode(),
            pixels,
        );
    }

    /// Layer, New Layer, Balloon: an empty balloon layer on top.
    pub(crate) fn add_balloon_layer(&mut self, cx: &mut AppletContext<'_>) {
        let Some((_, [width, height], _)) = self.page(&cx.world.arena) else {
            return;
        };
        let Ok(clear) = RasterTile2D::blank(width, height, PixelFormat::Rgba8) else {
            return;
        };
        let style = self.balloon_style(self.toolbox.of(Tool::Balloon));
        self.land_layer(cx, balloons::layer(clear, &[], 3.0, style));
        self.toolbox.pick(Tool::Balloon);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_divides_into_equal_panels_with_gutters_between() {
        let panel = manga::rectangle([0.0, 0.0], [220.0, 100.0]);
        let pieces = divide_equally(&panel, 3, 2, [20.0, 10.0]);
        assert_eq!(pieces.len(), 6);
        let near = |a: f32, b: f32| (a - b).abs() < 0.01;
        // Reading order: the first row left to right, then the second.
        for (index, piece) in pieces.iter().enumerate() {
            let b = bounds(piece);
            let (column, row) = ((index % 3) as f32, (index / 3) as f32);
            assert!(near(b[0], column * 80.0), "{index}: {b:?}");
            assert!(near(b[2] - b[0], 60.0), "{index}: {b:?}");
            assert!(near(b[1], row * 55.0), "{index}: {b:?}");
            assert!(near(b[3] - b[1], 45.0), "{index}: {b:?}");
        }
        // One by one is the panel itself.
        assert_eq!(divide_equally(&panel, 1, 1, [20.0, 10.0]), vec![panel]);
    }

    #[test]
    fn panels_combine_into_the_one_that_holds_them() {
        let panels = vec![
            manga::rectangle([0.0, 0.0], [100.0, 50.0]),
            manga::rectangle([0.0, 60.0], [45.0, 120.0]),
            manga::rectangle([55.0, 60.0], [100.0, 120.0]),
        ];
        let (combined, at) = combine_panels(&panels, &[1, 2]).unwrap();
        assert_eq!(combined.len(), 2);
        assert_eq!(at, 1);
        assert_eq!(bounds(&combined[1]), [0.0, 60.0, 100.0, 120.0]);
        assert_eq!(combined[1].len(), 4, "a rectangle again: {:?}", combined[1]);
        assert_eq!(combined[0], panels[0]);
        // One panel alone combines with nothing.
        assert!(combine_panels(&panels, &[0]).is_none());
    }

    #[test]
    fn convex_panels_are_told_from_others() {
        assert!(is_convex(&manga::rectangle([0.0, 0.0], [10.0, 5.0])));
        let notch = vec![
            [0.0, 0.0],
            [10.0, 0.0],
            [5.0, 3.0],
            [10.0, 10.0],
            [0.0, 10.0],
        ];
        assert!(!is_convex(&notch));
    }

    #[test]
    fn a_corner_snaps_to_the_default_border_within_reach() {
        let border = [50.0, 60.0, 450.0, 640.0];
        assert_eq!(snap_to_border([55.0, 300.0], border, 8.0), [50.0, 300.0]);
        assert_eq!(snap_to_border([445.0, 633.0], border, 8.0), [450.0, 640.0]);
        assert_eq!(snap_to_border([70.0, 300.0], border, 8.0), [70.0, 300.0]);
    }
}
