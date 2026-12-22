//! Floating stacks share the same tab logic as the dock. Every member
//! still has a float rectangle, so a hidden tab can reappear independently
//! and single-palette layouts need no conversion.

use super::*;

impl<P: DockPanel> DockLayout<P> {
    /// All members, including temporarily hidden tabs. Moving the group
    /// should not strand a palette that only appears for another tool.
    pub fn stack_tabs(&self, panel: P) -> Vec<P> {
        if let Some((holder, index)) = self.find(panel) {
            let groups = match holder {
                Holder::Column(side, column) => &self.columns(side)[column].groups,
                Holder::Top => &self.top,
                Holder::Bottom => &self.bottom,
            };
            return groups[index].tabs.clone();
        }
        self.float_stack(panel)
            .map_or_else(|| vec![panel], |g| g.tabs.clone())
    }

    /// The selected visible member of a floating stack, or the single
    /// palette itself. Only that member draws a window.
    pub fn floating_front(&self, panel: P, visible: &dyn Fn(P) -> bool) -> Option<P> {
        match self.float_stack(panel) {
            Some(group) => group.current(visible),
            None => visible(panel).then_some(panel),
        }
    }

    pub(super) fn float_stack(&self, panel: P) -> Option<&Group<P>> {
        self.float_tabs.iter().find(|g| g.tabs.contains(&panel))
    }

    fn floating_rect(&self, panel: P) -> Option<Rect> {
        self.floating
            .iter()
            .find(|(p, _)| *p == panel)
            .map(|(_, rect)| *rect)
    }

    /// Resize and move a whole window without changing its active tab.
    pub fn set_floating_rect(&mut self, panel: P, rect: Rect) {
        let members = self.float_tabs.iter().find(|g| g.tabs.contains(&panel));
        for (tab, position) in &mut self.floating {
            if *tab == panel || members.is_some_and(|g| g.tabs.contains(tab)) {
                *position = rect;
            }
        }
    }

    /// Joins a floating stack at a tab or after its last member. Used
    /// both to dock on a floating window and to reorder its tabs.
    pub(super) fn join_float(&mut self, panel: P, anchor: P, before: bool) {
        let Some(rect) = self.floating_rect(anchor) else {
            return;
        };
        if !panel.joins() || !anchor.joins() || panel == anchor {
            return;
        }
        let rolled = self.rolled.contains(&anchor);
        self.remove(panel);
        self.floating.push((panel, rect));
        if rolled {
            self.rolled.push(panel);
        }
        match self
            .float_tabs
            .iter_mut()
            .find(|g| g.tabs.contains(&anchor))
        {
            Some(group) => insert(group, panel, anchor, before),
            None => {
                let mut group = Group::one(anchor, 1.0);
                insert(&mut group, panel, anchor, before);
                self.float_tabs.push(group);
            }
        }
    }

    /// Move a tab or the whole group. An anchor inside the group would
    /// disappear during removal, so such a drop is rejected unchanged.
    pub(super) fn put_stack(&mut self, panel: P, target: Target<P>, together: bool) -> bool {
        let members = if together {
            self.stack_tabs(panel)
        } else {
            vec![panel]
        };
        let anchor = match target {
            Target::Join { anchor, .. }
            | Target::Beside { anchor, .. }
            | Target::Column {
                beside: Some((anchor, _)),
                ..
            } => Some(anchor),
            _ => None,
        };
        if anchor.is_some_and(|a| members.contains(&a)) {
            return false;
        }
        if members.len() == 1 {
            self.put(panel, target);
            return true;
        }
        if !members.iter().all(|p| p.joins()) {
            return false;
        }
        if matches!(target, Target::Icon | Target::LeftIcon) {
            for (index, &tab) in members.iter().enumerate() {
                self.put(tab, target);
                if index > 0 {
                    self.icon_joined.push(tab);
                }
            }
            self.tidy_icons();
            return true;
        }
        let Some(&first) = members.first() else {
            return false;
        };
        self.put(first, target);
        let mut after = first;
        for &tab in &members[1..] {
            // Keep the sequence together at the insertion slot, even
            // when other tabs follow it in the destination.
            let tabs = self.stack_tabs(first);
            let next = tabs
                .iter()
                .position(|p| *p == after)
                .and_then(|at| tabs.get(at + 1))
                .copied();
            let (anchor, before) = next.map_or((after, false), |p| (p, true));
            self.put(tab, Target::Join { anchor, before });
            after = tab;
        }
        self.choose(panel);
        true
    }

    /// After reading the per-palette rectangles, link the members of
    /// each valid stack. Never take a palette out of a dock on load.
    pub(super) fn read_stacks(&mut self, groups: Vec<Group<P>>) {
        let mut used = Vec::new();
        for mut group in groups {
            let active = group.tabs.get(group.active).copied();
            group.tabs.retain(|p| {
                if !p.joins() || self.floating_rect(*p).is_none() || used.contains(p) {
                    return false;
                }
                used.push(*p);
                true
            });
            if group.tabs.len() >= 2 {
                group.active = group
                    .tabs
                    .iter()
                    .position(|p| Some(*p) == active)
                    .unwrap_or(0);
                let first = group.tabs[0];
                let rect = self
                    .floating_rect(first)
                    .expect("a floating stack has a rectangle");
                self.float_tabs.push(group);
                self.set_floating_rect(first, rect);
            }
        }
    }

    /// Keep the first usable placement of each palette in an imported
    /// workspace. Loading a duplicate widget twice would share input ids
    /// and could route a pen-down to the wrong layer.
    pub(super) fn unique_placements(&mut self) {
        let mut seen = Vec::new();
        let mut take = |p: P| {
            if seen.contains(&p) {
                false
            } else {
                seen.push(p);
                true
            }
        };
        let mut tidy = |groups: &mut Vec<Group<P>>| {
            groups.retain_mut(|group| {
                let active = group.tabs.get(group.active).copied();
                group.tabs.retain(|p| take(*p));
                group.active = group
                    .tabs
                    .iter()
                    .position(|p| Some(*p) == active)
                    .unwrap_or(0);
                if !group.weight.is_finite() || group.weight <= 0.0 || group.weight > 1.0e6 {
                    group.weight = 1.0;
                }
                !group.tabs.is_empty()
            });
        };
        for columns in [&mut self.left, &mut self.right] {
            columns.retain_mut(|col| {
                tidy(&mut col.groups);
                col.width = col.width.min(32768.0);
                !col.groups.is_empty()
            });
        }
        tidy(&mut self.top);
        tidy(&mut self.bottom);
        for floating in [&mut self.floating, &mut self.windows] {
            floating.retain(|(p, r)| {
                r.is_finite()
                    && r.is_positive()
                    && r.width() <= 32768.0
                    && r.height() <= 32768.0
                    && r.min.x.abs() <= 1.0e6
                    && r.min.y.abs() <= 1.0e6
                    && take(*p)
            });
        }
        self.iconized.retain(|p| take(*p));
        self.left_pins.retain(|p| self.iconized.contains(p));
    }
}

fn insert<P: DockPanel>(group: &mut Group<P>, panel: P, anchor: P, before: bool) {
    let end = group.tabs.len();
    let index = if before {
        group.tabs.iter().position(|p| *p == anchor).unwrap_or(end)
    } else {
        end
    };
    group.tabs.insert(index, panel);
    group.active = index;
}
