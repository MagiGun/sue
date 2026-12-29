//! Touch home and the More page. Each scrolls independently of Projects.
use super::*;
use egui::Response;

/// Large rows used for the current project, the custom size and commands.
fn action(
    ui: &mut Ui,
    rect: Rect,
    cmd: &Side,
    title: &str,
    detail: &str,
    theme: &Theme,
) -> Response {
    let response = ui.interact(
        rect,
        ui.make_persistent_id(("launch-command", cmd.what)),
        Sense::click(),
    );
    let label = if cmd.what == StartButton::Draw {
        format!("{title}, {detail}")
    } else {
        title.to_owned()
    };
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    let compact = detail.is_empty();
    let fill = if response.is_pointer_button_down_on() {
        theme.active
    } else if response.hovered() {
        theme.hover
    } else if compact {
        theme.surface(2)
    } else {
        theme.surface(1)
    };
    let ink = theme.text;
    let muted = theme.text_muted_on(fill);
    let radius = theme.radius(Radius::Lg) * 2.;
    let p = ui.painter();
    let background = if compact {
        rect.shrink2(Vec2::Y * theme.radius(Radius::Lg))
    } else {
        rect
    };
    p.rect_filled(
        background,
        if compact {
            background.height() / 2.
        } else {
            radius
        },
        fill,
    );
    let side = if compact { 21. } else { 26. };
    let pad = if compact { 10. } else { 14. };
    let icon = Rect::from_center_size(
        rect.left_center() + Vec2::X * (side / 2. + pad),
        Vec2::splat(side),
    );
    let plus = cmd.what == StartButton::New && compact;
    if !compact || rect.width() >= 84. {
        crate::icons::paint(p, icon, if plus { Icon::Plus } else { cmd.icon }, ink);
    }
    let mut label = rect.shrink2(Vec2::X * pad);
    if !compact || rect.width() >= 84. {
        label.min.x = icon.right() + 8.;
    }
    if !compact && rect.width() > 250. {
        let right = Rect::from_center_size(
            rect.right_center() - Vec2::X * 22.,
            Vec2::splat(Density::Regular.icon() + theme.space(Space::P2)),
        );
        crate::icons::paint(p, right, Icon::ChevronRight, muted);
        label.max.x = right.left() - 4.;
    }
    if compact {
        line(ui, label, title, TextRole::Title, ink, theme);
    } else {
        let by = Vec2::Y * 11.;
        line(ui, label.translate(-by), title, TextRole::Title, ink, theme);
        line(
            ui,
            label.translate(by),
            detail,
            TextRole::Body,
            muted,
            theme,
        );
    }
    focus_ring(ui, &response, radius, theme);
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    response.on_hover_text(if compact { cmd.hint.as_str() } else { detail })
}

/// The same file picker as Open in navigation, sized to the translated
/// label with one contiguous target for both the icon and the text.
pub(super) fn open_file(ui: &mut Ui, rect: Rect, theme: &Theme) -> Response {
    let label = tr!("start-browse");
    let response = ui.interact(rect, ui.make_persistent_id("start-browse"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    let p = ui.painter_at(rect);
    let radius = rect.height() * 0.5;
    let fill = if response.is_pointer_button_down_on() {
        theme.silver()
    } else {
        theme.text
    };
    let ink = theme.surface(0);
    p.rect_filled(rect, radius, fill);
    let width = p
        .layout_no_wrap(label.clone(), theme.text_font(TextRole::Title), ink)
        .size()
        .x;
    let left = (rect.center().x - (width + 34.) / 2.).max(rect.left() + 14.);
    let icon = Rect::from_center_size(
        pos2(left + 12., rect.center().y),
        Vec2::splat(theme.space(Space::P24)),
    );
    crate::icons::paint(&p, icon, Icon::FileOpen, ink);
    let mut title = rect;
    title.min.x = icon.right() + 10.;
    title.max.x -= 14.;
    line(ui, title, &label, TextRole::Title, ink, theme);
    focus_ring(ui, &response, radius, theme);
    response
}

fn activate(
    reply: Response,
    what: StartButton,
    acts: &mut Vec<HubRow>,
    side: &mut Vec<(StartButton, Response)>,
) {
    if reply.clicked() {
        acts.push(HubRow::Button(what));
    }
    side.push((what, reply));
}

pub(super) fn resume(ui: &mut Ui, rect: Rect, name: &str, theme: &Theme, acts: &mut Vec<HubRow>) {
    let cmd = Side {
        what: StartButton::Draw,
        icon: Icon::Draw,
        label: tr!("start-return"),
        hint: String::new(),
        keys: String::new(),
    };
    if action(ui, rect, &cmd, &cmd.label, name, theme).clicked() {
        acts.push(HubRow::Button(cmd.what));
    }
}

impl Shell {
    #[allow(
        clippy::too_many_arguments,
        reason = "launcher content and shared actions"
    )]
    pub(in crate::shell::hub) fn touch_home(
        &mut self,
        ui: &mut Ui,
        plan: &Plan,
        recents: &[Recent],
        make: &[Side],
        io: &mut ShellIo<'_>,
        theme: &Theme,
        acts: &mut Vec<HubRow>,
        side: &mut Vec<(StartButton, Response)>,
        walk: &mut Vec<Response>,
    ) {
        let Some(studio) = Studio::main(io) else {
            return;
        };
        let width = plan.width;
        if width < 48. {
            return;
        }
        let row = |y, h| Rect::from_min_size(pos2(plan.left, y), vec2(width, h));
        let top = ui.cursor().top();
        let mut y = top + 16.;
        let short = plan.scroll.height() < 425.;
        let cover_h = if short {
            (width * 0.30).clamp(120., 188.)
        } else {
            (width * 0.56).clamp(150., 302.)
        };
        let mut first = true;
        if let Some(name) = &studio.current {
            let rect = row(y, 76.);
            resume(ui, rect, name, theme, acts);
            y = rect.bottom() + 12.;
            first = false;
        } else if let Some(item) = recents.first() {
            let head = row(y, 34.);
            line(
                ui,
                head,
                &tr!("start-recent-short"),
                TextRole::Heading,
                theme.text,
                theme,
            );
            let rect = row(head.bottom() + 6., if width < 312. { 112. } else { 80. });
            let mut cell = ui.new_child(UiBuilder::new().max_rect(rect));
            self.start_card(&mut cell, item, io, theme, acts, walk);
            y = rect.bottom() + 16.;
            first = false;
        }
        let cover_first = first && !short;
        if cover_first && studio.sample.is_some() {
            self.start_cover(ui, row(y, cover_h), &studio, io, theme);
            y += cover_h + 14.;
        }
        let head = row(y, 52.);
        let mut title = head;
        let mut stacked = false;
        if let Some(cmd) = make.iter().find(|c| c.what == StartButton::New) {
            let caption = tr!("start-custom-size");
            let measured = ui
                .painter()
                .layout_no_wrap(
                    caption.clone(),
                    theme.text_font(TextRole::Title),
                    theme.text,
                )
                .size()
                .x;
            let mut target = head;
            let needed = (measured + 58.).max(106.);
            let heading = ui
                .painter()
                .layout_no_wrap(
                    tr!("start-quick-canvas"),
                    theme.text_font(TextRole::Heading),
                    theme.text,
                )
                .size()
                .x;
            if width < needed + heading + 12. {
                stacked = true;
                target = target.translate(Vec2::Y * 42.);
            } else {
                target.min.x = head.right() - needed;
                title.max.x = target.left() - 8.;
            }
            let reply = action(ui, target, cmd, &caption, "", theme);
            activate(reply, cmd.what, acts, side);
        }
        line(
            ui,
            title,
            &tr!("start-quick-canvas"),
            TextRole::Heading,
            theme.text,
            theme,
        );
        y = self.start_canvases(
            ui,
            row(head.bottom() + if stacked { 54. } else { 10. }, 0.),
            &studio,
            io,
            theme,
        );
        if !cover_first && studio.sample.is_some() {
            self.start_cover(ui, row(y + 22., cover_h), &studio, io, theme);
            y += cover_h + 22.;
        }
        ui.set_min_height(y - top + self.toasts.covered().max(22.));
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "launcher content and shared actions"
    )]
    pub(in crate::shell::hub) fn touch_more(
        &mut self,
        ui: &mut Ui,
        plan: &Plan,
        commands: (&[Side], &[Side]),
        io: &mut ShellIo<'_>,
        theme: &Theme,
        acts: &mut Vec<HubRow>,
        side: &mut Vec<(StartButton, Response)>,
        walk: &mut Vec<Response>,
    ) {
        let width = plan.width.min(670.);
        let row = |y, h| {
            Rect::from_min_size(
                pos2(plan.left + (plan.width - width) * 0.5, y),
                vec2(width, h),
            )
        };
        let top = ui.cursor().top();
        let mut y = top + 16.;
        for cmd in commands.0.iter().chain(commands.1) {
            if matches!(cmd.what, StartButton::Draw)
                || (cmd.what == StartButton::Open && plan.bar.width() >= 268.)
            {
                continue;
            }
            let rect = row(y, 72.);
            let reply = action(ui, rect, cmd, &cmd.label, &cmd.hint, theme);
            walk.push(reply.clone());
            activate(reply, cmd.what, acts, side);
            y = rect.bottom() + 10.;
        }
        let pref = row(y, 56.);
        walk.push(self.start_preference(ui, pref, io, theme));
        ui.set_min_height(pref.bottom() - top + 16_f32.max(self.toasts.covered()));
    }

    pub(super) fn touch_sample(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        studio: &Studio,
        io: &mut ShellIo<'_>,
        theme: &Theme,
    ) {
        let Some(sample) = &studio.sample else {
            return;
        };
        let label = tr!("start-open-example");
        let response = ui.interact(
            area,
            ui.make_persistent_id(("touch-sample", sample.key)),
            Sense::click(),
        );
        response.widget_info(|| {
            WidgetInfo::labeled(
                egui::Role::Button,
                ui.is_enabled(),
                format!("{label}, {}", sample.title),
            )
        });
        let width = ui
            .painter()
            .layout_no_wrap(label.clone(), theme.text_font(TextRole::Title), theme.text)
            .size()
            .x;
        let inset = if area.width() < 292. { 10. } else { 14. };
        let caption = Rect::from_min_size(
            pos2(area.left() + inset, area.bottom() - inset - 42.),
            vec2(
                (area.width() - 2. * inset).min(width + 60.),
                Density::Touch.row() - theme.space(Space::P2),
            ),
        );
        let paper = if response.is_pointer_button_down_on() {
            theme.active
        } else if response.hovered() {
            theme.hover
        } else {
            theme.surface(0)
        };
        let radius = caption.height() * 0.5;
        ui.painter().rect_filled(caption, radius, paper);
        let icon = Rect::from_center_size(
            caption.left_center() + Vec2::X * 24.,
            Vec2::splat(Density::Touch.icon()),
        );
        crate::icons::paint(ui.painter(), icon, Icon::Picture, theme.text);
        let mut text = caption;
        text.min.x = icon.right() + 8.;
        text.max.x -= 6.;
        line(ui, text, &label, TextRole::Title, theme.text, theme);
        focus_ring(ui, &response, theme.radius(Radius::Lg), theme);
        self.hub.quick.push((sample.key.into(), area));
        if response.clicked() {
            studio.open(io, sample.key);
        }
        if response.gained_focus() {
            response.scroll_to_me(None);
        }
        response.on_hover_text(&sample.title);
    }
}
