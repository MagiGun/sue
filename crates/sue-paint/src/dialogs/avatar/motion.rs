//! Frame-accurate playback and deliberate pose keys. The playhead lives
//! in the dialog, apart from both the rest pose and the document history.
use super::controls::{choice, segment, slider};
use super::*;
use egui::{Sense, Stroke, pos2, vec2};
use sue_picture::{anim::motion::Ease, avatar::Take};
use sue_wm::{
    icons::Icon,
    ui::{self, Density, Space},
};

#[derive(Clone)]
pub(super) struct Transport {
    frame: u32,
    target: u32,
    ease: Ease,
    start: Option<(f64, u32)>,
    idle: bool,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            frame: 1,
            target: 2,
            ease: Ease::Smooth,
            start: None,
            idle: false,
        }
    }
}

impl Transport {
    #[cfg(test)]
    pub(super) fn current(&self) -> u32 {
        self.frame
    }

    pub(super) fn playing(&self) -> bool {
        self.start.is_some()
    }

    pub(super) fn enter(&mut self, take: &Take) {
        self.seek(self.frame, take);
        self.idle = false;
    }

    fn seek(&mut self, frame: u32, take: &Take) {
        self.start = None;
        self.frame = frame.clamp(1, take.frames());
        self.target = (self.frame % take.frames()) + 1;
        if let Some((_, ease)) = take.key(self.frame) {
            self.ease = ease;
        }
    }

    pub(super) fn tick(&mut self, now: f64, take: &Take) {
        if let Some((start, frame)) = self.start {
            let elapsed = ((now - start).max(0.) * f64::from(take.fps()) + 1e-7).floor();
            let index = elapsed.rem_euclid(f64::from(take.frames())) as u32;
            self.frame = (frame - 1 + index) % take.frames() + 1;
        }
    }

    pub(super) fn pose(&self, rig: &Rig) -> Pose {
        if rig.take.is_empty() && !self.idle {
            rig.pose
        } else {
            rig.pose_at_frame(f64::from(self.frame))
        }
    }
}

impl Review {
    pub(super) fn toggle_take(&mut self, now: f64) {
        if self.motion.playing() {
            self.motion.tick(now, &self.rig.take);
            self.motion.seek(self.motion.frame, &self.rig.take);
        } else if self.cache.studio.is_some() {
            self.motion.start = Some((now, self.motion.frame));
            self.motion.idle = self.rig.take.is_empty();
        }
    }

    fn seek(&mut self, frame: u32) {
        self.motion.seek(frame, &self.rig.take);
        self.canvas.drag = None;
        self.message = None;
    }

    pub(super) fn step_frame(&mut self, next: bool) {
        let n = self.rig.take.frames();
        let f = self.motion.frame;
        self.seek(if next { f % n + 1 } else { (f + n - 2) % n + 1 });
    }

    fn step_key(&mut self, next: bool) {
        let keys = self.rig.take.keyframes();
        if keys.is_empty() {
            return;
        }
        let frame = self.motion.frame;
        let i = if next {
            keys.partition_point(|k| k.0 <= frame)
        } else {
            keys.partition_point(|k| k.0 < frame) + keys.len() - 1
        };
        self.seek(keys[i % keys.len()].0);
    }

    pub(super) fn record_key(&mut self, pose: Pose) {
        let frame = self.motion.frame;
        if self.motion.playing() {
            self.motion.seek(frame, &self.rig.take);
        }
        self.motion.idle = false;
        if self.rig.take.key(frame) != Some((pose, self.motion.ease)) {
            self.message = Arc::make_mut(&mut self.rig)
                .take
                .put(frame, pose, self.motion.ease)
                .err();
        }
    }

    fn delete_key(&mut self) {
        Arc::make_mut(&mut self.rig).take.remove(self.motion.frame);
        self.motion.idle = false;
        self.seek(self.motion.frame);
    }

    fn move_key(&mut self) {
        let target = self.motion.target;
        match Arc::make_mut(&mut self.rig)
            .take
            .shift(self.motion.frame, target)
        {
            Ok(()) => self.seek(target),
            Err(message) => self.message = Some(message),
        }
    }

    fn configure_take(&mut self, fps: u32, frames: u32) {
        match Arc::make_mut(&mut self.rig).take.configure(fps, frames) {
            Ok(()) => self.seek(self.motion.frame),
            Err(message) => self.message = Some(message),
        }
    }

    // Frame centres double as the precise hit map. No per-frame widgets:
    // a 360-frame take costs the same to scrub as an empty one.
    fn scrub(&mut self, ui: &mut Ui, theme: &Theme) {
        let count = self.rig.take.frames();
        let (r, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), Density::of(ui).control_height()),
            Sense::click_and_drag(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Slider, true, tr!("avatar-scrub"))
        });
        let margin = theme.space(Space::P8);
        let a = r.left() + margin;
        let width = (r.width() - 2. * margin).max(1.);
        let steps = count.saturating_sub(1).max(1) as f32;
        if (response.clicked() || response.dragged())
            && let Some(pos) = response.interact_pointer_pos()
        {
            let q = ((pos.x - a) / width).clamp(0., 1.);
            self.seek(1 + (q * steps).round() as u32);
            response.request_focus();
            ui.ctx().request_repaint();
        }
        let brush = ui.painter_at(r);
        brush.rect_filled(r, theme.control_radius, theme.void);
        let y = r.center().y;
        let x = |n: u32| a + width * (n - 1) as f32 / steps;
        let hair = theme.hairline().width;
        let rule = theme.selected_stroke().width;
        brush.line_segment(
            [pos2(a, y), pos2(a + width, y)],
            Stroke::new(hair, theme.text_muted()),
        );
        let tick = theme.space(Space::P4);
        let second = self.rig.take.fps();
        let stride = second * (steps * tick * 2. / width / second as f32).ceil().max(1.) as u32;
        for frame in (1..=count).step_by(stride as usize) {
            brush.line_segment(
                [pos2(x(frame), y - tick), pos2(x(frame), y + tick)],
                Stroke::new(hair, theme.text_muted()),
            );
        }
        let marker = x(self.motion.frame);
        let bar = r.height() * 0.42;
        brush.line_segment(
            [pos2(marker, y - bar), pos2(marker, y + bar)],
            Stroke::new(rule, theme.border_active),
        );
        for &(frame, _, _) in self.rig.take.keyframes() {
            let center = pos2(x(frame), y);
            let current = frame == self.motion.frame;
            brush.circle_filled(center, tick + hair, theme.void);
            brush.circle_filled(
                center,
                tick,
                if current {
                    theme.border_active
                } else {
                    theme.text
                },
            );
        }
        if response.has_focus() {
            brush.rect_stroke(
                r,
                theme.control_radius,
                theme.selected_stroke(),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn transport(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        let keys = !self.rig.take.is_empty();
        let playing = self.motion.playing();
        let (icon, label) = if playing {
            (Icon::Pause, tr!("avatar-pause"))
        } else {
            (Icon::Play, tr!("play"))
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme.space(Space::P2);
            if ui::icon_button(
                "avatar-key-back",
                Icon::ChevronsLeft,
                &tr!("timeline-fx-previous"),
            )
            .enabled(keys)
            .show(ui, theme)
            .clicked()
            {
                self.step_key(false);
            }
            if ui::icon_button("avatar-frame-back", Icon::FramePrev, &tr!("previous-frame"))
                .show(ui, theme)
                .clicked()
            {
                self.step_frame(false);
            }
            if ui::icon_button("avatar-play-take", icon, &label)
                .selected(playing)
                .enabled(self.cache.studio.is_some())
                .show(ui, theme)
                .clicked()
            {
                self.toggle_take(now);
            }
            if ui::icon_button("avatar-frame-forward", Icon::FrameNext, &tr!("next-frame"))
                .show(ui, theme)
                .clicked()
            {
                self.step_frame(true);
            }
            if ui::icon_button(
                "avatar-key-forward",
                Icon::ChevronsRight,
                &tr!("timeline-fx-next"),
            )
            .enabled(keys)
            .show(ui, theme)
            .clicked()
            {
                self.step_key(true);
            }
        });
        self.scrub(ui, theme);
        let duration = self.rig.take.frames();
        let mut frame = self.motion.frame;
        if duration > 1
            && integer(
                ui,
                theme,
                "avatar-frame",
                &tr!("frame"),
                &mut frame,
                duration,
            )
        {
            self.seek(frame);
        }
        note(
            ui,
            &tr!(
                "avatar-take-summary",
                frames = duration,
                fps = self.rig.take.fps(),
                keys = self.rig.take.keyframes().len()
            ),
            theme,
        );
    }

    fn key_tools(&mut self, ui: &mut Ui, theme: &Theme) {
        let frame = self.motion.frame;
        let key = self.rig.take.key(frame);
        let pose = self.motion.pose(&self.rig);
        ui.horizontal_wrapped(|ui| {
            if key.is_none() {
                if ui::button("avatar-add-key", &tr!("avatar-add-key"))
                    .primary()
                    .show(ui, theme)
                    .clicked()
                {
                    self.record_key(pose);
                }
            } else if ui::button("avatar-remove-key", &tr!("avatar-remove-key"))
                .show(ui, theme)
                .clicked()
            {
                self.delete_key();
            }
            if ui::button("avatar-copy-pose", &tr!("avatar-copy-pose"))
                .show(ui, theme)
                .clicked()
            {
                self.record_key(self.rig.pose);
            }
            if ui::button("avatar-paste-pose", &tr!("avatar-paste-pose"))
                .show(ui, theme)
                .clicked()
            {
                self.go(Page::Pose);
                self.set_pose(pose);
            }
        });
        if self.page != Page::Motion {
            return;
        }
        let ease = key.map_or(self.motion.ease, |k| k.1);
        let eases = [
            tr!("keyframe-smooth"),
            tr!("keyframe-linear"),
            tr!("keyframe-hold"),
        ];
        if let Some(i) = segment(
            ui,
            theme,
            "avatar-key-ease",
            &eases,
            Ease::ALL.iter().position(|e| *e == ease),
        ) {
            self.motion.ease = Ease::ALL[i];
            if let Some((p, _)) = key {
                self.record_key(p);
            }
        }
    }

    fn motion_presets(&mut self, ui: &mut Ui, theme: &Theme) {
        let names: Vec<_> = self
            .rig
            .expressions
            .iter()
            .map(|(s, _)| s.clone())
            .collect();
        if names.is_empty() {
            return;
        }
        self.selected_preset = self.selected_preset.min(names.len() - 1);
        choice(
            ui,
            theme,
            "avatar-key-expression",
            &mut self.selected_preset,
            &names,
        );
        if ui::button("avatar-key-saved", &tr!("avatar-key-saved"))
            .full_width()
            .show(ui, theme)
            .clicked()
        {
            self.record_key(self.rig.expressions[self.selected_preset].1);
        }
    }

    fn timing(&mut self, ui: &mut Ui, theme: &Theme) {
        let mut fps = self.rig.take.fps();
        let mut frames = self.rig.take.frames();
        let rate = integer(
            ui,
            theme,
            "avatar-rate",
            &tr!("frame-rate"),
            &mut fps,
            Take::MAX_FPS,
        );
        let length = integer(
            ui,
            theme,
            "avatar-length",
            &tr!("avatar-frames"),
            &mut frames,
            Take::MAX_FRAMES,
        );
        if rate || length {
            self.configure_take(fps, frames);
        }
        let frame = self.motion.frame;
        let duration = self.rig.take.frames();
        if duration > 1 && self.rig.take.key(frame).is_some() {
            integer(
                ui,
                theme,
                "avatar-key-target",
                &tr!("avatar-key-target"),
                &mut self.motion.target,
                duration,
            );
            let free = self.rig.take.key(self.motion.target).is_none();
            if ui::button("avatar-move-key", &tr!("avatar-move-key"))
                .enabled(free)
                .full_width()
                .show(ui, theme)
                .clicked()
            {
                self.move_key();
            }
            if !free && self.motion.target != frame {
                note(
                    ui,
                    &tr!("avatar-take-occupied", frame = self.motion.target),
                    theme,
                );
            }
        }
    }

    pub(super) fn motion_panel(&mut self, ui: &mut Ui, theme: &Theme, now: f64) {
        self.transport(ui, theme, now);
        if self.motion.playing() {
            note(ui, &tr!("avatar-playing-take"), theme);
            return;
        }
        self.key_tools(ui, theme);
        if self.page != Page::Motion {
            return;
        }
        self.gestures(ui, theme);
        note(ui, &tr!("avatar-auto-key"), theme);
        self.motion_presets(ui, theme);
        self.timing(ui, theme);
        self.pose_controls(ui, theme, self.motion.pose(&self.rig));
        note(ui, &tr!("avatar-take-help"), theme);
    }
}

fn integer(ui: &mut Ui, theme: &Theme, id: &str, label: &str, value: &mut u32, max: u32) -> bool {
    let mut n = *value as f32;
    if slider(ui, theme, id, label, &mut n, [1., max as f32], 0) {
        *value = (n.round() as u32).clamp(1, max);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playhead_is_one_based_and_holds_real_time_through_skipped_ticks() {
        let mut take = Take::default();
        let mut t = Transport::default();
        for fps in [1, 12, 24, 30, 60] {
            take.configure(fps, 31).unwrap();
            t.seek(30, &take);
            let start = 809.3;
            t.start = Some((start, t.frame));
            for i in [0u32, 1, 2, 30, 31, 32, 125] {
                t.tick(start + f64::from(i) / f64::from(fps), &take);
                assert_eq!(t.frame, (29 + i) % 31 + 1);
            }
            t.seek(18, &take);
            t.tick(start + 1_000., &take);
            assert_eq!(t.frame, 18);
            assert!(!t.playing());
        }
        take.configure(24, 1).unwrap();
        t.enter(&take);
        assert_eq!((t.frame, t.target), (1, 1));
    }

    #[test]
    fn motion_traverses_keys_moves_them_without_overwrite_and_leaves_pose_alone() {
        let (_, mut review) = super::super::tests::scene();
        review.go(Page::Motion);
        review.configure_take(12, 12);
        review.seek(3);
        let left = Pose::default().with(Channel::HeadYaw, -15.);
        let right = Pose::default().with(Channel::HeadYaw, 15.);
        review.record_key(left);
        review.seek(9);
        review.record_key(right);
        review.seek(6);
        assert_eq!(review.pose(0.).get(Channel::HeadYaw), 0.);
        review.step_key(true);
        assert_eq!(review.motion.frame, 9);
        review.step_key(true);
        assert_eq!(review.motion.frame, 3);
        review.step_key(false);
        assert_eq!(review.motion.frame, 9);
        review.motion.target = 3;
        review.move_key();
        assert!(review.message.is_some());
        review.configure_take(12, 8);
        assert_eq!(review.rig.take.frames(), 12);
        review.motion.target = 8;
        review.move_key();
        assert_eq!(review.motion.frame, 8);
        review.configure_take(12, 8);
        assert_eq!(review.rig.take.frames(), 8);
        assert_eq!(review.pose(0.), right);
        review.delete_key();
        assert_eq!(review.pose(0.), left);
        review.delete_key();
        assert_eq!(review.rig.take.keyframes().len(), 1);
        review.go(Page::Pose);
        assert_eq!(review.pose(0.), Pose::default());
    }
}
