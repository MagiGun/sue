//! One export at a time. Move cached textures into the job and give
//! them back with its result. Cancelling the dialog drops the result.
use super::controls::choice;
use super::*;
use std::{sync::OnceLock, time::Duration};
use sue_core::{JobHandle, JobPool};
use sue_wm::ui;

#[derive(Clone, Default)]
pub(super) struct Output {
    format: Format,
    edge: usize,
    expressions: bool,
}

type Encoded = (Studio, Result<Vec<u8>, String>);
pub(super) struct Pending(JobHandle<Encoded>);
impl Drop for Pending {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

const LIMITS: [u32; 6] = [0, 2048, 1536, 1024, 768, 512];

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
        self.cache.job = Some(Pending(queue.spawn("paint-avatar", move |job| {
            if job.is_cancelled() {
                return Err(tr!("avatar-export-failed"));
            }
            let bytes = studio.export(&rig, out.format, LIMITS[out.edge], out.expressions);
            Ok((studio, bytes))
        })));
        ui.ctx().request_repaint();
    }

    pub(super) fn finished(&mut self, ui: &mut Ui, theme: &Theme) -> Option<(Vec<u8>, Format)> {
        let Some(result) = self.cache.job.as_mut()?.0.try_take() else {
            note(
                ui,
                &tr!("avatar-preparing", format = self.output.format.label()),
                theme,
            );
            ui.ctx().request_repaint_after(Duration::from_millis(40));
            return None;
        };
        self.cache.job = None;
        ui.ctx().request_repaint();
        let result = match result {
            Ok((studio, bytes)) => {
                self.cache.studio = Some(studio);
                bytes
            }
            Err(_) => {
                self.cache.dirty = true;
                Err(tr!("avatar-export-failed"))
            }
        };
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

        if format.raster() {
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
            LIMITS[self.output.edge],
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
        let needs_voice = format.raster() && format != Format::Png;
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
        note(ui, &format.help(), theme);
        if needs_voice && !can_talk {
            note(ui, &tr!("avatar-talk-hint"), theme);
        }
        if non_normal {
            note(ui, &tr!("avatar-blend-hint"), theme);
        }
        if matches!(format, Format::Inochi | Format::Browser) {
            note(ui, &tr!("avatar-at-rest"), theme);
        }
    }
}
