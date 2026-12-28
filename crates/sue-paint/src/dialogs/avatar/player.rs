//! One export at a time. Move cached textures into the job and give
//! them back with its result. Cancelling the dialog drops the result.
use super::controls::choice;
use super::*;
use std::{sync::OnceLock, time::Duration};
use sue_core::{JobHandle, JobPool};
use sue_picture::avatar::{Item, VrmUser, inp, live::Live};
use sue_wm::ui;

#[derive(Clone, Default)]
pub(super) struct Output {
    format: Format,
    edge: usize,
    item_edge: usize,
    expressions: bool,
    inochi: inp::Options,
    vrm: sue_picture::avatar::VrmOptions,
}

pub(super) enum Product {
    File(Vec<u8>),
    Source(Live),
}
type Encoded = (Studio, Result<Product, String>);

fn jobs() -> &'static JobPool {
    static JOBS: OnceLock<JobPool> = OnceLock::new();
    JOBS.get_or_init(|| JobPool::new(1))
}
pub(super) enum Pending {
    Worker(Box<JobHandle<Encoded>>),
    // A no-thread platform yields after each PNG. Never retain a whole
    // animation as uncompressed RGBA frames.
    Local(Box<(Option<Studio>, Item)>),
}
impl Pending {
    fn progress(&self) -> f32 {
        match self {
            Self::Worker(handle) => handle.progress(),
            Self::Local(item) => item.1.progress(),
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if let Self::Worker(handle) = self {
            handle.cancel();
        }
    }
}

const LIMITS: [u32; 6] = [0, 2048, 1536, 1024, 768, 512];
const ITEM_LIMITS: [u32; 5] = [0, 768, 384, 256, 128];
impl Output {
    fn edge(&self) -> u32 {
        if self.format.sequence() {
            ITEM_LIMITS[self.item_edge]
        } else {
            LIMITS[self.edge]
        }
    }
}

impl Review {
    pub(super) fn start_export(&mut self, ui: &Ui, source: bool) {
        let receiver = if source {
            self.broadcast.port()
        } else {
            Ok(None)
        };
        let Some(mut studio) = self.cache.studio.take() else {
            return;
        };
        let queue = jobs();
        let rig = Arc::clone(&self.rig);
        let out = self.output.clone();
        self.message = None;
        self.cache.job = Some(if out.format.sequence() && queue.threads() == 0 {
            let item = match Item::start(&studio, &rig, out.format, out.edge()) {
                Ok(item) => item,
                Err(message) => {
                    self.cache.studio = Some(studio);
                    self.message = Some(message);
                    return;
                }
            };
            Pending::Local(Box::new((Some(studio), item)))
        } else {
            Pending::Worker(Box::new(queue.spawn("paint-avatar", move |job| {
                if job.is_cancelled() {
                    return Err(tr!("avatar-export-failed"));
                }
                if source {
                    let result = receiver.and_then(|port| {
                        if job.is_cancelled() {
                            return Err(tr!("avatar-export-failed"));
                        }
                        Live::start(&mut studio, &rig, port).map(Product::Source)
                    });
                    return Ok((studio, result));
                }
                let bytes = if out.format.sequence() {
                    Item::start(&studio, &rig, out.format, out.edge()).and_then(|item| {
                        item.encode(&studio, |progress| {
                            job.set_progress(progress);
                            !job.is_cancelled()
                        })
                    })
                } else if out.format == Format::Inochi {
                    inp::session(&studio, &rig, out.inochi)
                } else if out.format == Format::Vrm {
                    studio.vrm(&rig, &out.vrm).map(|file| file.bytes)
                } else {
                    studio.export(&rig, out.format, out.edge(), out.expressions)
                };
                Ok((studio, bytes.map(Product::File)))
            })))
        });
        ui.ctx().request_repaint();
    }

    pub(super) fn finished(&mut self, ui: &mut Ui, theme: &Theme) -> Option<(Vec<u8>, Format)> {
        let mut pending = self.cache.job.take()?;
        let local = matches!(pending, Pending::Local(_));
        let outcome = match &mut pending {
            Pending::Worker(handle) => handle.try_take().map(|result| {
                result
                    .map(|(studio, bytes)| {
                        self.cache.studio = Some(studio);
                        bytes
                    })
                    .unwrap_or_else(|_| {
                        self.cache.dirty = true;
                        Err(tr!("avatar-export-failed"))
                    })
            }),
            Pending::Local(state) => {
                let (studio, item) = &mut **state;
                let bytes = item
                    .advance(studio.as_ref()?)
                    .map(|bytes| bytes.map(Product::File))
                    .transpose();
                if bytes.is_some() {
                    self.cache.studio = studio.take();
                }
                bytes
            }
        };
        let Some(result) = outcome else {
            let message = if self.output.format.sequence() {
                let frames = self.rig.take.frames();
                let frame = ((pending.progress() * frames as f32).round() as u32 + 1).min(frames);
                tr!("avatar-item-preparing", frame = frame, frames = frames)
            } else {
                tr!("avatar-preparing", format = self.output.format.label())
            };
            note(ui, &message, theme);
            self.cache.job = Some(pending);
            if local {
                ui.ctx().request_repaint();
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(40));
            }
            return None;
        };
        ui.ctx().request_repaint();
        match result {
            Ok(Product::File(bytes)) => Some((bytes, self.output.format)),
            Ok(Product::Source(source)) => {
                self.cache.live = Some(source);
                None
            }
            Err(error) => {
                self.message = Some(error);
                None
            }
        }
    }

    pub(super) fn export_panel(&mut self, ui: &mut Ui, theme: &Theme, mut action: Option<Ui>) {
        let names = Format::ALL.map(Format::label);
        let mut selected = self.output.format as usize;
        if choice(ui, theme, "avatar-format", &mut selected, &names) {
            self.output.format = Format::ALL[selected];
            self.message = None;
        }
        let format = self.output.format;
        let Some(studio) = &self.cache.studio else {
            // The running source owns its snapshot independently of draft edits.
            if self.cache.live.is_some() {
                self.broadcast(ui, theme);
            }
            return;
        };
        let mut valid = true;

        if format.sequence() {
            let mut sizes = ITEM_LIMITS.map(|n| tr!("avatar-edge", count = n));
            sizes[0] = tr!("avatar-item-default");
            choice(
                ui,
                theme,
                "avatar-item-resolution",
                &mut self.output.item_edge,
                &sizes,
            );
        } else if format.raster() {
            let mut sizes: Vec<_> = LIMITS
                .into_iter()
                .map(|n| tr!("avatar-edge", count = n))
                .collect();
            sizes[0] = if format == Format::Plus {
                tr!("avatar-plus-default")
            } else {
                tr!("avatar-original")
            };
            choice(
                ui,
                theme,
                "avatar-resolution",
                &mut self.output.edge,
                &sizes,
            );
            if format == Format::Mini {
                if !self.rig.expressions.is_empty()
                    && ui::checkbox(
                        "avatar-all-expressions",
                        &tr!("avatar-all-expressions"),
                        self.output.expressions,
                    )
                    .show(ui, theme)
                    .clicked()
                {
                    self.output.expressions = !self.output.expressions;
                }
                let n = if self.output.expressions {
                    self.rig.expressions.len() + 1
                } else {
                    1
                };
                if n > 16 {
                    valid = false;
                    note(ui, &tr!("avatar-states-limit"), theme);
                }
            }
        }
        if format == Format::Vrm {
            super::super::label(ui, &tr!("avatar-vrm-bust"), theme);
            note(ui, &tr!("avatar-vrm-credit"), theme);
            let options = &mut self.output.vrm;
            ui::text_field("avatar-vrm-credit", &mut options.author)
                .label(&tr!("avatar-vrm-credit"))
                .show(ui, theme);
            if let Err(message) = options.credit() {
                note(ui, &message, theme);
                valid = false;
            }
            note(ui, &tr!("avatar-vrm-perform"), theme);
            let mut permission = options.user as usize;
            if choice(
                ui,
                theme,
                "avatar-vrm-user",
                &mut permission,
                &VrmUser::ALL.map(VrmUser::label),
            ) {
                options.user = VrmUser::ALL[permission];
            }
            if ui::checkbox(
                "avatar-vrm-commercial",
                &tr!("avatar-vrm-commercial"),
                options.commercial,
            )
            .show(ui, theme)
            .clicked()
            {
                options.commercial = !options.commercial;
            }
            note(ui, &tr!("avatar-vrm-note"), theme);
            if ui::checkbox(
                "avatar-vrm-springs",
                &tr!("avatar-vrm-springs"),
                options.springs,
            )
            .show(ui, theme)
            .clicked()
            {
                options.springs = !options.springs;
            }
            if studio.vrm_reduced() {
                note(ui, &tr!("avatar-vrm-sheet"), theme);
            }
            let has = |role| {
                studio
                    .parts()
                    .iter()
                    .any(|p| self.rig.part(p.layer).is_some_and(|b| b.role == role))
            };
            if ![Role::EyeL, Role::EyeR, Role::IrisL, Role::IrisR]
                .into_iter()
                .all(has)
                || !studio.eye_clips(&self.rig).is_empty()
            {
                note(ui, &tr!("avatar-vrm-eyes"), theme);
            }
        }
        if format == Format::Inochi {
            let options = &mut self.output.inochi;
            let n = inp::Options::default().live_count(&self.rig);
            if n > 0
                && ui::checkbox(
                    "avatar-inp-live",
                    &tr!("avatar-inp-live"),
                    options.live_expressions,
                )
                .show(ui, theme)
                .clicked()
            {
                options.live_expressions = !options.live_expressions;
            }
            // Keep the texture cap independent of still and movie sizes.
            const EDGES: [u32; 5] = [0, 4096, 2048, 1024, 512];
            let mut selected = EDGES
                .iter()
                .position(|&n| n == options.texture_edge)
                .unwrap_or_default();
            let mut names = EDGES.map(|count| tr!("avatar-inp-edge", count = count));
            names[0] = tr!("avatar-inp-original");
            if choice(ui, theme, "avatar-inp-resolution", &mut selected, &names) {
                options.texture_edge = EDGES[selected];
            }
            let usage = options.textures(studio);
            if options.texture_edge != 0 || usage.longest > 4096 {
                note(
                    ui,
                    &tr!(
                        "avatar-inp-texture-info",
                        edge = usage.longest,
                        mb = (usage.pixels * 4).div_ceil(1024 * 1024)
                    ),
                    theme,
                );
            }
        }
        let dims = studio.export_size(
            &self.rig,
            format,
            self.output.edge(),
            self.output.expressions,
        );
        note(
            ui,
            &tr!(
                "avatar-output-info",
                count = studio.parts().len(),
                width = dims[0],
                height = dims[1]
            ),
            theme,
        );
        let needs_voice = matches!(format, Format::Vrm | Format::Inochi)
            || format.raster() && !matches!(format, Format::Png | Format::Item);
        let can_talk = studio.parts().iter().any(|p| {
            self.rig.part(p.layer).is_some_and(|b| {
                b.role == Role::MouthOpen || b.forms.iter().any(|f| f.channel == Channel::MouthOpen)
            })
        });
        let non_normal = studio.parts().iter().any(|item| item.normal_only);
        if ui::button(
            "avatar-export",
            &tr!("avatar-write", extension = format.extension()),
        )
        .primary()
        .full_width()
        .enabled(valid)
        .show(action.as_mut().unwrap_or(ui), theme)
        .clicked()
        {
            self.start_export(ui, false);
        }
        if format.sequence() || format == Format::CubismMotion {
            let fps = self.rig.take.fps();
            let frames = self.rig.take.frames();
            note(
                ui,
                &tr!("avatar-item-loop", frames = frames, fps = fps),
                theme,
            );
            if self.rig.take.is_empty() {
                note(ui, &tr!("avatar-item-idle"), theme);
            }
            if format == Format::Item && fps >= 45 {
                note(ui, &tr!("avatar-item-heavy"), theme);
            }
            if format.sequence() {
                let slots = if format == Format::MiniMotion { 4 } else { 1 };
                let mb = (dims[0] * dims[1] * frames * 4 * slots).div_ceil(1024 * 1024);
                if self.output.edge() != 0 && mb > 96 {
                    note(ui, &tr!("avatar-item-memory", mb = mb), theme);
                }
            }
        }
        note(ui, &format.help(), theme);
        if format == Format::Inochi && self.output.inochi.live_count(&self.rig) > 0 {
            note(ui, &tr!("avatar-inp-live-hint"), theme);
        }
        if needs_voice && !can_talk {
            note(ui, &tr!("avatar-talk-hint"), theme);
        }
        if non_normal {
            note(ui, &tr!("avatar-blend-hint"), theme);
        }
        if (format == Format::Browser && jobs().threads() > 0) || self.cache.live.is_some() {
            self.broadcast(ui, theme);
        }
        if matches!(format, Format::Inochi | Format::Browser) {
            note(ui, &tr!("avatar-at-rest"), theme);
            if !self.rig.take.is_empty() {
                note(ui, &tr!("avatar-clip-support"), theme);
            }
        }
    }
}
