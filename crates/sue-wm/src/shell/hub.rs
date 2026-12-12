//! Sue START: the page Sue opens on when there is work to go back to.
//! It shows the recent projects, newest first, as cards with their
//! pictures, and nothing else.
//!
//! The page (spec section 4, all sizes in points): a column in the middle
//! of the page, at most [`COLUMN`] wide, [`MARGIN`] from the window's
//! edges and from the bar. On top the wordmark "Sue START" with the count
//! of projects at the far right on its baseline, then a hairline the
//! column's width with [`Space::P24`] above and below it, then the cards
//! in a grid of whole cards ([`grid`]). A line of keys is pinned under it
//! all, 24 above the window's bottom, while the window is at least
//! [`KEY_LINE_LEAST_HEIGHT`] tall; the rest scrolls.
//!
//! A project whose file is gone stays on the list greyed out: it cannot
//! be opened, and its Remove takes it off at once (only the list forgets
//! it; no file is touched). Work Sue kept by itself that was never saved
//! shows among them too, so it can be brought back: a click recovers it,
//! and its Discard throws it away (the notice that says so offers Undo).
//! With nothing on the list the page says so under the header, and Sue
//! opens straight into the workspace instead (see [`Shell::boot`]).
//!
//! The keyboard: focus starts on the first card; the arrow keys move it
//! through the grid, Enter opens, Delete takes the card off the list,
//! and the Menu key or Shift+F10 opens the card's menu.
//!
//! The code keeps the name `hub` (and [`HubRow`], [`Shell::hub_open`])
//! from the page it replaced, so ids and settings stay stable; people
//! read Sue START everywhere.

use std::path::PathBuf;

use egui::{Key, Modifiers, Rect, Ui, UiBuilder, Vec2, pos2, vec2};
use sue_platform::FormFactor;

use super::{Shell, ShellIo};
use crate::files::{Thumbs, texture_key};
use crate::icons::Icon;
use crate::menubar::{ItemState, MenuItem};
use crate::ui::{
    Density, FocusScope, RowAction, ScrollView, Space, TextRole, Thumbnail, ThumbnailCard,
    cap_centered_baseline, cap_centered_top, snap, snap_line,
};
use crate::{ShellRequest, Theme};

/// Narrower than this many points, Sue START keeps a margin of 16
/// instead of 48 (a phone).
pub const NARROW: f32 = 560.0;

/// How many recent projects Sue START lists at most.
const RECENT: usize = 12;

/// The widest the column grows.
const COLUMN: f32 = 1200.0;

/// Space between the column and the window's edges, and above the
/// header.
const MARGIN: f32 = 48.0;

/// The least and the most width of a card.
const CARD_WIDTH: std::ops::RangeInclusive<f32> = 232.0..=320.0;

/// Space between cards, both ways.
const GAP: f32 = 16.0;

/// Under this many points of window height the key line hides.
const KEY_LINE_LEAST_HEIGHT: f32 = 480.0;

/// Space between the key line and the window's bottom.
const KEY_LINE_BOTTOM: f32 = 24.0;

/// The columns of the grid in a column `width` wide and the width of each
/// card: as many whole cards of at least 232 as fit with 16 between
/// them, then as wide as fills the column, at most 320 (the grid is then
/// narrower than the column and stays at its left). A column narrower
/// than one card holds one card as wide as it.
#[must_use]
pub fn grid(width: f32) -> (usize, f32) {
    let least = *CARD_WIDTH.start();
    if width < least {
        return (1, width.max(0.0).floor());
    }
    let columns = ((width + GAP) / (least + GAP)).floor().max(1.0) as usize;
    let each = (width - GAP * (columns - 1) as f32) / columns as f32;
    (columns, each.clamp(least, *CARD_WIDTH.end()).floor())
}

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
}

impl Default for HubState {
    fn default() -> Self {
        Self {
            thumbs: Thumbs::new(None),
            makers: false,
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

impl Recent {
    /// What a click on the card does, and what its Remove (or Discard)
    /// does.
    fn acts(&self) -> (HubRow, HubRow) {
        match &self.kept {
            Some(id) => (HubRow::Recover(id.clone()), HubRow::Discard(id.clone())),
            None => (
                HubRow::Open(self.path.clone()),
                HubRow::Remove(self.path.clone()),
            ),
        }
    }
}

/// One key and what it does, for the key line.
struct KeyHint {
    keys: String,
    does: String,
}

/// Where the parts of the page go this frame.
struct Plan {
    /// The column's left edge and width.
    left: f32,
    width: f32,
    /// The grid's columns and the width of a card.
    columns: usize,
    card: Vec2,
    /// The page's scrolled part, and the key line's row under it.
    scroll: Rect,
    key_line: Option<Rect>,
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

    /// The keys the key line names: New (the first studio's), Open and
    /// the command palette, each only where Sue knows a key for it.
    fn start_keys(&self, io: &ShellIo<'_>) -> Vec<KeyHint> {
        let keymap = &self.config.keymap;
        let new = Self::start_new_key(io)
            .and_then(|(_, keys)| keys.chords().first().map(ToString::to_string));
        let open = Self::shown_key(&[], &[&keymap.open_file]);
        // The palette's key has two chords; the line names the shorter
        // (Tab).
        let palette = keymap
            .command_palette
            .chords()
            .iter()
            .map(ToString::to_string)
            .min_by_key(String::len);
        [
            (new, tr!("start-key-new")),
            (Some(open), tr!("start-key-open")),
            (palette, tr!("start-key-palette")),
        ]
        .into_iter()
        .filter_map(|(keys, does)| {
            keys.filter(|keys| !keys.is_empty())
                .map(|keys| KeyHint { keys, does })
        })
        .collect()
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
        let mut ui = root.new_child(
            UiBuilder::new()
                .max_rect(area)
                .id_salt("sue-hub")
                .layout(egui::Layout::top_down(egui::Align::Min)),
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
        let window_height = root.ctx().content_rect().height();
        let recents = self.start_recents(io);
        let keys = self.start_keys(io);
        let plan = Self::start_plan(area, window_height);
        let mut acts = Vec::new();
        let mut walk = Vec::new();
        // The page scrolls above the key line, clipped there.
        let mut scrolled = ui.new_child(UiBuilder::new().max_rect(plan.scroll));
        scrolled.set_clip_rect(plan.scroll.intersect(area));
        density.scope(&mut scrolled, |ui| {
            ScrollView::vertical("sue-hub-start").show(ui, theme, |ui| {
                self.start_page(ui, &plan, &recents, &keys, io, theme, &mut acts, &mut walk);
            });
        });
        if let Some(line) = plan.key_line.filter(|_| !recents.is_empty()) {
            Self::start_key_line(&ui, line, &keys, theme);
        }
        if live {
            Self::start_keyboard(&ui, &walk, &recents, plan.columns, &mut acts);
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

    /// Where the column, the grid and the key line go in `area`.
    fn start_plan(area: Rect, window_height: f32) -> Plan {
        let margin = if area.width() < NARROW {
            Space::P16.pt()
        } else {
            MARGIN
        };
        let width = (area.width() - margin * 2.0).clamp(0.0, COLUMN).floor();
        let left = snap(area.center().x - width / 2.0);
        let (columns, card) = grid(width);
        // The key line: its row is a line of Body text, 24 above the
        // bottom; the page scrolls above it.
        let key_line = (window_height >= KEY_LINE_LEAST_HEIGHT).then(|| {
            let height = TextRole::Body.line_height();
            Rect::from_min_max(
                pos2(area.left(), area.bottom() - KEY_LINE_BOTTOM - height),
                pos2(area.right(), area.bottom() - KEY_LINE_BOTTOM),
            )
        });
        let scroll_bottom = key_line.map_or(area.bottom(), |line| line.top() - Space::P8.pt());
        Plan {
            left,
            width,
            columns,
            card: ThumbnailCard::size_for(card, true),
            scroll: Rect::from_min_max(area.min, pos2(area.right(), scroll_bottom.max(area.top()))),
            key_line,
        }
    }

    /// The scrolled part of the page: the header, then the cards or the
    /// line that says there are none.
    #[allow(clippy::too_many_arguments, reason = "one page and what it reads")]
    fn start_page(
        &mut self,
        ui: &mut Ui,
        plan: &Plan,
        recents: &[Recent],
        keys: &[KeyHint],
        io: &mut ShellIo<'_>,
        theme: &Theme,
        acts: &mut Vec<HubRow>,
        walk: &mut Vec<egui::Response>,
    ) {
        let top = ui.cursor().top();
        let header = Rect::from_min_size(
            pos2(plan.left, top + MARGIN),
            vec2(plan.width, TextRole::Display.line_height()),
        );
        let rule = snap_line(header.bottom() + Space::P24.pt());
        let grid_top = rule + Space::P24.pt();
        let rows = recents.len().div_ceil(plan.columns.max(1));
        let grid_height = if rows == 0 {
            0.0
        } else {
            rows as f32 * plan.card.y + (rows - 1) as f32 * GAP
        };
        // The empty page fills what the window shows; a full one ends a
        // margin under its last row (or clear of the notices).
        let bottom_room = MARGIN.max(self.toasts.covered());
        let height = if recents.is_empty() {
            (plan.scroll.bottom() - top).max(grid_top - top + MARGIN * 2.0)
        } else {
            grid_top - top + grid_height + bottom_room
        };
        let (content, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
        Self::start_header(ui, header, recents.len(), theme);
        ui.painter()
            .hline(plan.left..=plan.left + plan.width, rule, theme.hairline());
        if recents.is_empty() {
            let rest = Rect::from_min_max(pos2(content.left(), grid_top), content.max);
            Self::start_empty(ui, rest, keys, theme);
            return;
        }
        for (index, item) in recents.iter().enumerate() {
            let (row, column) = (index / plan.columns, index % plan.columns);
            let at = pos2(
                plan.left + column as f32 * (plan.card.x + GAP),
                grid_top + row as f32 * (plan.card.y + GAP),
            );
            let rect = Rect::from_min_size(at, plan.card);
            let mut cell = ui.new_child(UiBuilder::new().max_rect(rect));
            self.start_card(&mut cell, item, io, theme, acts, walk);
        }
    }

    /// The wordmark, "Sue" in the text color and "START" in two-tone
    /// silver, and the count of projects at the far right on its
    /// baseline.
    fn start_header(ui: &Ui, row: Rect, count: usize, theme: &Theme) {
        let painter = ui.painter();
        let size = TextRole::Display.size();
        let font = theme.text_font(TextRole::Display);
        let top = cap_centered_top(row.center().y, size);
        let sue = painter.layout_no_wrap(tr!("start-title-sue"), font.clone(), theme.text);
        let baseline = top + baseline_in(&sue);
        let space = painter
            .layout_no_wrap(" ".to_owned(), font.clone(), theme.text)
            .size()
            .x;
        let sue_width = sue.size().x;
        painter.galley(pos2(row.left(), top), sue, theme.text);
        // START in silver: the lower tone, then the shine over its upper
        // half, clipped, so the word looks like polished metal.
        let start = painter.layout_no_wrap(tr!("start-title-start"), font, theme.silver());
        let at = pos2(snap(row.left() + sue_width + space), top);
        let word = Rect::from_min_size(at, start.size());
        let shine = Rect::from_min_max(word.min, pos2(word.max.x, snap(word.center().y)));
        painter.galley(at, start.clone(), theme.silver());
        painter
            .with_clip_rect(shine.intersect(painter.clip_rect()))
            .galley_with_override_text_color(at, start, theme.silver_shine());
        if count > 0 {
            let caption = TextRole::Caption;
            let galley = painter.layout_no_wrap(
                tr!("start-count", count = count),
                theme.text_font(caption),
                theme.text_muted(),
            );
            let at = pos2(
                snap(row.right() - galley.size().x),
                snap(baseline - baseline_in(&galley)),
            );
            painter.galley(at, galley, theme.text_muted());
        }
    }

    /// No recent project: "No recent projects" in the middle of `rest`,
    /// and the key line under it.
    fn start_empty(ui: &Ui, rest: Rect, keys: &[KeyHint], theme: &Theme) {
        let title = ui.painter().layout_no_wrap(
            tr!("start-no-recent"),
            theme.text_font(TextRole::Title),
            theme.text_muted(),
        );
        let line = TextRole::Body.line_height();
        let block = TextRole::Title.line_height() + Space::P8.pt() + line;
        let top = (rest.center().y - block / 2.0).max(rest.top());
        let center = cap_centered_top(
            top + TextRole::Title.line_height() / 2.0,
            TextRole::Title.size(),
        );
        ui.painter().galley(
            pos2(snap(rest.center().x - title.size().x / 2.0), center),
            title,
            theme.text_muted(),
        );
        let row = Rect::from_min_size(
            pos2(
                rest.left(),
                top + TextRole::Title.line_height() + Space::P8.pt(),
            ),
            vec2(rest.width(), line),
        );
        Self::start_key_line(ui, row, keys, theme);
    }

    /// The key line in the middle of `row`: each key in BodyStrong in the
    /// text color, then what it does in Caption muted, all on one
    /// baseline.
    fn start_key_line(ui: &Ui, row: Rect, keys: &[KeyHint], theme: &Theme) {
        let painter = ui.painter();
        let baseline = cap_centered_baseline(row.center().y, TextRole::Body.size());
        let pieces: Vec<_> = keys
            .iter()
            .map(|hint| {
                let keys = painter.layout_no_wrap(
                    hint.keys.clone(),
                    theme.text_font(TextRole::BodyStrong),
                    theme.text,
                );
                let does = painter.layout_no_wrap(
                    hint.does.clone(),
                    theme.text_font(TextRole::Caption),
                    theme.text_muted(),
                );
                (keys, does)
            })
            .collect();
        let between = Space::P8.pt();
        let apart = Space::P32.pt();
        let width: f32 = pieces
            .iter()
            .map(|(keys, does)| keys.size().x + between + does.size().x)
            .sum::<f32>()
            + apart * pieces.len().saturating_sub(1) as f32;
        let mut x = row.center().x - width / 2.0;
        for (keys, does) in pieces {
            let (keys_width, does_width) = (keys.size().x, does.size().x);
            let keys_top = snap(baseline - baseline_in(&keys));
            painter.galley(pos2(snap(x), keys_top), keys, theme.text);
            x += keys_width + between;
            let does_top = snap(baseline - baseline_in(&does));
            painter.galley(pos2(snap(x), does_top), does, theme.text_muted());
            x += does_width + apart;
        }
    }

    /// One card: its picture, name and line, its Remove, its menu.
    fn start_card(
        &mut self,
        ui: &mut Ui,
        item: &Recent,
        io: &mut ShellIo<'_>,
        theme: &Theme,
        acts: &mut Vec<HubRow>,
        walk: &mut Vec<egui::Response>,
    ) {
        let now = crate::unix_now();
        let mut source = None;
        let thumbnail = if item.gone {
            Thumbnail::Placeholder(item.icon)
        } else {
            self.hub
                .thumbs
                .get_for(&item.path, item.page.as_ref())
                .and_then(|(at, thumb)| {
                    source = thumb.source;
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
        let ago = crate::ago(item.when, now);
        let detail = if item.gone {
            tr!("start-missing")
        } else if item.kept.is_some() {
            tr!("start-not-saved", ago = ago)
        } else if let Some([width, height]) = source {
            tr!(
                "start-size-ago",
                width = width.to_string(),
                height = height.to_string(),
                ago = ago
            )
        } else {
            ago
        };
        let label = if item.kept.is_some() {
            tr!("start-discard")
        } else {
            tr!("start-remove")
        };
        let actions = [RowAction::new(Icon::Close, &label)];
        let size = ui.max_rect().size();
        let out = ThumbnailCard::new(("sue-hub-recent", &item.path), &item.title)
            .detail(&detail)
            .thumbnail(thumbnail)
            .size(size)
            .enabled(!item.gone)
            .actions(&actions)
            .actions_always()
            .show(ui, theme);
        let response = out
            .response
            .on_hover_text(sue_platform::shown_path(&item.path));
        let card = response.rect;
        // Where the card's Remove sits when it shows: the end of its
        // footer, as the card lays its actions out.
        let side = Density::Compact.icon_button();
        let footer = ThumbnailCard::footer_height(true);
        let remove_at = Rect::from_center_size(
            pos2(
                card.right() - Space::P8.pt() - side / 2.0,
                card.bottom() - footer / 2.0,
            ),
            Vec2::splat(side),
        );
        let (open, remove) = item.acts();
        self.hub_rows.push((open.clone(), card));
        self.hub_rows.push((remove.clone(), remove_at));
        walk.push(response.clone());
        // A gone file's card is disabled and takes no clicks, so its
        // right-click menu listens over the card's picture (above the
        // footer, which keeps its Remove button).
        let menu_on = if item.gone {
            let picture = Rect::from_min_max(card.min, pos2(card.max.x, card.max.y - footer));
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

    /// The keyboard on the cards: focus starts on the first; the arrow
    /// keys move it (Up and Down by a row); Delete takes the focused card
    /// off the list; the Menu key and Shift+F10 open its menu.
    fn start_keyboard(
        ui: &Ui,
        walk: &[egui::Response],
        recents: &[Recent],
        columns: usize,
        acts: &mut Vec<HubRow>,
    ) {
        let ctx = ui.ctx();
        let mut scope = FocusScope::new("sue-hub");
        for (index, response) in walk.iter().enumerate() {
            if index == 0 {
                scope.add_initial(response);
            } else {
                scope.add(response);
            }
        }
        scope.finish(ctx);
        let Some(focused) = walk.iter().position(egui::Response::has_focus) else {
            return;
        };
        let columns = columns.max(1);
        let last = walk.len() - 1;
        let (left, right, up, down, delete, menu) = ctx.input_mut(|input| {
            let none = Modifiers::NONE;
            (
                input.consume_key(none, Key::ArrowLeft),
                input.consume_key(none, Key::ArrowRight),
                input.consume_key(none, Key::ArrowUp),
                input.consume_key(none, Key::ArrowDown),
                input.consume_key(none, Key::Delete),
                input.consume_key(Modifiers::SHIFT, Key::F10) || input.consume_key(none, Key::Menu),
            )
        });
        let target = if left {
            focused.checked_sub(1)
        } else if right {
            Some((focused + 1).min(last))
        } else if up {
            focused.checked_sub(columns)
        } else if down {
            Some((focused + columns).min(last))
        } else {
            None
        };
        if let Some(target) = target {
            walk[target].request_focus();
        }
        if delete && let Some(item) = recents.get(focused) {
            acts.push(item.acts().1);
        }
        if menu {
            let card = walk[focused].rect;
            let widget = if recents.get(focused).is_some_and(|item| item.gone) {
                walk[focused].id.with("gone-menu")
            } else {
                walk[focused].id
            };
            crate::ui::open_context_menu(
                ctx,
                widget,
                card.left_top() + vec2(0.0, card.height() / 2.0),
            );
        }
    }

    /// A card's right-click menu: Open, Show in Folder, Copy Path and
    /// Remove from the List; Recover and Discard for work Sue kept.
    /// Returns what was picked as an act; Copy Path is done here.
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
            items.push(MenuItem::action(tr!("start-discard-menu"), "discard"));
        } else {
            if !item.gone {
                items.push(MenuItem::action(tr!("start-open"), "open"));
                items.push(MenuItem::action(tr!("start-menu-show-in-folder"), "reveal"));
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

/// How far below its top `galley` has its first baseline.
fn baseline_in(galley: &egui::Galley) -> f32 {
    galley
        .rows
        .first()
        .and_then(|row| row.row.glyphs.first().map(|glyph| row.pos.y + glyph.pos.y))
        .unwrap_or_else(|| galley.size().y)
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

    #[test]
    fn the_grid_fills_the_column_with_whole_cards() {
        // The widest column: four cards of 288.
        assert_eq!(grid(1200.0), (4, 288.0));
        // 1280 wide at 100 percent: 1184 points of column.
        assert_eq!(grid(1184.0), (4, 284.0));
        // Narrower: three, then two, never under 232 nor over 320.
        let (columns, each) = grid(900.0);
        assert_eq!(columns, 3);
        assert!((232.0..=320.0).contains(&each));
        assert_eq!(grid(500.0), (2, 242.0));
        // A column narrower than one card holds one card as wide as it.
        assert_eq!(grid(200.0), (1, 200.0));
        // One card never grows past 320.
        assert_eq!(grid(300.0), (1, 300.0));
        assert_eq!(grid(470.0), (1, 320.0));
    }
}
