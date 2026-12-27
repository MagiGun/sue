//! The preview and the drop use the same layout. No permanent move is
//! made until release. A target that would immediately hide the moved
//! palette is rejected, with a hint for floating it instead.
use super::*;

struct Proposal<P> {
    next: Option<DockLayout<P>>,
    area: Rect,
    marker: Option<Rect>,
    action: String,
}

impl<P: DockPanel> DockLayout<P> {
    fn propose(
        &self,
        panel: P,
        drop: Target<P>,
        hint: Rect,
        together: bool,
        arrange: &dyn Fn(&Self) -> Laid<P>,
    ) -> Proposal<P> {
        let mut next = self.clone();
        next.drag = None;
        match drop {
            Target::Column { side, .. } => next.folded[side.index()] = false,
            Target::Icon => next.hidden[1] = false,
            Target::LeftIcon => next.hidden[0] = false,
            _ => {}
        }
        let action = match drop {
            Target::Join { .. } => tr!("dock-tab-here"),
            Target::Beside { anchor, after } => {
                match (self.find(anchor).is_some_and(|(h, _)| h.is_row()), after) {
                    (true, true) => tr!("dock-place-right"),
                    (true, false) => tr!("dock-place-left"),
                    (false, true) => tr!("dock-place-after"),
                    (false, false) => tr!("dock-place-before"),
                }
            }
            Target::Column {
                side: Side::Left, ..
            } => tr!("dock-column-left"),
            Target::Column {
                side: Side::Right, ..
            } => tr!("dock-column-right"),
            Target::Top => tr!("dock-row-top"),
            Target::Bottom => tr!("dock-row-bottom"),
            Target::Icon => tr!("dock-to-strip"),
            Target::LeftIcon => tr!("dock-pin-left"),
            Target::Float(_) => tr!("dock-float-here"),
        };
        let no_move = |action| Proposal {
            next: None,
            area: hint,
            marker: None,
            action,
        };
        if !next.put_stack(panel, drop, together) {
            return no_move(tr!("dock-keep-place"));
        }
        let joined = matches!(drop, Target::Join { .. });
        let marker = (joined && hint.width() < 5.0).then_some(hint);
        let area = match drop {
            Target::Float(_) => {
                next.set_floating_rect(panel, hint);
                Some(hint)
            }
            Target::LeftIcon => arrange(&next).left_strip,
            Target::Icon => arrange(&next).strip,
            // Dropping on a row of icons adds an icon to that row.
            Target::Top if next.row_folded[Row::Top.index()] => {
                arrange(&next).top_strip.map(|s| s.rect)
            }
            Target::Bottom if next.row_folded[Row::Bottom.index()] => {
                arrange(&next).bottom_strip.map(|s| s.rect)
            }
            _ => {
                let projected = arrange(&next);
                projected
                    .groups
                    .iter()
                    .find(|g| g.active == panel)
                    .map(|g| g.rect)
                    .or_else(|| {
                        projected
                            .float_targets
                            .iter()
                            .find(|(p, _)| *p == panel)
                            .map(|(_, r)| *r)
                    })
            }
        };
        match area {
            Some(area) if area.is_positive() => Proposal {
                next: Some(next),
                area,
                marker,
                action,
            },
            _ => no_move(tr!("dock-no-space")),
        }
    }

    /// A labeled preview in the exact area a valid drop will occupy.
    /// The caller lays out the proposal with its usual visibility rules.
    pub fn drop_ui(
        &mut self,
        ui: &Ui,
        laid: &Laid<P>,
        title: &dyn Fn(P) -> String,
        theme: &Theme,
        arrange: &dyn Fn(&Self) -> Laid<P>,
    ) {
        let Some(Drag::Panel {
            panel,
            from,
            at,
            floating,
        }) = self.drag
        else {
            return;
        };
        let (seen, down, release, cancel, force_float, group_key) = ui.input(|i| {
            (
                i.pointer.interact_pos().or(i.pointer.latest_pos()),
                i.pointer.primary_down(),
                i.pointer.button_released(egui::PointerButton::Primary),
                Self::drag_cancelled(i) || i.pointer.secondary_pressed(),
                i.modifiers.ctrl,
                i.modifiers.shift,
            )
        });
        let at = seen.unwrap_or(at);
        if cancel || (!down && !release) {
            self.cancel_drag();
            ui.ctx().request_repaint();
            return;
        }
        self.drag = Some(Drag::Panel {
            panel,
            from,
            at,
            floating,
        });
        if (at - from).length() < DRAG_START {
            if !down {
                self.drag = None;
            }
            return;
        }
        let count = self.stack_tabs(panel).len();
        let together = group_key && count > 1;
        let (mut drop, mut hint) = self.drop_at(laid, at, panel);
        if let Target::Join { anchor, .. } = drop
            && self.floating.iter().any(|(p, _)| *p == anchor)
        {
            // Reordering within a tab strip is handled by TabStrip.
            // This is a new arrival over a different floating group.
            let order = self.stack_tabs(anchor);
            let mut tabs = order
                .iter()
                .copied()
                .filter_map(|p| {
                    let pass = ui.ctx().cumulative_pass_nr();
                    let (_, r) = ui
                        .data(|data| data.get_temp::<(u64, Rect)>(tab_place_id(p.key())))
                        .filter(|(n, r)| *n == pass && hint.intersects(*r))?;
                    Some((p, r))
                })
                .collect::<Vec<_>>();
            tabs.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
            if let Some((target, marker)) = tab_insertion(hint, &order, &tabs, at) {
                drop = target;
                hint = marker;
            }
        }
        if force_float || matches!(drop, Target::Float(_)) {
            if floating.is_some() && count == 1 {
                // Already moving with the floating window's header.
                if !down {
                    self.drag = None
                }
                return;
            }
            let bounds = ui.clip_rect();
            let preferred = if together {
                floating.map_or_else(|| panel.float_size(), |r| r.size())
            } else {
                panel.float_size()
            };
            let size = preferred.min(bounds.size().max(Vec2::ZERO));
            let min = (at - vec2(30.0, 10.0))
                .max(bounds.min)
                .min(bounds.max - size);
            drop = Target::Float(min);
            hint = Rect::from_min_size(min, size);
        }
        let proposal = self.propose(panel, drop, hint, together, arrange);
        if !down {
            if let Some(next) = proposal.next {
                *self = next;
            }
            self.drag = None;
            ui.ctx().request_repaint();
            return;
        }
        let valid = proposal.next.is_some();
        ui.ctx().set_cursor_icon(if valid {
            CursorIcon::Grabbing
        } else {
            CursorIcon::NotAllowed
        });
        let painter = ui
            .ctx()
            .layer_painter(LayerId::new(Order::Tooltip, Id::unique("sue-dock-drop")));
        let ink = theme.text;
        if valid {
            painter.rect_filled(proposal.area, 0.0, ink.gamma_multiply(0.12));
            painter.rect_stroke(
                proposal.area,
                0.0,
                Stroke::new(1.5, ink),
                StrokeKind::Inside,
            );
            if let Some(marker) = proposal.marker {
                painter.rect_filled(marker, 0.0, ink);
            }
        }
        let help = if count > 1 && !together {
            tr!("dock-drag-stack-help")
        } else if force_float {
            tr!("dock-drag-cancel")
        } else {
            tr!("dock-drag-help")
        };
        let who = if together {
            tr!("dock-stack-count", count = count)
        } else {
            title(panel)
        };
        let name = format!("{}   /   {}", who, proposal.action);
        let label = painter.layout_no_wrap(name, theme.font(theme.small_size), ink);
        let help = painter.layout_no_wrap(help, theme.font(theme.small_size), theme.text_muted());
        let bounds = ui.ctx().content_rect().shrink(4.0);
        let size = vec2(
            label.size().x.max(help.size().x) + 20.0,
            label.size().y + help.size().y + 14.0,
        );
        let x = if at.x + size.x + 16.0 <= bounds.right() {
            at.x + 16.0
        } else {
            at.x - size.x - 16.0
        };
        let y = if at.y + size.y + 16.0 <= bounds.bottom() {
            at.y + 16.0
        } else {
            at.y - size.y - 16.0
        };
        let ghost = Rect::from_min_size(pos2(x, y).max(bounds.min), size);
        painter.rect_filled(ghost, theme.control_radius, theme.panel);
        painter.rect_stroke(
            ghost,
            theme.control_radius,
            theme.hairline(),
            StrokeKind::Inside,
        );
        let text_at = ghost.min + vec2(10.0, 6.0);
        let next = text_at + vec2(0.0, label.size().y + 2.0);
        painter.galley(text_at, label, ink);
        painter.galley(next, help, theme.text_muted());
    }
}
