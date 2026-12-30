//! Preview a local BVH or FBX motion. Playback never touches the artwork
//! or moves a model across the page. Only Apply writes the chosen
//! gesture, and Put on Timeline the whole motion.
use super::preview::{Ticket, pool};
use crate::figure::bvh::{self, Sequence};
use egui::Ui;
use std::io::Read;
use std::path::Path;
use sue_wm::{Theme, icons::Icon, ui};

#[derive(Clone, Debug)]
pub(super) struct Motion {
    pub name: String,
    load: Option<Ticket<Sequence>>,
    pub clip: Option<Sequence>,
    pub error: Option<String>,
    pub frame: usize,
    playing: Option<f64>,
    /// The layer can be keyed on a timeline.
    pub timed: bool,
    /// Walk the figure along with the motion, too.
    pub travel: bool,
    /// Put on Timeline was pressed.
    pub put: bool,
}

impl Motion {
    pub fn open(path: &Path) -> Self {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let path = path.to_owned();
        let ready = pool().threads() > 0;
        let load = ready.then(|| {
            Ticket::new(pool().spawn("bvh", move |job| {
                let file = sue_platform::fs::open(path)
                    .map_err(|err| tr!("pose-lib-cannot-read", reason = err.to_string()))?;
                let mut bytes = Vec::new();
                file.take(bvh::MAX_FILE as u64 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|err| tr!("pose-lib-cannot-read", reason = err.to_string()))?;
                if job.is_cancelled() {
                    return Err(tr!("pose-lib-stopped"));
                }
                bvh::open(&bytes).map_err(|reason| tr!("pose-lib-cannot-read", reason = reason))
            }))
        });
        Self {
            name,
            load,
            clip: None,
            error: (!ready).then(|| tr!("pose-lib-stopped")),
            frame: 0,
            playing: None,
            timed: false,
            travel: true,
            put: false,
        }
    }

    pub fn playing(&self) -> bool {
        self.playing.is_some()
    }

    pub fn ui(&mut self, ui: &mut Ui, theme: &Theme) -> bool {
        ui.label(egui::RichText::new(&self.name).strong());
        let mut changed = false;
        if let Some(job) = &self.load {
            if let Some(result) = job.take(ui) {
                self.load = None;
                match result {
                    Ok(clip) => {
                        self.clip = Some(clip);
                        changed = true;
                    }
                    Err(reason) => self.error = Some(reason),
                }
            } else {
                ui.label(tr!("pose-lib-reading"));
                return false;
            }
        }
        let Some(clip) = &self.clip else {
            if let Some(error) = &self.error {
                ui.label(error);
            }
            return false;
        };
        let count = clip.frame_count();
        let now = ui.input(|i| i.time);
        if let Some(start) = self.playing {
            let at = clip.frame_at((now - start).max(0.).rem_euclid(clip.duration()));
            if self.frame != at {
                self.frame = at;
                changed = true;
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(
                    clip.frame_time().clamp(1. / 30., 0.05),
                ));
        }
        ui.weak(tr!(
            "pose-lib-info",
            fps = format!("{:.2}", clip.fps()),
            joints = clip.mapped_joints(),
            count = count
        ));
        ui.add_space(theme.space(ui::Space::P8));
        ui.horizontal(|ui| {
            let (icon, name) = if self.playing.is_some() {
                (Icon::Pause, tr!("timelapse-pause"))
            } else {
                (Icon::Play, tr!("timelapse-play"))
            };
            if ui::icon_button("pose-motion-play", icon, &name)
                .enabled(count > 1)
                .show(ui, theme)
                .clicked()
            {
                self.playing = if self.playing.is_some() {
                    None
                } else {
                    Some(now - self.frame as f64 * clip.frame_time())
                };
                ui.ctx().request_repaint();
            }
            for (key, icon, name, previous) in [
                (
                    "pose-motion-back",
                    Icon::ChevronLeft,
                    tr!("pose-lib-prev"),
                    true,
                ),
                (
                    "pose-motion-next",
                    Icon::ChevronRight,
                    tr!("pose-lib-next"),
                    false,
                ),
            ] {
                let response = ui::icon_button(key, icon, &name)
                    .enabled(count > 1)
                    .show(ui, theme);
                if !previous {
                    crate::launchers::note_palette_mark(
                        ui.ctx(),
                        "poses.forward",
                        response.rect.center(),
                    );
                }
                if response.clicked() {
                    self.frame = if previous {
                        (self.frame + count - 1) % count
                    } else {
                        (self.frame + 1) % count
                    };
                    self.playing = None;
                    changed = true;
                }
            }
            ui.label(tr!("pose-lib-index", frame = self.frame + 1, count = count));
        });
        let mut number = self.frame as f64 + 1.;
        if ui::slider("pose-motion-index", &mut number, 1.0..=count.max(2) as f64)
            .name(&tr!("pose-lib-frame"))
            .decimals(0)
            .enabled(count > 1)
            .show(ui, theme)
            .changed()
        {
            self.frame = (number.round() as usize).clamp(1, count) - 1;
            self.playing = None;
            changed = true;
        }
        ui.weak(tr!("pose-lib-motion-note"));
        ui.horizontal_wrapped(|ui| {
            let label = tr!("pose-lib-put");
            let tip = if self.timed {
                tr!("pose-lib-put-tip")
            } else {
                tr!("pose-lib-put-off")
            };
            let response = ui::button("pose-motion-put", &label)
                .enabled(self.timed && count > 1)
                .show(ui, theme);
            crate::launchers::note_palette_mark(ui.ctx(), "poses.put", response.rect.center());
            self.put |= response.clicked();
            let _ = ui::tooltip(response, &ui::Tip::new(&tip), theme);
            if ui::checkbox("pose-motion-travel", &tr!("pose-lib-travel"), self.travel)
                .enabled(self.timed)
                .show(ui, theme)
                .clicked()
            {
                self.travel = !self.travel;
            }
        });
        changed
    }
}
