//! Dragging a pose never edits the scene. A hit and the eventual release
//! use the same fitting and the same canvas coordinates. The small ghost
//! texture lives only as long as the drag.

use std::sync::{Mutex, PoisonError};

use egui::{
    Align2, ColorImage, Context, CursorIcon, DragAndDrop, Painter, Pos2, Rect, Response,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2,
};
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};
use sue_model::picture::{self, LayerStyle};
use sue_wm::ui::{Density, Radius, Space, TextRole};
use sue_wm::{AppletContext, Theme};

use super::{marks, view::picture_quad};
use crate::figure::{self, Body, Kind, Pose};
use crate::studio::SuePaint;
use crate::{doc, three};

struct Drag {
    picture: EntityId,
    entry: EntityId,
    name: String,
    source: crate::materials::PoseMaterial,
    preview: Mutex<Option<Preview>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Automatic,
    Selected,
    New,
}

#[derive(PartialEq)]
struct Proposal {
    layer: Option<EntityId>,
    // Moving a key changes the evaluated camera. Reposing the target can
    // change its outline even when the incoming pose and camera stay put.
    target_revisions: Option<[u64; 2]>,
    target_actor: Option<crate::anim::motion::figure::Sample>,
    pose: Pose,
    body: Body,
    camera: three::View3D,
    size: [u32; 2],
}

struct Preview {
    proposal: Proposal,
    texture: TextureHandle,
    bounds: Rect,
}

impl Proposal {
    fn cached_preview<'a>(
        self,
        cache: &'a mut Option<Preview>,
        ctx: &Context,
        arena: &Arena,
    ) -> Option<&'a Preview> {
        if cache.as_ref().is_none_or(|p| p.proposal != self) {
            *cache = self.preview(ctx, arena);
        }
        cache.as_ref()
    }

    fn bounds(&self, tile: &RasterTile2D, shrink: u32) -> Option<Rect> {
        let bounds = crate::warp::bounds(tile.bytes()?, tile.width(), tile.height())?;
        let point = |x: u32, y: u32| {
            pos2(
                (x * shrink).min(self.size[0]) as f32,
                (y * shrink).min(self.size[1]) as f32,
            )
        };
        let [x0, y0, x1, y1] = bounds;
        Some(Rect::from_min_max(point(x0, y0), point(x1, y1)))
    }

    fn target_bounds(&self, arena: &Arena, camera: &three::View3D) -> Option<Rect> {
        let layer = self.layer?;
        let saved = doc::raster(arena, layer)?;
        if self.target_actor.is_none()
            && saved.format() == PixelFormat::Rgba8
            && self.camera == three::View3D::of(arena.get_by_id(layer).ok()?)
        {
            return self.bounds(saved, 1);
        }
        // The saved pixels show the static camera. Render the existing
        // pose on the ghost's small grid for the current frame instead.
        let buffers =
            three::buffers_at(arena, layer, camera, self.size, self.target_actor.as_ref())?;
        self.bounds(&three::draw(&buffers, camera)?, camera.shrink)
    }

    fn preview(self, ctx: &Context, arena: &Arena) -> Option<Preview> {
        // Keep the camera framing, including the model's placement, but
        // draw at most 384 x 384. Never allocate a document-sized preview.
        let shrink = self.size[0].max(self.size[1]).div_ceil(384).max(1);
        let camera = three::View3D {
            fast: true,
            shrink,
            line_width: self.camera.line_width / shrink as f32,
            ..self.camera
        };
        let buffers = figure::render(&self.pose, &self.body, &camera, self.size);
        let tile = three::draw(&buffers, &camera)?;
        let pixels = tile.bytes()?;
        let image = ColorImage::from_rgba_unmultiplied(
            [tile.width() as usize, tile.height() as usize],
            pixels,
        );
        let texture = ctx.load_texture("sue-pose-drop", image, TextureOptions::LINEAR);
        // Frame the original target, even when the new pose has a very
        // different silhouette. Frame the preview itself for a new layer.
        let bounds = self
            .target_bounds(arena, &camera)
            .or_else(|| self.bounds(&tile, shrink))?;
        Some(Preview {
            proposal: self,
            texture,
            bounds,
        })
    }

    fn commit(self, paint: &mut SuePaint, cx: &mut AppletContext<'_>, name: &str) -> bool {
        let Some(layer) = self.layer else {
            let model = figure::new_of(name, self.body.kind)
                .with_property(figure::POSE, self.pose.to_text());
            return paint.add_3d_layer(cx, name, model);
        };
        let arena = &cx.world.arena;
        let Some(current) = paint.figure_now(arena, layer) else {
            return false;
        };
        if self.pose != current.pose {
            let Some(edit) = paint.pose_edit(arena, layer, &self.pose, name) else {
                cx.fail(tr!("cannot-draw-the-model"));
                return false;
            };
            if !SuePaint::apply(cx, edit) {
                return false;
            }
        }
        if paint.layer() != Some(layer) {
            paint.figure_joint = None;
        }
        paint.pick_layers(&cx.world.arena, &[layer], crate::select::Op::Replace);
        true
    }
}

impl Drag {
    fn compatible(&self, arena: &Arena, layer: EntityId) -> bool {
        let Some(model) = figure::of_layer(arena, layer).and_then(|id| arena.get_by_id(id).ok())
        else {
            return false;
        };
        let body = Body::of(model);
        self.source.kind == body.kind
            || self.source.kind == Kind::Hand && body.kind == Kind::Body
            || self.source.kind == Kind::Body
                && body.kind == Kind::Imported
                && crate::model3d::is_vrm_humanoid(body.rig)
    }

    fn proposal(
        &self,
        paint: &SuePaint,
        arena: &Arena,
        size: [u32; 2],
        point: Pos2,
        reach: i64,
        choice: Choice,
    ) -> Option<Proposal> {
        let frame = paint.frame_view(arena);
        let shown = |id| {
            frame.as_ref().is_none_or(|view| {
                !view.hidden.contains(&id) && view.opacity_of(id).is_none_or(|opacity| opacity > 0.)
            })
        };
        let hit = |pad: i64| {
            let [x, y] = [point.x, point.y].map(|v| v.floor() as i64);
            // The compositor respects masks, clipping, hidden folders,
            // layer offsets and the currently exposed cel. Prefer a
            // direct hit to any near miss, then the topmost match.
            paint
                .layers_painted_in(
                    arena,
                    [[x - pad, y - pad], [x + pad, y + pad]],
                    Default::default(),
                )
                .into_iter()
                .filter(|&layer| self.compatible(arena, layer))
                // A standalone hand has first claim on a hand pose.
                .min_by_key(|&layer| {
                    figure::of_layer(arena, layer)
                        .and_then(|model| arena.get_by_id(model).ok())
                        .is_none_or(|model| Body::of(model).kind != self.source.kind)
                })
        };
        let selected = paint.layer().filter(|&id| self.compatible(arena, id));
        let layer = match choice {
            Choice::New => None,
            Choice::Selected => Some(selected?),
            Choice::Automatic => hit(0).or_else(|| hit(reach)).or_else(|| {
                // A hand pose beside the selected body still closes its hands.
                selected.filter(|&id| {
                    self.source.kind == Kind::Hand
                        && figure::of_layer(arena, id)
                            .and_then(|model| arena.get_by_id(model).ok())
                            .is_some_and(|model| Body::of(model).kind == Kind::Body)
                })
            }),
        };
        if let Some(layer) = layer {
            // A locked figure is never a reason to silently create a new one.
            if !three::scene::editable(arena, layer)
                || !shown(layer)
                || !doc::folders_around(arena, layer).into_iter().all(shown)
            {
                return None;
            }
            let model = arena.get_by_id(figure::of_layer(arena, layer)?).ok()?;
            let raster = doc::raster(arena, layer)?;
            let target_actor = frame.as_ref().and_then(|v| v.figure(layer)).cloned();
            let mut body = Body::of(model);
            if let Some(current) = &target_actor {
                body.place = current.place;
            }
            // A hand pose let go on one hand is for that hand.
            let hand = (choice == Choice::Automatic && self.source.kind == Kind::Hand)
                .then(|| {
                    let [a, b, c, d, x, y] = frame
                        .as_ref()
                        .and_then(|view| view.warp(arena, layer))
                        .unwrap_or([1., 0., 0., 1., 0., 0.]);
                    let offset = LayerStyle::of(arena.get_by_id(layer).ok()?).offset;
                    let at = [
                        a * point.x + b * point.y + x - offset[0] as f32,
                        c * point.x + d * point.y + y - offset[1] as f32,
                    ];
                    paint.hand_under(arena, layer, at, reach as f32)
                })
                .flatten();
            return Some(Proposal {
                target_actor,
                layer: Some(layer),
                target_revisions: Some([arena.get_by_id(layer).ok()?.revision(), model.revision()]),
                pose: paint.fitted_material_pose(arena, layer, &self.source, hand)?,
                body,
                camera: paint.view3d_now(arena, layer)?,
                size: [raster.width(), raster.height()],
            });
        }
        // A registered imported pose needs the model it belongs to.
        if self.source.kind == Kind::Imported {
            return None;
        }
        if let Some(id) = paint.layer() {
            let folders = doc::folders_around(arena, id);
            for parent in folders
                .into_iter()
                .chain(doc::is_folder(arena, id).then_some(id))
            {
                let entity = arena.get_by_id(parent).ok()?;
                let style = LayerStyle::of(entity);
                if !shown(parent)
                    || !style.visible
                    || style.opacity <= 0.
                    || picture::is_locked(entity)
                {
                    return None;
                }
            }
        }
        Some(Proposal {
            layer: None,
            target_revisions: None,
            target_actor: None,
            pose: self.source.pose.clone(),
            body: Body {
                kind: self.source.kind,
                ground: self.source.kind == Kind::Body,
                ..Body::default()
            },
            camera: three::figure_view(self.source.kind),
            size,
        })
    }
}

impl Preview {
    fn paint(
        &self,
        paint: &SuePaint,
        arena: &Arena,
        painter: &Painter,
        size: [u32; 2],
        theme: &Theme,
    ) {
        let Some(view) = paint.doc().map(|doc| doc.view) else {
            return;
        };
        let viewport = paint.viewport;
        let target = self.proposal.layer;
        let offset = target
            .and_then(|id| arena.get_by_id(id).ok())
            .map_or([0; 2], |e| LayerStyle::of(e).offset);
        let warp = target
            .and_then(|layer| paint.frame_view(arena)?.warp(arena, layer))
            .unwrap_or([1., 0., 0., 1., 0., 0.]);
        let screen = |p: Pos2| {
            let [a, b, c, d, x, y] = warp;
            let x = p.x + offset[0] as f32 - x;
            let y = p.y + offset[1] as f32 - y;
            let det = a * d - b * c;
            view.to_screen(
                viewport,
                size,
                pos2((d * x - b * y) / det, (a * y - c * x) / det),
            )
        };
        let [w, h] = self.proposal.size.map(|v| v as f32);
        let corners = [Pos2::ZERO, pos2(w, 0.), pos2(w, h), pos2(0., h)].map(screen);
        if corners.iter().all(|p| p.is_finite()) {
            painter.add(picture_quad(self.texture.id(), corners, 0.72));
            let rect = self.bounds;
            let frame = [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ]
            .map(screen);
            marks::guide(painter, frame.to_vec(), true, theme);
        }
    }
}

impl SuePaint {
    pub(crate) fn dropping_pose(ctx: &Context) -> bool {
        DragAndDrop::payload::<Drag>(ctx).is_some()
    }

    pub(crate) fn start_pose_drop(
        ctx: &Context,
        picture: EntityId,
        entry: &crate::materials::Entry,
        cx: &mut AppletContext<'_>,
    ) {
        if let Some(source) = crate::materials::pose_material(&entry.material) {
            DragAndDrop::set_payload(
                ctx,
                Drag {
                    picture,
                    entry: entry.id,
                    name: crate::localize(&entry.material.name),
                    source,
                    preview: Mutex::default(),
                },
            );
        } else {
            cx.fail(tr!("cannot-read-the-material", name = entry.material.name));
        }
    }

    pub(super) fn pose_drop_ui(
        &mut self,
        ui: &Ui,
        response: &Response,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let Some(drag) = DragAndDrop::payload::<Drag>(ui.ctx()) else {
            return;
        };
        let (cancel, released, at, modifiers) = ui.input(|i| {
            (
                !i.focused
                    || !(i.pointer.primary_down() || i.pointer.primary_released())
                    || i.pointer.secondary_pressed()
                    || i.key_pressed(egui::Key::Escape)
                    || i.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::Touch {
                                phase: egui::TouchPhase::Cancel,
                                ..
                            }
                        )
                    }),
                i.pointer.primary_released(),
                i.pointer.interact_pos(),
                i.modifiers,
            )
        });
        if cancel {
            DragAndDrop::clear_payload(ui.ctx());
            return;
        }
        if self.picture() != Some(drag.picture)
            || !response.contains_pointer()
            || !response.enabled()
            || self.gesture.is_some()
            || self.transform.is_some()
        {
            return;
        }
        let viewport = response.rect;
        let Some(at) = at.filter(|p| {
            viewport.contains(*p) && !sue_wm::cover::covered(ui.ctx(), ui.layer_id(), *p)
        }) else {
            return;
        };
        let Some(view) = self.doc().map(|doc| doc.view) else {
            return;
        };
        let point = view.to_picture(viewport, size, at);
        let painter = ui.painter().with_clip_rect(viewport);
        let touch = sue_wm::widgets::is_touch(ui.ctx());
        let zones = drop_zones(viewport, theme, touch);
        let zone = zones.iter().find(|(_, rect, _)| rect.contains(at));
        let choice = if let Some((choice, _, _)) = zone {
            *choice
        } else if modifiers.shift {
            Choice::New
        } else if modifiers.alt {
            Choice::Selected
        } else {
            Choice::Automatic
        };
        let reach = (marks::grab_reach(Density::of(ui)) / view.zoom)
            .ceil()
            .clamp(1., 32.) as i64;
        let arena = &cx.world.arena;
        let on_page =
            (0.0..size[0] as f32).contains(&point.x) && (0.0..size[1] as f32).contains(&point.y);
        let proposal = if zone.is_some() || on_page {
            drag.proposal(self, arena, size, point, reach, choice)
        } else {
            None
        };
        if released {
            DragAndDrop::clear_payload(ui.ctx());
            if let Some(proposal) = proposal
                && proposal.commit(self, cx, &drag.name)
            {
                self.mark_material_used(cx, drag.entry);
            }
            return;
        }
        let (label, detail) = if let Some(proposal) = proposal {
            let feedback = if let Some(id) = proposal.layer {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                (
                    tr!("pose-drop-apply"),
                    arena.get_by_id(id).ok().map(|e| e.name()),
                )
            } else {
                ui.ctx().set_cursor_icon(CursorIcon::Copy);
                (tr!("pose-drop-add"), Some(drag.name.as_str()))
            };
            let mut cache = drag.preview.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(preview) = proposal.cached_preview(&mut cache, ui.ctx(), arena) {
                preview.paint(self, arena, &painter, size, theme);
            }
            feedback
        } else {
            ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
            (tr!("pose-drop-unavailable"), None)
        };
        for (action, rect, text) in zones {
            let stroke = if choice == action && detail.is_some() {
                theme.focus_stroke()
            } else {
                theme.hairline()
            };
            painter.rect(
                rect,
                theme.corner(Radius::Sm),
                theme.panel,
                stroke,
                StrokeKind::Inside,
            );
            painter.with_clip_rect(rect).text(
                rect.center(),
                Align2::CENTER_CENTER,
                text,
                theme.text_font(TextRole::Caption),
                theme.text,
            );
        }
        badge(&painter, at, &label, detail, theme);
    }
}

fn drop_zones(viewport: Rect, theme: &Theme, touch: bool) -> [(Choice, Rect, String); 2] {
    let gap = theme.space(Space::P8);
    let width = ((viewport.width() - gap * 3.) * 0.5).clamp(0., theme.space(Space::P48) * 3.);
    let height = if touch {
        Density::Touch.min_hit()
    } else {
        Density::Regular.row()
    };
    let center = viewport.center_bottom() - Vec2::Y * (gap + height * 0.5);
    let panel = |sign: f32| {
        Rect::from_center_size(
            center + Vec2::X * (sign * (width + gap) * 0.5),
            vec2(width, height),
        )
    };
    [
        (
            Choice::Selected,
            panel(-1.),
            if touch {
                tr!("pose-drop-selected")
            } else {
                tr!("pose-drop-selected-key")
            },
        ),
        (
            Choice::New,
            panel(1.),
            if touch {
                tr!("pose-drop-add")
            } else {
                tr!("pose-drop-add-key")
            },
        ),
    ]
}

fn badge(painter: &Painter, at: Pos2, text: &str, detail: Option<&str>, theme: &Theme) {
    let gap = theme.space(Space::P12);
    let pad = vec2(theme.space(Space::P8), theme.space(Space::P4));
    let galley = painter.layout_no_wrap(
        text.to_owned(),
        theme.text_font(TextRole::BodyStrong),
        theme.text,
    );
    let area = painter.clip_rect();
    let detail = detail.map(|name| {
        painter.layout_no_wrap(
            name.to_owned(),
            theme.text_font(TextRole::Caption),
            theme.text_muted(),
        )
    });
    let mut size = galley.size() + pad * 2.;
    if let Some(detail) = &detail {
        size.x = size
            .x
            .max(detail.size().x + 2. * pad.x)
            .min(theme.space(Space::P48) * 5.)
            .min(area.width());
        size.y += detail.size().y;
    }
    let x = if at.x + gap + size.x > area.right() {
        at.x - gap - size.x
    } else {
        at.x + gap
    };
    let y = if at.y - gap - size.y < area.top() {
        at.y + gap
    } else {
        at.y - gap - size.y
    };
    let rect = Rect::from_min_size(pos2(x.max(area.left()), y), size);
    painter.rect(
        rect,
        theme.corner(Radius::Sm),
        theme.panel,
        theme.focus_stroke(),
        StrokeKind::Inside,
    );
    if let Some(detail) = detail {
        painter.with_clip_rect(rect.shrink2(pad)).galley(
            rect.min + pad + Vec2::Y * galley.size().y,
            detail,
            theme.text_muted(),
        );
    }
    painter.galley(rect.min + pad, galley, theme.text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{anim, materials};
    use sue_core::{Rate, ReversibleTransaction, Time};

    #[test]
    fn a_hand_pose_let_go_on_one_hand_poses_that_hand_alone() {
        let mut arena = Arena::new();
        let size = [900, 900];
        let (mut create, picture) = doc::create(&doc::NewPicture {
            width: size[0],
            height: size[1],
            ..Default::default()
        })
        .unwrap();
        create.apply(&mut arena).unwrap();
        let model = figure::new_model("Figure");
        let (mut add, layer) = three::new_layer(&arena, picture, None, "Figure", model).unwrap();
        add.apply(&mut arena).unwrap();
        let mut paint = SuePaint::default();
        paint.sync_docs(&arena);
        paint.doc_mut().unwrap().layer = Some(layer);
        let kinds = materials::MaterialKinds::builtin().scan(None);
        let find = |name: &str| {
            let material = kinds.iter().find(|m| m.name == name).unwrap();
            materials::pose_material(material).unwrap()
        };
        // Arms out, so both hands show well apart.
        figure::set_pose(&arena, layer, &find("T-pose").pose, "T-pose")
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let drag = Drag {
            picture,
            entry: EntityId::from_u128(1),
            name: "Fist".to_owned(),
            source: find("Fist"),
            preview: Mutex::default(),
        };
        let sight = paint.figure_sight(&arena, layer).unwrap();
        let before = sight.pose.clone();
        let hands = [figure::Side::Left, figure::Side::Right].map(|side| {
            (0..before.0.len())
                .filter(|joint| {
                    figure::pose_part(&sight.body, *joint) == Some(figure::PosePart::Hand(side))
                })
                .collect::<Vec<_>>()
        });
        let places = figure::solve(&before, &sight.body);
        let changed = |at: Pos2, choice: Choice| {
            let pose = drag
                .proposal(&paint, &arena, size, at, 4, choice)
                .unwrap()
                .pose;
            hands
                .each_ref()
                .map(|hand| hand.iter().any(|joint| pose.0[*joint] != before.0[*joint]))
        };
        for (side, hand) in hands.iter().enumerate() {
            // The middle finger's knuckle.
            let [x, y] = sight.lens.project(places[hand[7]].0).unwrap();
            let mut only = [false; 2];
            only[side] = true;
            assert_eq!(changed(pos2(x, y), Choice::Automatic), only, "hand {side}");
            assert_eq!(changed(pos2(x, y), Choice::Selected), [true; 2]);
        }
        // On the chest it closes both, as before.
        let [x, y] = sight.lens.project(places[2].0).unwrap();
        assert_eq!(changed(pos2(x, y), Choice::Automatic), [true; 2]);
    }

    #[test]
    fn pose_drop_outline_follows_the_keyed_target_and_reuses_a_held_preview() {
        let mut arena = Arena::new();
        let size = [576, 224];
        let (mut create, picture) = doc::create(&doc::NewPicture {
            width: size[0],
            height: size[1],
            ..Default::default()
        })
        .unwrap();
        create.apply(&mut arena).unwrap();
        let model = figure::new_model("Figure");
        let (mut add, layer) = three::new_layer(&arena, picture, None, "Figure", model).unwrap();
        add.apply(&mut arena).unwrap();
        anim::new_timeline(&arena, picture, 12, 24)
            .apply(&mut arena)
            .unwrap();
        let panned = three::View3D {
            pan: [1.9, 0.],
            ..three::View3D::of(arena.get_by_id(layer).unwrap())
        };
        anim::motion::key_camera(
            &arena,
            layer,
            Time::from_frames(8, Rate::new(12, 1)),
            &panned,
            anim::motion::Ease::Linear,
        )
        .apply(&mut arena)
        .unwrap();
        let mut paint = SuePaint::default();
        paint.sync_docs(&arena);
        paint.timeline_on = true;
        paint.doc_mut().unwrap().layer = Some(layer);
        let material = materials::MaterialKinds::builtin()
            .scan(None)
            .into_iter()
            .find(|m| m.name == "T-pose")
            .unwrap();
        let drag = Drag {
            picture,
            entry: EntityId::from_u128(1),
            source: materials::pose_material(&material).unwrap(),
            name: material.name,
            preview: Mutex::default(),
        };
        let ctx = Context::default();
        let hover = |paint: &SuePaint, arena: &Arena| {
            let proposal = drag
                .proposal(paint, arena, size, Pos2::ZERO, 1, Choice::Selected)
                .unwrap();
            let mut cache = drag.preview.lock().unwrap();
            let preview = proposal.cached_preview(&mut cache, &ctx, arena).unwrap();
            assert_eq!(preview.texture.size(), [288, 112]);
            (preview.texture.id(), preview.bounds)
        };
        let revision = arena.revision();
        let saved = hover(&paint, &arena);
        paint.doc_mut().unwrap().frame = 8;
        let keyed = hover(&paint, &arena);
        assert_ne!(saved.0, keyed.0);
        assert!(keyed.1.left() > saved.1.right());
        assert_eq!(hover(&paint, &arena), keyed);
        assert_eq!(arena.revision(), revision);

        // The incoming T-pose stays the same, but the target now has
        // both arms out too. Recompute its frame even at the same key.
        figure::set_pose(&arena, layer, &drag.source.pose, "T-pose")
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let changed = hover(&paint, &arena);
        assert_ne!(keyed.0, changed.0);
        assert!(changed.1.width() > keyed.1.width());
    }
}
