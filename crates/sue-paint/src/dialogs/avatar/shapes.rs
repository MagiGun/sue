//! Artist-controlled layer mapping and individual parameter stops.
use super::controls::{choice, segment, slider};
use super::*;
use sue_wm::ui;

impl Review {
    fn layer_picker(&mut self, ui: &mut Ui, theme: &Theme) -> bool {
        if self.names.is_empty() {
            note(ui, &tr!("avatar-empty-help"), theme);
            return false;
        }
        let mut picked = self.selected;
        if choice(ui, theme, "avatar-drawing", &mut picked, &self.names) {
            self.select(picked);
        }
        true
    }
    pub(super) fn parts_panel(&mut self, ui: &mut Ui, theme: &Theme, a: &Arena) {
        if !self.layer_picker(ui, theme) {
            return;
        }
        let selected = self.selected;
        let part = &self.rig.parts[selected];
        let options = Role::ALL.map(Role::label);
        let mut index = Role::ALL
            .iter()
            .position(|r| *r == part.role)
            .unwrap_or_default();
        note(ui, &tr!("avatar-behavior"), theme);
        if choice(ui, theme, "avatar-role", &mut index, &options) {
            let role = Role::ALL[index];
            let rig = Arc::make_mut(&mut self.rig);
            rig.parts[selected].role = role;
            if role == Role::Ignore {
                let id = rig.parts[selected].layer;
                for p in &mut rig.parts {
                    if p.clip == Some(id) {
                        p.clip = None;
                    }
                }
            }
        }
        if self.rig.parts[selected].role != Role::Ignore {
            self.clipping(ui, theme);
            let mut strength = self.rig.parts[selected].strength;
            if slider(
                ui,
                theme,
                "avatar-power",
                &tr!("strength"),
                &mut strength,
                [0., 2.],
                2,
            ) {
                Arc::make_mut(&mut self.rig).parts[selected].strength = strength;
            }
            let mut grid = usize::from(self.rig.parts[selected].grid).saturating_sub(1);
            let mut names = vec![tr!("avatar-auto-grid")];
            names.extend((2..=24).map(|n| tr!("avatar-grid", count = n)));
            if choice(ui, theme, "avatar-grid", &mut grid, &names) {
                Arc::make_mut(&mut self.rig).parts[selected].grid =
                    if grid == 0 { 0 } else { (grid + 1) as u8 };
            }
            if self.mesh_index().is_some() {
                ui.horizontal_wrapped(|ui| {
                    if ui::button("avatar-edit-key", &tr!("avatar-edit-key"))
                        .show(ui, theme)
                        .clicked()
                    {
                        self.go(Page::Warp);
                        self.tool = Tool::Shape;
                    }
                    if ui::button("avatar-edit-pivot", &tr!("avatar-pivot"))
                        .show(ui, theme)
                        .clicked()
                    {
                        self.go(Page::Warp);
                        self.tool = Tool::Pivot;
                    }
                });
            } else if self.cache.studio.is_some() {
                note(ui, &tr!("avatar-no-ink"), theme);
            }
        }
        if ui::checkbox("avatar-sort", &tr!("avatar-sort"), self.rig.sort)
            .show(ui, theme)
            .clicked()
        {
            let next = !self.rig.sort;
            Arc::make_mut(&mut self.rig).sort = next;
        }
        if let Some(studio) = &self.cache.studio {
            let pairs = studio.eye_clips(&self.rig);
            if !pairs.is_empty()
                && ui::button("avatar-eye-clips", &tr!("avatar-eye-clips"))
                    .full_width()
                    .show(ui, theme)
                    .clicked()
            {
                let rig = Arc::make_mut(&mut self.rig);
                for (iris, eye) in pairs {
                    if let Some(part) = rig.part_mut(iris) {
                        part.clip = Some(eye);
                    }
                }
            }
            note(
                ui,
                &tr!(
                    "avatar-included",
                    used = studio.parts().len(),
                    empty = studio.empty().len()
                ),
                theme,
            );
        }
        if ui::button("avatar-rescan", &tr!("avatar-rescan"))
            .full_width()
            .show(ui, theme)
            .clicked()
        {
            // Keep the artist's custom shapes, expressions and head outline.
            let proposed = Rig::suggest(a, self.picture);
            let rig = Arc::make_mut(&mut self.rig);
            for (part, source) in rig.parts.iter_mut().zip(proposed.parts) {
                part.role = source.role;
                part.clip = source.clip;
            }
        }
        note(ui, &tr!("avatar-parts-hint"), theme);
        let index = self.mesh_index();
        if let Some(s) = &self.cache.studio {
            let mut head = s.head();
            let size = s.size();
            ui.horizontal_wrapped(|ui| {
                if ui::button("avatar-fit-head", &tr!("avatar-fit-head"))
                    .enabled(index.is_some())
                    .show(ui, theme)
                    .clicked()
                    && let Some(i) = index
                {
                    head = s.parts()[i].bounds.map(|n| n as f32);
                    Arc::make_mut(&mut self.rig).head =
                        Some(std::array::from_fn(|i| head[i] / size[i % 2] as f32));
                }
                if ui::button("avatar-auto-head", &tr!("avatar-auto-head"))
                    .enabled(self.rig.head.is_some())
                    .show(ui, theme)
                    .clicked()
                {
                    Arc::make_mut(&mut self.rig).head = None;
                }
            });
        }
    }

    fn clipping(&mut self, ui: &mut Ui, theme: &Theme) {
        let active = &self.rig.parts[self.selected];
        let mut layers = vec![None];
        let mut labels = vec![tr!("avatar-no-clip")];
        for part in self.rig.order() {
            if part.layer == active.layer {
                break;
            }
            if part.clip.is_none()
                && let Some(index) = self.rig.parts.iter().position(|s| s.layer == part.layer)
            {
                layers.push(Some(part.layer));
                labels.push(tr!("avatar-clip-to", name = self.names[index]));
            }
        }
        let mut picked = layers
            .iter()
            .position(|id| *id == active.clip)
            .unwrap_or_default();
        if active.clip.is_some() && picked == 0 {
            labels.push(tr!("avatar-base-gone"));
            layers.push(active.clip);
            picked = layers.len() - 1;
        }
        if choice(ui, theme, "avatar-clip", &mut picked, &labels) {
            Arc::make_mut(&mut self.rig).parts[self.selected].clip = layers[picked];
        }
    }

    pub(super) fn current(&self) -> Keyform {
        self.rig.parts[self.selected]
            .form(self.channel, self.stop)
            .cloned()
            .unwrap_or_else(|| Keyform::new(self.channel, self.stop))
    }
    pub(super) fn key(&mut self, form: Keyform) {
        if let Err(error) = Arc::make_mut(&mut self.rig).parts[self.selected].set_form(form) {
            self.message = Some(error);
        }
    }
    pub(super) fn warp_panel(&mut self, ui: &mut Ui, theme: &Theme) {
        if !self.layer_picker(ui, theme) {
            return;
        }
        if self.mesh_index().is_none() {
            note(ui, &tr!("avatar-select-painted"), theme);
            return;
        }
        let modes = [tr!("avatar-shape"), tr!("avatar-move"), tr!("avatar-pivot")];
        if let Some(i) = segment(
            ui,
            theme,
            "avatar-warp-tool",
            &modes,
            Some(self.tool as usize),
        ) {
            self.tool = [Tool::Shape, Tool::Move, Tool::Pivot][i];
            self.pan = false;
        }
        if self.tool == Tool::Pivot {
            self.pivot_fields(ui, theme);
            return;
        }
        let labels = Channel::ALL.map(Channel::label);
        let mut c = self.channel as usize;
        if choice(ui, theme, "avatar-param", &mut c, &labels) {
            self.channel = Channel::ALL[c];
            self.stop = self.channel.axis().len() - 1;
            self.canvas.selected_pin = None;
        }
        let axis = self.channel.axis();
        let labels: Vec<_> = axis.iter().map(|v| v.to_string()).collect();
        if let Some(i) = segment(ui, theme, "avatar-stop", &labels, Some(self.stop)) {
            self.stop = i;
            self.canvas.selected_pin = None;
        }
        let values = &self.rig.parts[self.selected];
        let explicit = values.form(self.channel, self.stop).is_some();
        let mut form = self.current();
        let mut edited = false;
        if self.tool == Tool::Shape {
            note(ui, &tr!("avatar-warp-help"), theme);
            let active = self.canvas.selected_pin.filter(|i| *i < form.pins.len());
            let changed = slider(
                ui,
                theme,
                "avatar-radius",
                &tr!("avatar-radius"),
                &mut self.radius,
                [0.01, 0.8],
                2,
            );
            if let Some(i) = active
                && changed
            {
                form.pins[i].radius = self.radius;
                edited = true;
            }
            ui.horizontal_wrapped(|ui| {
                if ui::button("avatar-remove-pin", &tr!("avatar-remove-pin"))
                    .enabled(active.is_some())
                    .show(ui, theme)
                    .clicked()
                    && let Some(i) = active
                {
                    form.pins.remove(i);
                    self.canvas.selected_pin = None;
                    edited = true;
                }
                if ui::button("avatar-clear", &tr!("avatar-clear-pins"))
                    .enabled(!form.pins.is_empty())
                    .show(ui, theme)
                    .clicked()
                {
                    form.pins.clear();
                    self.canvas.selected_pin = None;
                    edited = true;
                }
            });
        } else {
            note(ui, &tr!("avatar-drag-move"), theme);
        }
        let size = self.cache.studio.as_ref().map_or([1, 1], Studio::size);
        for (i, title) in [tr!("avatar-shift-x"), tr!("avatar-shift-y")]
            .into_iter()
            .enumerate()
        {
            let extent = size[i] as f32;
            let mut shift = form.shift[i] * extent;
            if slider(
                ui,
                theme,
                if i == 0 { "avatar-x" } else { "avatar-y" },
                &title,
                &mut shift,
                [-extent, extent],
                1,
            ) {
                form.shift[i] = shift / extent;
                edited = true;
            }
        }
        edited |= slider(
            ui,
            theme,
            "avatar-x-size",
            &tr!("avatar-stretch-x"),
            &mut form.scale[0],
            [0.01, 3.],
            2,
        );
        edited |= slider(
            ui,
            theme,
            "avatar-y-size",
            &tr!("avatar-stretch-y"),
            &mut form.scale[1],
            [0.01, 3.],
            2,
        );
        edited |= slider(
            ui,
            theme,
            "avatar-spin",
            &tr!("angle"),
            &mut form.angle,
            [-180., 180.],
            1,
        );
        let generated = self
            .mesh_index()
            .and_then(|i| self.cache.studio.as_ref()?.mesh(i))
            .and_then(|p| p.bindings.iter().find(|b| b.parameter == c))
            .map_or(1., |b| b.forms[self.stop].opacity);
        let mut opacity = form.opacity.unwrap_or(generated);
        if slider(
            ui,
            theme,
            "avatar-fade",
            &tr!("opacity"),
            &mut opacity,
            [0., 1.],
            2,
        ) {
            form.opacity = Some(opacity);
            edited = true;
        }
        if edited {
            self.key(form);
        }
        if ui::button("avatar-restore-stop", &tr!("avatar-restore-stop"))
            .enabled(explicit)
            .full_width()
            .show(ui, theme)
            .clicked()
        {
            Arc::make_mut(&mut self.rig).parts[self.selected]
                .forms
                .retain(|f| f.channel != self.channel || f.stop != self.stop);
            self.canvas.selected_pin = None;
        }
    }

    fn pivot_fields(&mut self, ui: &mut Ui, theme: &Theme) {
        note(ui, &tr!("avatar-pivot-help"), theme);
        let Some(i) = self.mesh_index() else {
            return;
        };
        let Some(studio) = &self.cache.studio else {
            return;
        };
        let mut p = studio.parts()[i].pivot;
        let [w, h] = studio.size().map(|v| v as f32);
        let mut changed = slider(
            ui,
            theme,
            "avatar-pivot-x",
            &tr!("avatar-pivot-x"),
            &mut p[0],
            [-w, 2. * w],
            1,
        );
        changed |= slider(
            ui,
            theme,
            "avatar-pivot-y",
            &tr!("avatar-pivot-y"),
            &mut p[1],
            [-h, 2. * h],
            1,
        );
        if changed {
            Arc::make_mut(&mut self.rig).parts[self.selected].pivot = Some([p[0] / w, p[1] / h]);
        }
        if ui::button("avatar-pivot-default", &tr!("avatar-pivot-default"))
            .enabled(self.rig.parts[self.selected].pivot.is_some())
            .show(ui, theme)
            .clicked()
        {
            Arc::make_mut(&mut self.rig).parts[self.selected].pivot = None;
        }
    }
}
