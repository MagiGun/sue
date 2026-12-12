//! Sue START: the page Sue opens on when there is work to go back to.
//! It shows the recent projects, newest first, as cards with their
//! pictures, and nothing else. A project whose file is gone stays on the
//! list greyed out: it cannot be opened, and its Remove takes it off at
//! once (only the list forgets it; no file is touched). Work Sue kept by
//! itself that was never saved shows among them too, so it can be brought
//! back: a click recovers it, and its Discard throws it away (the notice
//! that says so offers Undo). With nothing on
//! the list the page says so in one line, and Sue opens straight into the
//! workspace instead (see [`Shell::boot`]).
//!
//! The code keeps the name `hub` (and [`HubRow`], [`Shell::hub_open`])
//! from the page it replaced, so ids and settings stay stable; people
//! read Sue START everywhere.

use std::path::PathBuf;

use egui::{Align, Align2, Layout, Rect, Ui, UiBuilder, Vec2, pos2, vec2};
use sue_platform::FormFactor;

use super::{Shell, ShellIo};
use crate::files::{Thumbs, texture_key};
use crate::icons::Icon;
use crate::menubar::{ItemState, MenuItem};
use crate::ui::{
    Density, FocusScope, ListRow, Roving, RowAction, Space, TextRole, Thumbnail, ThumbnailCard,
};
use crate::{ShellRequest, Theme};

/// Narrower than this many points, Sue START lays out as on a phone:
/// tighter margins and smaller cards.
pub const NARROW: f32 = 560.0;

/// How many recent projects Sue START lists at most.
const RECENT: usize = 12;

/// The widest the list grows; past it the page keeps a calm column in
/// the middle.
const COLUMN: f32 = 1240.0;

/// What a part of a recent project's card does when clicked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubRow {
    /// The card: opens the project (only while its file is there).
    Open(PathBuf),
    /// The card's Remove: takes the project off the list at once.
    Remove(PathBuf),
    /// The card of work Sue kept that was never saved: brings it back.
    Recover(String),
    /// The Discard of work Sue kept: throws it away, with an Undo.
    Discard(String),
    /// The card's Show in Folder: the file selected in the file manager.
    Reveal(PathBuf),
}

/// Sue START's state between frames.
pub(super) struct HubState {
    /// The cards' pictures, made in the background.
    thumbs: Thumbs,
    /// The studios' own thumbnail makers were handed to [`Self::thumbs`].
    makers: bool,
    /// This frame's controls in reading order, for the arrow keys.
    walk: Vec<egui::Response>,
}

impl Default for HubState {
    fn default() -> Self {
        Self {
            thumbs: Thumbs::new(None),
            makers: false,
            walk: Vec::new(),
        }
    }
}

/// A recent project as Sue START shows it.
struct Recent {
    path: PathBuf,
    title: String,
    when: u64,
    page: Option<crate::AppletId>,
    icon: Icon,
    gone: bool,
    /// Work Sue kept, by its id: it is recovered or discarded.
    kept: Option<String>,
}

impl Shell {
    /// The recent projects Sue START lists, newest first, at most
    /// [`RECENT`].
    fn start_recents(&self, io: &ShellIo<'_>) -> Vec<Recent> {
        let mut recent: Vec<Recent> = io
            .work
            .recent()
            .map(|file| Recent {
                path: file.path.clone(),
                title: file.title(),
                when: file.last(),
                page: file.page.clone(),
                icon: if file.is_project() {
                    Icon::Projects
                } else {
                    Icon::Picture
                },
                gone: !sue_platform::fs::exists(&file.path),
                kept: None,
            })
            .collect();
        recent.extend(
            io.work
                .unsaved()
                .filter(|kept| Self::kept_is_ours(io, kept))
                .map(|kept| Recent {
                    path: kept.file.clone(),
                    title: kept.title(),
                    when: kept.at,
                    page: kept.page.clone(),
                    icon: Icon::Recover,
                    gone: false,
                    kept: Some(kept.id.clone()),
                }),
        );
        recent.sort_by_key(|item| std::cmp::Reverse(item.when));
        recent.truncate(RECENT);
        recent
    }

    /// `true` when kept work belongs to a studio or tool that is here.
    fn kept_is_ours(io: &ShellIo<'_>, kept: &crate::Autosave) -> bool {
        kept.page
            .as_ref()
            .is_some_and(|page| io.applets.manifest(page).is_some())
    }

    /// `true` when Sue START has a recent project to show.
    pub(super) fn start_has_recents(&self, io: &ShellIo<'_>) -> bool {
        io.work.recent().next().is_some()
            || io.work.unsaved().any(|kept| Self::kept_is_ours(io, kept))
    }

    /// Sue START: its name, then the recent projects.
    pub(super) fn hub_ui(
        &mut self,
        root: &mut Ui,
        area: Rect,
        io: &mut ShellIo<'_>,
        theme: &Theme,
    ) {
        root.painter().rect_filled(area, 0.0, theme.surface(0));
        self.hub_rows.clear();
        self.hub.walk.clear();
        if !self.hub.makers {
            for (manifest, applet) in io.applets.iter() {
                if let Some(maker) = applet.thumbnail() {
                    self.hub.thumbs.set_maker(manifest.id.clone(), maker);
                }
            }
            self.hub.makers = true;
        }
        // A page on its way in takes no clicks on the page under it.
        let live = self.page.is_none();
        let touch = self.form_factor() != FormFactor::Desktop;
        let narrow = area.width() < NARROW;
        let mut ui = root.new_child(
            UiBuilder::new()
                .max_rect(area)
                .id_salt("sue-hub")
                .layout(Layout::top_down(Align::Min)),
        );
        ui.set_clip_rect(area);
        if !live {
            ui.disable();
        }
        let density = if touch {
            Density::Touch
        } else {
            Density::Regular
        };
        let mut acts = Vec::new();
        density.scope(&mut ui, |ui| {
            self.start_page(ui, area, io, theme, narrow, &mut acts)
        });
        // The keyboard: Tab is the command palette's, so the arrow keys
        // walk the cards in reading order; Enter or Space opens one.
        if live {
            let mut scope = FocusScope::new("sue-hub").roving(Roving::Both);
            for (index, response) in self.hub.walk.drain(..).enumerate() {
                if index == 0 {
                    scope.add_initial(&response);
                } else {
                    scope.add(&response);
                }
            }
            scope.finish(root.ctx());
        }
        if self.hub.thumbs.poll() {
            root.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        if live {
            for act in acts {
                self.hub_act(act, io);
            }
        }
    }

    /// The page in `area`: the name, then the cards or the empty line.
    fn start_page(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        io: &mut ShellIo<'_>,
        theme: &Theme,
        narrow: bool,
        acts: &mut Vec<HubRow>,
    ) {
        let margin = theme.space(if narrow { Space::P16 } else { Space::P48 });
        let gap = theme.space(if narrow { Space::P8 } else { Space::P12 });
        let recents = self.start_recents(io);
        egui::ScrollArea::vertical()
            .id_salt("sue-hub-start")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let room = (ui.available_width() - margin * 2.0).max(0.0);
                let width = room.min(COLUMN);
                let left = area.left() + margin + (room - width) / 2.0;
                let top = ui.cursor().top() + margin * if narrow { 1.0 } else { 0.8 };
                let mut column = ui.new_child(
                    UiBuilder::new()
                        .max_rect(Rect::from_min_size(
                            pos2(left, top),
                            vec2(width, f32::INFINITY),
                        ))
                        .layout(Layout::top_down(Align::Min)),
                );
                column.spacing_mut().item_spacing = Vec2::splat(gap);
                Self::start_title(&mut column, width, theme);
                column.add_space(gap);
                if recents.is_empty() {
                    self.start_empty(&mut column, width, io, theme);
                } else {
                    self.start_cards(&mut column, width, &recents, io, theme, narrow, acts);
                }
                // Room at the end for the notices, so nothing has to stay
                // under them: the page scrolls clear of the stack.
                column.add_space(margin.max(self.toasts.covered()));
                let used = column.min_rect();
                ui.allocate_space(vec2(
                    ui.available_width(),
                    used.bottom() - ui.cursor().top(),
                ));
            });
    }

    /// The page's name: "Sue" in the title color, "START" in two-tone
    /// silver.
    fn start_title(ui: &mut Ui, width: f32, theme: &Theme) {
        let font = theme.text_font(TextRole::Display);
        let height = Density::of(ui)
            .icon_button()
            .max(theme.text_size(TextRole::Display) * 1.4);
        let (row, _) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
        let painter = ui.painter();
        let sue = painter.layout_no_wrap(tr!("start-title-sue"), font.clone(), theme.text);
        let space = painter
            .layout_no_wrap(" ".to_owned(), font.clone(), theme.text)
            .size()
            .x;
        let sue_width = sue.size().x;
        let y = row.center().y;
        painter.galley(pos2(row.left(), y - sue.size().y / 2.0), sue, theme.text);
        // START in silver: the lower tone, then the shine over its upper
        // half, clipped, so the word looks like polished metal.
        let start = painter.layout_no_wrap(tr!("start-title-start"), font, theme.silver());
        let at = pos2(row.left() + sue_width + space, y - start.size().y / 2.0);
        let word = Rect::from_min_size(at, start.size());
        let shine = Rect::from_min_max(word.min, pos2(word.max.x, word.center().y));
        painter.galley(at, start.clone(), theme.silver());
        painter
            .with_clip_rect(shine.intersect(painter.clip_rect()))
            .galley_with_override_text_color(at, start, theme.silver_shine());
    }

    /// No recent project: one calm line, naming the keys that make and
    /// open one where Sue knows them.
    fn start_empty(&self, ui: &mut Ui, width: f32, io: &ShellIo<'_>, theme: &Theme) {
        let open = Self::shown_key(&[], &[&self.config.keymap.open_file]);
        let new = Self::start_new_key(io).map(|(_, keys)| keys.to_string());
        let text = match new {
            Some(new) if !new.is_empty() && !open.is_empty() => {
                tr!("start-empty-keys", new = new, open = open)
            }
            _ => tr!("start-empty"),
        };
        let font = theme.text_font(TextRole::Body);
        let (row, _) = ui.allocate_exact_size(
            vec2(width, theme.text_size(TextRole::Body) * 2.0),
            egui::Sense::hover(),
        );
        ui.painter().text(
            row.left_center(),
            Align2::LEFT_CENTER,
            text,
            font,
            theme.text_muted(),
        );
    }

    /// The recent projects as cards with their pictures, in rows.
    #[allow(clippy::too_many_arguments, reason = "one section of the page")]
    fn start_cards(
        &mut self,
        ui: &mut Ui,
        width: f32,
        recents: &[Recent],
        io: &mut ShellIo<'_>,
        theme: &Theme,
        narrow: bool,
        acts: &mut Vec<HubRow>,
    ) {
        let density = Density::of(ui);
        let gap = ui.spacing().item_spacing.x;
        let least = theme.space(Space::P48) * if narrow { 3.5 } else { 4.5 };
        let columns = ((width + gap) / (least + gap)).floor().max(1.0) as usize;
        let each = ((width - gap * (columns - 1) as f32) / columns as f32).floor();
        let footer = ListRow::height(theme, density, true);
        let size = vec2(each, (each * 0.75).round() + footer);
        let now = crate::unix_now();
        let remove = tr!("start-remove");
        let actions = [RowAction::new(Icon::Close, &remove)];
        let discard = tr!("start-discard");
        let kept_actions = [RowAction::new(Icon::Close, &discard)];
        for chunk in recents.chunks(columns) {
            ui.horizontal(|ui| {
                for item in chunk {
                    let thumbnail = if item.gone {
                        Thumbnail::Placeholder(item.icon)
                    } else {
                        self.hub
                            .thumbs
                            .get_for(&item.path, item.page.as_ref())
                            .and_then(|(at, thumb)| {
                                io.textures
                                    .texture(
                                        texture_key(&item.path.display().to_string()),
                                        at.max(1),
                                        thumb.size,
                                        4,
                                        &thumb.pixels,
                                        false,
                                    )
                                    .map(|texture| Thumbnail::Picture(texture, thumb.size))
                            })
                            .unwrap_or(Thumbnail::Placeholder(item.icon))
                    };
                    let detail = if item.gone {
                        tr!("start-missing")
                    } else if item.kept.is_some() {
                        tr!("start-not-saved", ago = crate::ago(item.when, now))
                    } else {
                        crate::ago(item.when, now)
                    };
                    let out = ThumbnailCard::new(("sue-hub-recent", &item.path), &item.title)
                        .detail(&detail)
                        .thumbnail(thumbnail)
                        .size(size)
                        .enabled(!item.gone)
                        .actions(if item.kept.is_some() {
                            &kept_actions
                        } else {
                            &actions
                        })
                        .actions_always()
                        .show(ui, theme);
                    let response = out
                        .response
                        .on_hover_text(sue_platform::shown_path(&item.path));
                    let card = response.rect;
                    // Where the card's Remove sits: the end of its footer,
                    // as the card lays its actions out.
                    let side = density.min_hit().min(footer);
                    let remove_at = Rect::from_center_size(
                        pos2(
                            card.right() - theme.space(Space::P4) - side / 2.0,
                            card.bottom() - footer / 2.0,
                        ),
                        Vec2::splat(side),
                    );
                    let (open, remove) = match &item.kept {
                        Some(id) => (HubRow::Recover(id.clone()), HubRow::Discard(id.clone())),
                        None => (
                            HubRow::Open(item.path.clone()),
                            HubRow::Remove(item.path.clone()),
                        ),
                    };
                    self.hub_rows.push((open.clone(), card));
                    self.hub_rows.push((remove.clone(), remove_at));
                    if !item.gone {
                        self.hub.walk.push(response.clone());
                    }
                    // A gone file's card is disabled and takes no clicks, so
                    // its right-click menu listens over the card's picture
                    // (above the footer, which keeps its Remove button).
                    let menu_on = if item.gone {
                        let picture =
                            Rect::from_min_max(card.min, pos2(card.max.x, card.max.y - footer));
                        ui.interact(picture, response.id.with("gone-menu"), egui::Sense::click())
                    } else {
                        response.clone()
                    };
                    if let Some(act) = Self::start_card_menu(ui, &menu_on, item, theme) {
                        acts.push(act);
                    }
                    if out.action == Some(0) {
                        acts.push(remove);
                    } else if response.clicked() && !item.gone {
                        acts.push(open);
                    }
                }
            });
        }
    }

    /// A card's right-click menu: Open, Show in Folder, Copy Path and
    /// Remove from the List; Recover and Discard for work Sue kept. Returns what was
    /// picked as an act; Copy Path is done here.
    fn start_card_menu(
        ui: &Ui,
        response: &egui::Response,
        item: &Recent,
        theme: &Theme,
    ) -> Option<HubRow> {
        let items = Self::start_card_items(item);
        let picked = crate::ui::context_menu(ui, response, &items, &|_| ItemState::on(), theme)?;
        match picked.as_str() {
            "open" => Some(HubRow::Open(item.path.clone())),
            "reveal" => Some(HubRow::Reveal(item.path.clone())),
            "copy-path" => {
                ui.ctx().copy_text(item.path.display().to_string());
                None
            }
            "remove" => Some(HubRow::Remove(item.path.clone())),
            "recover" => item.kept.clone().map(HubRow::Recover),
            "discard" => item.kept.clone().map(HubRow::Discard),
            _ => None,
        }
    }

    /// The rows of a card's right-click menu.
    fn start_card_items(item: &Recent) -> Vec<MenuItem> {
        let mut items = Vec::new();
        if item.kept.is_some() {
            items.push(MenuItem::action(tr!("start-recover"), "recover"));
            items.push(MenuItem::Separator);
            items.push(MenuItem::action(tr!("start-discard"), "discard"));
        } else {
            if !item.gone {
                items.push(MenuItem::action(tr!("start-open"), "open"));
                items.push(MenuItem::action(tr!("start-show-in-folder"), "reveal"));
            }
            items.push(MenuItem::action(tr!("start-copy-path"), "copy-path"));
            items.push(MenuItem::Separator);
            items.push(MenuItem::action(tr!("start-remove"), "remove"));
        }
        items
    }

    /// Does what Sue START was asked to.
    fn hub_act(&mut self, act: HubRow, io: &mut ShellIo<'_>) {
        match act {
            HubRow::Open(path) => {
                if sue_platform::fs::exists(&path) {
                    io.requests.push(ShellRequest::OpenFile(path));
                }
            }
            // Off the list at once: no question, and no file is touched.
            HubRow::Remove(path) => io.requests.push(ShellRequest::Forget(path)),
            HubRow::Recover(id) => io.requests.push(ShellRequest::Recover(id)),
            HubRow::Discard(id) => io.requests.push(ShellRequest::Discard(id)),
            HubRow::Reveal(path) => io.requests.push(ShellRequest::Command(format!(
                "reveal-file:{}",
                path.display()
            ))),
        }
        self.touch();
    }

    /// `true` while Sue START's pictures are still being made (it takes
    /// in those that are done).
    pub fn hub_working(&mut self) -> bool {
        self.hub.thumbs.poll()
    }

    /// `true` when Sue START holds a finished picture of `path` (asking
    /// starts one in the background if there is none).
    pub fn hub_has_thumbnail(&mut self, path: &std::path::Path) -> bool {
        self.hub.thumbs.get(path).is_some()
    }
}

#[cfg(test)]
mod menu_tests {
    use super::*;

    fn commands(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Action { command, .. } => Some(command.clone()),
                _ => None,
            })
            .collect()
    }

    fn recent(gone: bool, kept: Option<&str>) -> Recent {
        Recent {
            path: PathBuf::from("a.sue"),
            title: "a".to_owned(),
            when: 0,
            page: None,
            icon: Icon::Projects,
            gone,
            kept: kept.map(str::to_owned),
        }
    }

    #[test]
    fn a_cards_right_click_menu_fits_what_the_card_is() {
        assert_eq!(
            commands(&Shell::start_card_items(&recent(false, None))),
            ["open", "reveal", "copy-path", "remove"]
        );
        // A gone file cannot be opened or shown, only copied or forgotten.
        assert_eq!(
            commands(&Shell::start_card_items(&recent(true, None))),
            ["copy-path", "remove"]
        );
        // Work Sue kept is recovered, or thrown away.
        assert_eq!(
            commands(&Shell::start_card_items(&recent(false, Some("k")))),
            ["recover", "discard"]
        );
    }
}
