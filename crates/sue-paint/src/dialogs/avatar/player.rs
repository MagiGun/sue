//! One export at a time. Move cached textures into the job and give
//! them back with its result. Cancelling the dialog drops the result.
use super::controls::choice;
use super::*;
use std::{sync::OnceLock, time::Duration};
use sue_core::{JobHandle, JobPool};
use sue_picture::avatar::Item;
use sue_wm::ui;

#[derive(Clone, Default)]
pub(super) struct Output {
    format: Format,
    edge: usize,
    item_edge: usize,
    expressions: bool,
}

type Encoded = (Studio, Result<Vec<u8>, String>);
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
        if self.format == Format::Item {
            ITEM_LIMITS[self.item_edge]
        } else {
            LIMITS[self.edge]
        }
    }
}

impl Review {
    fn start_export(&mut self, ui: &Ui) {
        let Some(mut studio) = self.cache.studio.take() else {
            return;
        };
        static JOBS: OnceLock<JobPool> = OnceLock::new();
        let queue = JOBS.get_or_init(|| JobPool::new(1));
        let rig = Arc::clone(&self.rig);
        let out = self.output.clone();
        self.message = None;
        self.cache.job = Some(if out.format == Format::Item && queue.threads() == 0 {
            let item = Item::new(&studio, &rig, out.edge());
            Pending::Local(Box::new((Some(studio), item)))
        } else {
            Pending::Worker(Box::new(queue.spawn("paint-avatar", move |job| {
                if job.is_cancelled() {
                    return Err(tr!("avatar-export-failed"));
                }
                let bytes = if out.format == Format::Item {
                    Item::new(&studio, &rig, out.edge()).encode(&studio, |progress| {
                        job.set_progress(progress);
                        !job.is_cancelled()
                    })
                } else {
                    studio.export(&rig, out.format, out.edge(), out.expressions)
                };
                Ok((studio, bytes))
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
                let bytes = item.advance(studio.as_ref()?).transpose();
                if bytes.is_some() {
                    self.cache.studio = studio.take();
                }
                bytes
            }
        };
        let Some(result) = outcome else {
            let message = if self.output.format == Format::Item {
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
            Ok(bytes) => Some((bytes, self.output.format)),
            Err(error) => {
                self.message = Some(error);
                None
            }
        }
    }

    pub(super) fn export_panel(&mut self, ui: &mut Ui, theme: &Theme) {
        let names = Format::ALL.map(Format::label);
        let mut selected = self.output.format as usize;
        if choice(ui, theme, "avatar-format", &mut selected, &names) {
            self.output.format = Format::ALL[selected];
            self.message = None;
        }
        let format = self.output.format;
        let Some(studio) = &self.cache.studio else {
            return;
        };
        let mut valid = true;

        if format == Format::Item {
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
        let dims = studio.output_size(
            format,
            self.output.edge(),
            if self.output.expressions {
                self.rig.expressions.len()
            } else {
                0
            },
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
        let needs_voice = format.raster() && !matches!(format, Format::Png | Format::Item);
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
        .show(ui, theme)
        .clicked()
        {
            self.start_export(ui);
        }
        if format == Format::Item {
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
            if fps >= 45 {
                note(ui, &tr!("avatar-item-heavy"), theme);
            }
            let mb = (dims[0] * dims[1] * frames * 4).div_ceil(1024 * 1024);
            if mb > 128 {
                note(ui, &tr!("avatar-item-memory", mb = mb), theme);
            }
        }
        note(ui, &format.help(), theme);
        if needs_voice && !can_talk {
            note(ui, &tr!("avatar-talk-hint"), theme);
        }
        if non_normal {
            note(ui, &tr!("avatar-blend-hint"), theme);
        }
        if matches!(format, Format::Inochi | Format::Browser) {
            note(ui, &tr!("avatar-at-rest"), theme);
            if !self.rig.take.is_empty() {
                note(ui, &tr!("avatar-clip-support"), theme);
            }
        }
    }
}
