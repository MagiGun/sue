//! Pose library, partial application, mirroring and motion files.
//! Every preview is evaluated from the original pose. No temporary
//! writes to the figure, camera, art or undo history.

use super::{Dialog, Footer};
use crate::anim::{self, motion::figure as actor};
use crate::figure::bvh::Sequence;
use crate::figure::{self, Body, Kind, MirrorParts, Pose, PosePart, Side};
use crate::scan::Target;
use crate::studio::SuePaint;
use std::path::{Path, PathBuf};
use sue_core::{Arena, Rate, Time};
use sue_wm::{AppletContext, FilePick, ShellRequest};

mod gallery;
mod motion;
mod preview;
mod source;
#[cfg(test)]
mod tests;

use motion::Motion;
use preview::{Cache, Ticket};
use source::Entry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Body,
    Hands,
    Head,
    Saved,
    Mirror,
}

impl Group {
    fn label(self) -> String {
        match self {
            Self::Body => tr!("pose-lib-body"),
            Self::Hands => tr!("pose-lib-hands"),
            Self::Head => tr!("pose-lib-head-tab"),
            Self::Saved => tr!("pose-lib-saved"),
            Self::Mirror => tr!("pose-lib-mirror"),
        }
    }

    fn preset(self) -> Option<Kind> {
        match self {
            Self::Body => Some(Kind::Body),
            Self::Hands => Some(Kind::Hand),
            Self::Head => Some(Kind::Head),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Library {
    binding: Target,
    body: Body,
    base: Pose,
    pins: Vec<usize>,
    keep: bool,
    entries: Vec<Entry>,
    folder: Option<PathBuf>,
    saved: Option<Vec<Entry>>,
    saving: Option<Ticket<Vec<Entry>>>,
    groups: Vec<Group>,
    group: Group,
    search: String,
    selected: Option<usize>,
    part: PosePart,
    picked: Option<PosePart>,
    amount: f64,
    mirror: MirrorParts,
    from: Option<Side>,
    motion: Option<Motion>,
    cache: Cache,
    angles: [f32; 2],
    revision: u64,
    result: Option<Pose>,
}

pub(crate) fn accepts_motion(body: &Body) -> bool {
    body.kind == Kind::Body
        || (body.kind == Kind::Imported && crate::model3d::is_vrm_humanoid(body.rig))
}

impl Library {
    fn new(
        paint: &SuePaint,
        arena: &Arena,
        folder: Option<PathBuf>,
        mut motion: Option<Motion>,
    ) -> Option<Self> {
        let target = Target::current(paint, arena)?;
        let sample = paint.figure_now(arena, target.layer)?;
        let entity = arena.get_by_id(target.model).ok()?;
        let body = Body {
            place: sample.place,
            ..Body::of(entity)
        };
        if motion.is_some() && !accepts_motion(&body) {
            return None;
        }
        if let Some(motion) = &mut motion {
            motion.timed =
                paint.timeline_time_3d(arena).is_some() && actor::editable(arena, target.layer);
        }
        let source = if body.kind == Kind::Imported {
            use crate::three::paint::RenderSource;
            if !RenderSource::within_budget(entity, [360, 400]) {
                return None;
            }
            Some(RenderSource::capture(arena, entity)?)
        } else {
            None
        };
        let groups = match body.kind {
            Kind::Body => vec![
                Group::Body,
                Group::Hands,
                Group::Head,
                Group::Saved,
                Group::Mirror,
            ],
            Kind::Head => vec![Group::Head, Group::Saved],
            Kind::Hand => vec![Group::Hands, Group::Saved],
            Kind::Imported => vec![Group::Body, Group::Saved, Group::Mirror],
        };
        let group = groups[0];
        let entries = if motion.is_some() {
            Vec::new()
        } else {
            source::presets(&body, group.preset()?)
        };
        let picked = paint
            .figure_joint
            .filter(|_| paint.layer() == Some(target.layer))
            .and_then(|id| figure::pose_part(&body, id));
        Some(Self {
            binding: target,
            body,
            base: sample.pose,
            pins: figure::pins_of(entity),
            keep: body.limits_enabled(paint.figure_limits),
            groups,
            group,
            entries,
            folder,
            saved: None,
            saving: None,
            search: String::new(),
            selected: None,
            amount: 100.,
            part: PosePart::All,
            picked,
            mirror: MirrorParts::default(),
            from: Some(Side::Left),
            motion,
            cache: Cache::from_source(source),
            angles: preview::default_angles(body.kind),
            revision: 0,
            result: None,
        })
    }

    fn valid(&self, paint: &SuePaint, arena: &Arena) -> bool {
        self.binding.valid(paint, arena)
            && paint
                .figure_now(arena, self.binding.layer)
                .is_some_and(|sample| sample.pose == self.base && sample.place == self.body.place)
    }

    fn select_group(&mut self, group: Group) {
        self.selected = None;
        self.search.clear();
        self.group = group;
        self.part = match (group, self.picked) {
            (Group::Hands, Some(PosePart::Hand(side) | PosePart::Arm(side))) => {
                PosePart::Hand(side)
            }
            (Group::Head, _) => PosePart::Head,
            _ => PosePart::All,
        };
        self.entries = if let Some(kind) = group.preset() {
            source::presets(&self.body, kind)
        } else if group == Group::Saved {
            if self.saved.is_none()
                && self.saving.is_none()
                && let Some(folder) = self.folder.clone()
                && preview::pool().threads() != 0
            {
                let kind = self.body.kind;
                self.saving = Some(Ticket::new(
                    preview::pool().spawn("saved-poses", move |job| {
                        Ok(source::saved(&folder, kind, || job.is_cancelled()))
                    }),
                ));
            }
            self.saved.clone().unwrap_or_default()
        } else {
            Vec::new()
        };
    }

    /// The figure as `clip` has it at `frame`, in the chosen part and
    /// strength.
    fn moved(&self, clip: &Sequence, frame: usize) -> Option<Pose> {
        let pose = if self.body.kind == Kind::Imported {
            let source = Body::default();
            clip.sample(frame, &source.standing(), &source, false)?
        } else {
            clip.sample(frame, &self.base, &self.body, false)?
        };
        let raw = figure::applied_part(
            &self.base,
            &self.body,
            &pose,
            Kind::Body,
            self.part,
            &[],
            false,
        )?;
        Some(self.mixed(&raw))
    }

    fn mixed(&self, raw: &Pose) -> Pose {
        figure::blended_pose(
            &self.base,
            &self.body,
            raw,
            self.amount as f32 / 100.,
            &self.pins,
            self.keep,
        )
    }

    /// The whole motion from `start` on, a pose for each frame of the
    /// timeline until either ends.
    fn along(&self, start: u32, length: u32, rate: Rate) -> Option<Vec<(Time, actor::Sample)>> {
        let motion = self.motion.as_ref()?;
        let clip = motion.clip.as_ref()?;
        // Another rig walks as far as a drawing figure of its size.
        let walker = Body {
            place: self.body.place,
            ..if self.body.kind == Kind::Imported {
                Body::default()
            } else {
                self.body
            }
        };
        let time = |frame: u32| Time::from_frames(i64::from(frame), rate);
        let last = clip.duration() - clip.frame_time() / 2.;
        (0..length.saturating_sub(start))
            .map(|frame| (time(start + frame), time(frame).seconds()))
            .take_while(|(_, second)| *second < last)
            .map(|(time, second)| {
                let frame = clip.frame_at(second);
                let mut place = self.body.place;
                if motion.travel
                    && let Some(by) = clip.root_delta(frame, &walker)
                {
                    for (to, by) in place.position.iter_mut().zip(by) {
                        *to += by;
                    }
                }
                let pose = self.moved(clip, frame)?;
                Some((time, actor::Sample { pose, place }))
            })
            .collect()
    }

    fn target(&self) -> Option<Pose> {
        let raw = if let Some(motion) = &self.motion {
            return self.moved(motion.clip.as_ref()?, motion.frame);
        } else if self.group == Group::Mirror {
            figure::mirrored_parts(&self.base, &self.body, self.from, self.mirror, &[], false)?
        } else {
            let entry = self.entries.get(self.selected?)?;
            figure::applied_part(
                &self.base,
                &self.body,
                &entry.pose,
                entry.kind,
                self.part,
                &[],
                false,
            )?
        };
        Some(self.mixed(&raw))
    }

    fn changed(&self) -> bool {
        self.result.as_ref().is_some_and(|pose| *pose != self.base)
            && !self.motion.as_ref().is_some_and(Motion::playing)
            && self.cache.shows(self.revision)
    }

    pub(super) fn footer(&self) -> Footer {
        Footer {
            accept: self.changed().then(|| tr!("pose-lib-apply")),
            cancel: Some(tr!("cancel")),
            ..Footer::default()
        }
    }

    pub(super) fn title(&self) -> String {
        if self.motion.is_some() {
            tr!("pose-lib-motion")
        } else {
            tr!("pose-lib-title")
        }
    }
}

impl SuePaint {
    pub(crate) fn open_poses(&mut self, cx: &mut AppletContext<'_>) {
        self.finish_drag_3d(cx);
        let folder = crate::materials::location(cx);
        if let Some(library) = Library::new(self, &cx.world.arena, folder, None) {
            if let Some(doc) = self.doc_mut() {
                doc.playing = None;
            }
            self.dialog = Some(Dialog::Poses(Box::new(library)));
        } else {
            cx.notify(tr!("pose-lib-target"));
        }
    }

    pub(crate) fn pick_bvh(&mut self, cx: &mut AppletContext<'_>) {
        self.finish_drag_3d(cx);
        self.bvh_target = None;
        let Some(target) = Target::current(self, &cx.world.arena) else {
            cx.notify(tr!("pose-lib-motion-target"));
            return;
        };
        if !cx
            .world
            .arena
            .get_by_id(target.model)
            .is_ok_and(|entity| accepts_motion(&Body::of(entity)))
        {
            cx.notify(tr!("pose-lib-motion-target"));
            return;
        }
        self.bvh_target = Some(target);
        let start = self
            .last_dir
            .clone()
            .or_else(|| cx.catalog.folders.get("home").cloned());
        cx.request(ShellRequest::PickFile(
            FilePick::open(
                Some(sue_wm::AppletId::new(crate::ID).expect("a valid id")),
                "figure-bvh",
                &tr!("pose-lib-motion"),
            )
            .extensions(&["bvh", "fbx"])
            .starting_in(start),
        ));
    }

    pub(crate) fn bvh_picked(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some(target) = self.bvh_target.take() else {
            return;
        };
        if !target.valid(self, &cx.world.arena) {
            cx.notify(tr!("pose-lib-changed"));
            return;
        }
        if let Some(library) = Library::new(self, &cx.world.arena, None, Some(Motion::open(path))) {
            self.dialog = Some(Dialog::Poses(Box::new(library)));
        } else {
            cx.notify(tr!("pose-lib-motion-target"));
        }
    }

    pub(super) fn use_pose_library(&mut self, cx: &mut AppletContext<'_>, library: Library) {
        if !library.valid(self, &cx.world.arena) {
            cx.notify(tr!("pose-lib-changed"));
            return;
        }
        if library.motion.as_ref().is_some_and(|motion| motion.put) {
            return self.put_motion(cx, &library);
        }
        if !library.changed() {
            return;
        }
        let Some(pose) = library.result else { return };
        let Some(edit) = self.pose_edit(
            &cx.world.arena,
            library.binding.layer,
            &pose,
            &tr!("pose-lib-apply"),
        ) else {
            cx.fail(tr!("cannot-draw-the-model"));
            return;
        };
        Self::apply(cx, edit);
    }

    /// Keys the figure frame by frame from the shown one on.
    fn put_motion(&mut self, cx: &mut AppletContext<'_>, library: &Library) {
        let arena = &cx.world.arena;
        let layer = library.binding.layer;
        let edit = self.doc().and_then(|doc| {
            let rate = anim::timeline(arena, doc.picture)?.rate;
            let samples = library.along(doc.frame, anim::length(arena, doc.picture), rate)?;
            let edit = actor::key_all(arena, layer, &samples)?;
            Some(anim::setup::with_layer_track(
                arena,
                doc.picture,
                layer,
                edit,
            ))
        });
        let Some(edit) = edit else {
            return cx.fail(tr!("figure-key-protected"));
        };
        if let Some(doc) = self.doc_mut() {
            doc.playing = None;
        }
        if Self::apply(cx, edit) {
            self.panels.timeline = true;
        }
    }
}
