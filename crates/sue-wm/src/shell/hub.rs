//! Sue START is a launcher and a way back to the active workspace.
//! Draw uses the first studio, New and Open use its existing commands.
//! Studios supply real templates and may offer one editable example.
//! The keyboard starts at the first recent project or at Draw.

mod back;
mod library;
mod touch;
mod welcome;

use std::path::PathBuf;

use egui::{Key, Modifiers, Rect, Ui, UiBuilder, Vec2, pos2, vec2};
use sue_platform::FormFactor;

use super::{Shell, ShellIo};
use crate::files::{Thumbs, texture_key};
use crate::icons::Icon;
use crate::menubar::{ItemState, MenuItem};
use crate::ui::{
    Density, FocusScope, Roving, RowAction, SIDEBAR_WIDTH, ScrollView, SidebarButton, Space,
    TextRole, Thumbnail, ThumbnailCard, cap_centered_top, sidebar_button, snap,
};
use crate::{ShellRequest, Theme};

/// Narrower than this many points, Sue START keeps a margin of 16
/// instead of 36 (a phone).
pub const NARROW: f32 = 560.0;

/// How many recent projects Sue START lists at most.
const RECENT: usize = 12;

/// The widest the column grows.
const COLUMN: f32 = 1200.0;

/// Space between the column and the window's edges, and above the
/// header.
const MARGIN: f32 = 36.0;

/// The least and the most width of a card.
const CARD_WIDTH: std::ops::RangeInclusive<f32> = 232.0..=320.0;

/// Space between cards, both ways.
const GAP: f32 = 16.0;
const LIST_HEIGHT: f32 = 68.0;

/// Narrower than this many points, Sue START's side bar shows its
/// buttons' icons alone.
pub const ICONS_ONLY: f32 = 720.0;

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

/// What a part of Sue START does when clicked: a recent project's card
/// and its parts, or a button of the side bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubRow {
    /// The card: opens the project (only while its file is there).
    Open(PathBuf),
    /// The card's Remove: takes the project off the list at once, with an
    /// Undo.
    Remove(PathBuf),
    /// Add to or remove from the user's favorites.
    Star(PathBuf),
    /// Edit labels for a saved file.
    Labels(PathBuf),
    /// The card of work Sue kept that was never saved: brings it back.
    Recover(String),
    /// The Discard of work Sue kept: throws it away, with an Undo.
    Discard(String),
    /// The card's Show in Folder: the file selected in the file manager.
    Reveal(PathBuf),
    /// A button of the side bar: runs its command.
    Button(StartButton),
}

/// A button of Sue START's side bar, by what it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StartButton {
    /// Open or return to the main studio.
    Draw,
    /// Inspect recovery points without replacing the open project.
    Recovery,
    /// The workspace's New: the New dialog, as `Ctrl+N`.
    New,
    /// The system's open dialog, as `Ctrl+O`.
    Open,
    /// The command palette, as `Tab`.
    Palette,
    /// Settings, as `Ctrl+,`.
    Settings,
    /// The About Sue dialog.
    About,
}

/// Sue START's state between frames.
pub(super) struct HubState {
    /// The cards' pictures, made in the background.
    thumbs: Thumbs,
    /// The studios' own thumbnail makers were handed to [`Self::thumbs`].
    makers: bool,
    /// Where the last frame drew each button of the side bar.
    buttons: Vec<(StartButton, Rect)>,
    tab: touch::Tab,
    /// Paint only supplies a preview once. Layers are made on demand.
    cover: Option<crate::files::Thumb>,
    quick: Vec<(String, Rect)>,
    library: library::Library,
    search: String,
    search_rect: Option<Rect>,
    /// None follows the available space, an explicit choice lasts this session.
    list: Option<bool>,
    view_rect: Option<Rect>,
    // Avoid polling a drive on each scroll or pointer move.
    availability: std::collections::HashMap<
        PathBuf,
        (
            sue_platform::time::Instant,
            Option<sue_platform::fs::Metadata>,
        ),
    >,
}

impl Default for HubState {
    fn default() -> Self {
        Self {
            thumbs: Thumbs::new(None),
            makers: false,
            buttons: Vec::new(),
            tab: touch::Tab::default(),
            cover: None,
            quick: Vec::new(),
            library: library::Library::default(),
            search: String::new(),
            search_rect: None,
            list: None,
            view_rect: None,
            availability: Default::default(),
        }
    }
}

impl HubState {
    pub(super) fn leave(&mut self) {
        self.tab = touch::Tab::default();
        self.search.clear();
        self.library = library::Library::default();
        self.availability.clear();
        self.quick.clear();
        self.search_rect = None;
        self.view_rect = None;
    }
}

/// A button of the side bar as this frame shows it.
struct Side {
    what: StartButton,
    icon: Icon,
    label: String,
    hint: String,
    keys: String,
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
    fn acts(&self, only_stars: bool) -> (HubRow, HubRow) {
        match &self.kept {
            Some(id) => (HubRow::Recover(id.clone()), HubRow::Discard(id.clone())),
            None => (
                HubRow::Open(self.path.clone()),
                if only_stars {
                    HubRow::Star(self.path.clone())
                } else {
                    HubRow::Remove(self.path.clone())
                },
            ),
        }
    }
}

/// Where the parts of the page go this frame.
struct Plan {
    /// The column's left edge and width.
    left: f32,
    width: f32,
    /// The grid's columns and the width of a card.
    columns: usize,
    card: Vec2,
    list: bool,
    /// The page's scrolled part, right of the side bar.
    scroll: Rect,
    /// The side bar, and whether it shows its icons alone.
    bar: Rect,
    icons_only: bool,
}

impl Shell {
    /// Search, tags and stars belong to Projects. Home always presents
    /// the most recent project even when a saved search has no results.
    fn start_projects(&self) -> bool {
        self.form_factor() == FormFactor::Desktop || self.hub.tab == touch::Tab::Projects
    }

    fn start_favorites(&self) -> bool {
        self.start_projects() && self.hub.library.favorites
    }

    /// Order and filter before paging. Only check availability on displayed cards.
    fn start_recents(&mut self, io: &ShellIo<'_>, now: sue_platform::time::Instant) -> Vec<Recent> {
        if !self.start_projects() && self.hub.tab == touch::Tab::More {
            return Vec::new();
        }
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
                gone: false,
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
        if self.start_projects() {
            self.hub
                .library
                .filter(io.work, &mut recent, &self.hub.search);
        } else {
            recent.sort_by_key(|item| std::cmp::Reverse(item.when));
            recent.truncate(1);
        }
        let cache = &mut self.hub.availability;
        cache.retain(|path, _| recent.iter().any(|item| &item.path == path));
        for file in recent.iter_mut().filter(|item| item.kept.is_none()) {
            let status = || {
                sue_platform::fs::metadata(&file.path)
                    .ok()
                    .filter(|m| m.is_file())
            };
            let (checked, info) = cache
                .entry(file.path.clone())
                .or_insert_with(|| (now, status()));
            if now.saturating_duration_since(*checked).as_millis() >= 500 {
                *info = status();
                *checked = now;
            }
            file.gone = info.is_none();
        }
        recent
    }

    /// `true` when kept work belongs to a studio or tool that is here.
    fn kept_is_ours(io: &ShellIo<'_>, kept: &crate::Autosave) -> bool {
        kept.page
            .as_ref()
            .is_some_and(|page| io.applets.manifest(page).is_some())
    }

    /// The side bar's buttons, those that make something first and
    /// those about Sue after; each only where its command is here.
    fn start_side(&self, io: &ShellIo<'_>) -> (Vec<Side>, Vec<Side>) {
        let keymap = &self.config.keymap;
        let side = |what, icon, label: String, hint: String, keys: String| Side {
            what,
            icon,
            label,
            hint,
            keys,
        };
        let mut make = Vec::new();
        if io
            .applets
            .with_role(crate::AppletRole::Studio)
            .next()
            .is_some()
        {
            make.push(side(
                StartButton::Draw,
                Icon::ToolPen,
                tr!("start-draw"),
                tr!("start-draw-hint"),
                String::new(),
            ));
        }
        if let Some((_, keys)) = Self::start_new_command(io) {
            let keys = keys
                .and_then(|keys| keys.chords().first().map(ToString::to_string))
                .unwrap_or_default();
            make.push(side(
                StartButton::New,
                Icon::FileNew,
                tr!("start-key-new"),
                tr!("start-new-hint"),
                keys,
            ));
        }
        make.push(side(
            StartButton::Open,
            Icon::FileOpen,
            tr!("start-key-open"),
            tr!("start-open-hint"),
            Self::shown_key(&[], &[&keymap.open_file]),
        ));
        make.push(side(
            StartButton::Recovery,
            Icon::Recover,
            tr!("recovery-points"),
            tr!("start-recovery-hint"),
            String::new(),
        ));
        // The palette's key has two chords; the bar names the shorter
        // (Tab).
        let palette = keymap
            .command_palette
            .chords()
            .iter()
            .map(ToString::to_string)
            .min_by_key(String::len)
            .unwrap_or_default();
        let mut about = vec![side(
            StartButton::Palette,
            Icon::Search,
            tr!("start-key-palette"),
            tr!("start-palette-hint"),
            palette,
        )];
        if io
            .applets
            .with_role(crate::AppletRole::Window)
            .next()
            .is_some()
        {
            about.push(side(
                StartButton::Settings,
                Icon::Settings,
                tr!("settings"),
                tr!("start-settings-hint"),
                Self::shown_key(&[], &[&keymap.open_settings]),
            ));
        }
        about.push(side(
            StartButton::About,
            Icon::Info,
            tr!("about-sue"),
            tr!("start-about-hint"),
            String::new(),
        ));
        (make, about)
    }

    /// Where the last frame drew each button of Sue START's side bar
    /// (none while a page covers it), for scripted runs and tests.
    #[must_use]
    pub fn start_buttons(&self) -> &[(StartButton, Rect)] {
        if self.page.is_some() {
            &[]
        } else {
            &self.hub.buttons
        }
    }

    /// Sue START: the side bar, its name, then the recent projects.
    pub(super) fn hub_ui(
        &mut self,
        root: &mut Ui,
        area: Rect,
        io: &mut ShellIo<'_>,
        theme: &Theme,
        now: sue_platform::time::Instant,
    ) {
        root.painter().rect_filled(area, 0.0, theme.surface(0));
        self.hub_rows.clear();
        self.hub.buttons.clear();
        self.hub.quick.clear();
        self.hub.search_rect = None;
        self.hub.view_rect = None;
        self.hub.library.begin_frame();
        if !self.hub.makers {
            for (manifest, applet) in io.applets.iter() {
                if let Some(maker) = applet.thumbnail() {
                    self.hub.thumbs.set_maker(manifest.id.clone(), maker);
                }
            }
            self.hub.makers = true;
        }
        // A page on its way in takes no clicks on the page under it.
        let live = self.page.is_none() && !self.hub.library.editing();
        let form = self.form_factor();
        let touch = form != FormFactor::Desktop;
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
        if touch
            && live
            && !self.pending_back
            && self.window().is_none()
            && !self.palette_open()
            && !self.sue_menu_open()
            && self.recovery.is_none()
        {
            if ui.input(|i| i.modifiers.command && i.key_pressed(Key::F)) {
                self.hub.tab = touch::Tab::Projects;
            } else if self.hub.tab != touch::Tab::Home
                && !ui.ctx().text_edit_focused()
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            {
                self.hub.tab = touch::Tab::Home;
            }
        }
        let (make, about) = self.start_side(io);
        let plan = if touch {
            Self::touch_plan(area, self.hub.list)
        } else {
            self.hub.tab = touch::Tab::Home;
            Self::start_plan(area, density, area.width() < ICONS_ONLY, self.hub.list)
        };
        let mut acts = Vec::new();
        let mut walk = Vec::new();
        let mut side = Vec::new();
        let mut nav = Vec::new();
        density.scope(&mut ui, |ui| {
            if touch {
                nav = self.start_navigation(ui, plan.bar, &make, theme, &mut acts, &mut side);
            } else {
                Self::start_sidebar(ui, &plan, (&make, &about), theme, io, &mut acts, &mut side);
            }
        });
        let recents = self.start_recents(io, now);
        let mut scrolled = ui.new_child(UiBuilder::new().max_rect(plan.scroll));
        scrolled.set_clip_rect(plan.scroll.intersect(area));
        density.scope(&mut scrolled, |ui| {
            let scroll = if touch {
                ScrollView::vertical(("start-tab", self.hub.tab))
            } else {
                ScrollView::vertical("sue-hub-start")
            };
            scroll.show(ui, theme, |ui| match (touch, self.hub.tab) {
                (true, touch::Tab::Home) => self.touch_home(
                    ui, &plan, &recents, &make, io, theme, &mut acts, &mut side, &mut walk,
                ),
                (true, touch::Tab::More) => self.touch_more(
                    ui,
                    &plan,
                    (&make, &about),
                    io,
                    theme,
                    &mut acts,
                    &mut side,
                    &mut walk,
                ),
                _ => self.start_page(ui, &plan, &recents, io, theme, &mut acts, &mut walk),
            });
        });
        self.hub.buttons = side
            .iter()
            .map(|(what, response): &(StartButton, egui::Response)| (*what, response.rect))
            .collect();
        if live {
            let focus = if touch {
                nav
            } else {
                side.into_iter().map(|(_, response)| response).collect()
            };
            let columns = if self.start_projects() {
                plan.columns
            } else {
                1
            };
            self.start_keyboard(&ui, &walk, &focus, &recents, columns, &mut acts);
        }
        if self.hub.thumbs.poll() {
            root.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        if live {
            for act in acts {
                self.hub_act(act, io, now);
            }
        }
        if self.page.is_none() {
            self.hub.library.editor(root.ctx(), io, theme);
        }
    }

    /// Where the side bar, the column and the grid go in `area`.
    fn start_plan(area: Rect, density: Density, icons_only: bool, choice: Option<bool>) -> Plan {
        let inset = Space::P8.pt();
        let bar_width = if icons_only {
            SidebarButton::height(density).max(44.) + inset * 2.0
        } else {
            SIDEBAR_WIDTH
        };
        let bar = Rect::from_min_max(area.min, pos2(snap(area.left() + bar_width), area.bottom()));
        let rest = Rect::from_min_max(pos2(bar.right(), area.top()), area.max);
        let margin = if rest.width() < NARROW {
            Space::P16.pt()
        } else {
            MARGIN
        };
        let width = (rest.width() - margin * 2.0).clamp(0.0, COLUMN).floor();
        let left = snap(rest.center().x - width / 2.0);
        let list = choice.unwrap_or(width < 480. || area.height() < 430.);
        let (columns, card) = if list {
            (1, vec2(width, LIST_HEIGHT))
        } else {
            let (columns, card) = grid(width);
            (columns, ThumbnailCard::size_for(card, true))
        };
        Plan {
            left,
            width,
            columns,
            card,
            list,
            scroll: rest,
            bar,
            icons_only,
        }
    }

    /// All actions stay reachable even in a short landscape window.
    fn start_sidebar(
        ui: &mut Ui,
        plan: &Plan,
        actions: (&[Side], &[Side]),
        theme: &Theme,
        io: &mut ShellIo<'_>,
        acts: &mut Vec<HubRow>,
        side: &mut Vec<(StartButton, egui::Response)>,
    ) {
        use crate::ui::{ButtonKind, button, icon_button};
        let (make, about) = actions;
        let bar = plan.bar;
        ui.painter()
            .rect_filled(bar, egui::CornerRadius::ZERO, theme.surface(1));
        ui.painter()
            .vline(snap(bar.right()) - 0.5, bar.y_range(), theme.hairline());
        let density = Density::of(ui);
        let compact = plan.icons_only;
        let inset = if compact {
            theme.space(Space::P8)
        } else {
            theme.space(Space::P16)
        };
        let width = bar.width() - inset * 2.;
        let height = if compact {
            width
        } else {
            density.control_height().max(36.)
        };
        let gap = theme.space(Space::P4);
        let top = if compact { 12. } else { 26. };
        let head = if compact { 0. } else { 60. };
        let draw_height = if compact { height } else { 46. };
        let group = |n: usize| n as f32 * (height + gap);
        let needed = top + head + group(make.len() + about.len()) + draw_height - height + 30.;
        let mut frame = ui.new_child(UiBuilder::new().id_salt("start-rail").max_rect(bar));
        frame.set_clip_rect(bar.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut frame, |ui| {
                let origin = ui.cursor().min;
                let full = needed.max(bar.height());
                ui.set_min_size(vec2(bar.width(), full));
                let left = origin.x + inset;
                if !compact {
                    let logo = Rect::from_min_size(
                        pos2(left, origin.y + top),
                        vec2(width, theme.line_height(TextRole::Display)),
                    )
                    .shrink2(Vec2::X * gap);
                    Self::wordmark(ui, logo, theme, io);
                }
                let mut y = origin.y + top + head;
                for action in make.iter().chain(about) {
                    if action.what == StartButton::Palette {
                        y = (origin.y + full - group(about.len()) - 12.).max(y + 10.);
                    }
                    let draw = action.what == StartButton::Draw;
                    let rect = Rect::from_min_size(
                        pos2(left, snap(y)),
                        vec2(width, if draw { draw_height } else { height }),
                    );
                    let salt = ("sue-hub-side", action.what);
                    let response = if draw && compact {
                        icon_button(salt, action.icon, &action.label)
                            .kind(ButtonKind::Primary)
                            .caption(&action.label)
                            .show_at(ui, rect, theme)
                    } else if draw {
                        button(salt, &action.label)
                            .icon(action.icon)
                            .primary()
                            .hint(&action.hint)
                            .show_at(ui, rect, theme)
                    } else {
                        sidebar_button(salt, action.icon, &action.label)
                            .hint(&action.hint)
                            .shortcut(&action.keys)
                            .icon_only(compact)
                            .show_at(ui, rect, theme)
                    };
                    if response.clicked() {
                        acts.push(HubRow::Button(action.what));
                    }
                    if response.gained_focus() {
                        response.scroll_to_me(None);
                    }
                    side.push((action.what, response));
                    y = rect.bottom() + gap + if draw && !compact { 12. } else { 0. };
                }
            });
    }

    /// The wordmark scales with the rest of Sue's type.
    fn wordmark(ui: &Ui, row: Rect, theme: &Theme, io: &mut ShellIo<'_>) {
        let painter = ui.painter();
        let gap = theme.space(Space::P8);
        let side = row.height().min(Density::of(ui).control_height() + gap);
        // Fit the selected mark beside the name on the standard rail.
        // With less space leave the full title legible on its own.
        let layout = |role| {
            let font = theme.text_font(role);
            let sue = painter.layout_no_wrap(tr!("start-title-sue"), font.clone(), theme.text);
            let space = painter
                .layout_no_wrap(" ".to_owned(), font.clone(), theme.text)
                .size()
                .x;
            let start = painter.layout_no_wrap(tr!("start-title-start"), font, theme.silver());
            let needed = side + gap + sue.size().x + space + start.size().x;
            (role, sue, space, start, needed)
        };
        let large = layout(TextRole::Display);
        let (role, sue, space, start, needed) = if large.4 <= row.width() {
            large
        } else {
            layout(TextRole::Heading)
        };
        let top = cap_centered_top(row.center().y, role.size());
        let sue_width = sue.size().x;
        let mark = Rect::from_center_size(
            pos2(row.left() + side * 0.5, row.center().y),
            Vec2::splat(side),
        );
        let left = if row.width() >= needed
            && crate::brand::AppIcon::from_rice(&io.world.rice).paint(
                painter,
                &mut *io.textures,
                mark,
            ) {
            mark.right() + gap
        } else {
            row.left()
        };
        painter.galley(pos2(left, top), sue, theme.text);
        // START in silver: the lower tone, then the shine over its upper
        // half, clipped, so the word looks like polished metal.
        let at = pos2(snap(left + sue_width + space), top);
        let word = Rect::from_min_size(at, start.size());
        let shine = Rect::from_min_max(word.min, pos2(word.max.x, snap(word.center().y)));
        painter.galley(at, start.clone(), theme.silver());
        painter
            .with_clip_rect(shine.intersect(painter.clip_rect()))
            .galley_with_override_text_color(at, start, theme.silver_shine());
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
        let thumb = if !ui.is_rect_visible(ui.max_rect()) {
            None
        } else if item.kept.is_some() {
            self.hub.thumbs.get_for(&item.path, item.page.as_ref())
        } else {
            let file = self
                .hub
                .availability
                .get(&item.path)
                .and_then(|(_, entry)| *entry);
            self.hub
                .thumbs
                .get_for_metadata(&item.path, item.page.as_ref(), file)
        };
        let thumbnail = thumb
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
            .unwrap_or(Thumbnail::Placeholder(item.icon));
        let ago = crate::ago(item.when, now);
        let labels = io.work.labels_for(&item.path).collect::<Vec<_>>();
        let detail = if item.gone {
            tr!("start-missing")
        } else if item.kept.is_some() {
            tr!("start-not-saved", ago = ago)
        } else if !labels.is_empty() {
            labels.join(", ")
        } else if item.when == 0 {
            tr!("hub-favorites")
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
        let favorite = io.work.is_favorite(&item.path);
        let only_stars = self.start_favorites();
        let label = if only_stars {
            tr!("start-star-off")
        } else if item.kept.is_some() {
            tr!("start-discard")
        } else {
            tr!("start-remove")
        };
        if ui.max_rect().height() <= LIST_HEIGHT + 0.5
            || (Density::of(ui) == Density::Touch && ui.max_rect().height() <= 112.)
        {
            let row = welcome::project_row(ui, item, thumbnail, &detail, &label, theme);
            let action = row
                .action
                .and_then(|rect| self.library_action(ui, theme, item, favorite, rect, false));
            if let Some(act) = Self::start_card_menu(ui, &row.menu, item, only_stars, theme) {
                acts.push(act);
            }
            let (open, remove) = item.acts(only_stars);
            self.hub_rows.push((open.clone(), row.main.rect));
            self.hub_rows.push((remove.clone(), row.remove.rect));
            if let Some(change) = action {
                acts.push(change);
            } else if row.remove.clicked() {
                acts.push(remove)
            } else if !item.gone && row.main.clicked() {
                acts.push(open)
            }
            walk.push(row.main);
            return;
        }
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
        let footer = ThumbnailCard::footer_height(true);
        let side = if Density::of(ui) == Density::Touch {
            Density::Touch.min_hit().min(footer)
        } else {
            Density::Compact.icon_button()
        };
        let remove_at = Rect::from_center_size(
            pos2(
                card.right() - Space::P8.pt() - side / 2.0,
                card.bottom() - footer / 2.0,
            ),
            Vec2::splat(side),
        );
        let (open, remove) = item.acts(only_stars);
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
        if let Some(act) = Self::start_card_menu(ui, &menu_on, item, only_stars, theme) {
            acts.push(act);
        }
        let hot = response.hovered() || response.has_focus() || ui.rect_contains_pointer(card);
        let action = if item.kept.is_none()
            && (hot || favorite || self.hub.library.tags || Density::of(ui) == Density::Touch)
        {
            let side = Density::of(ui).min_hit().max(crate::ui::TOOL_BUTTON);
            let at = Rect::from_min_size(
                card.min + Vec2::splat(theme.space(Space::P8)),
                Vec2::splat(side),
            );
            self.library_action(ui, theme, item, favorite, at, true)
        } else {
            None
        };
        if let Some(change) = action {
            acts.push(change);
        } else if out.action == Some(0) {
            acts.push(remove);
        } else if response.clicked() && !item.gone {
            acts.push(open);
        }
    }

    /// The keyboard on the page. Focus starts on the first card, or on
    /// the side bar's first button when there is none. On the cards the
    /// arrow keys move it (Up and Down by a row, Left from the first
    /// column into the side bar); Delete takes the focused card off the
    /// list; the Menu key and Shift+F10 open its menu. In the side bar
    /// Up and Down walk the buttons and Right goes back to the cards.
    fn start_keyboard(
        &self,
        ui: &Ui,
        walk: &[egui::Response],
        side: &[egui::Response],
        recents: &[Recent],
        columns: usize,
        acts: &mut Vec<HubRow>,
    ) {
        let touch = self.form_factor() != FormFactor::Desktop;
        let ctx = ui.ctx();
        // The side bar first: the cards' scope, finished after it, takes
        // the first focus when there are cards.
        let mut bar = FocusScope::new("sue-hub-side").roving(if touch {
            Roving::Horizontal
        } else {
            Roving::Vertical
        });
        for response in side {
            bar.add(response);
        }
        bar.finish(ctx);
        let mut scope = FocusScope::new("sue-hub");
        for (index, response) in walk.iter().enumerate() {
            if index == 0 {
                scope.add_initial(response);
            } else {
                scope.add(response);
            }
        }
        scope.finish(ctx);
        // Every arrow is the page's own: egui does not also move focus
        // to whatever lies that way.
        let lock = |id| {
            ctx.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                );
            });
        };
        if let Some(button) = side.iter().find(|response| response.has_focus()) {
            lock(button.id);
            let key = if touch { Key::ArrowUp } else { Key::ArrowRight };
            let enter = ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
            if enter && let Some(first) = walk.first() {
                first.request_focus();
                first.scroll_to_me(None);
            }
            return;
        }
        let Some(focused) = walk.iter().position(egui::Response::has_focus) else {
            return;
        };
        lock(walk[focused].id);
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
        let back = if touch {
            down && focused + columns > last
        } else {
            left && focused % columns == 0
        };
        if back {
            let target = match (touch, self.hub.tab) {
                (true, touch::Tab::More) => side.last(),
                (true, touch::Tab::Projects) if self.page_rect().width() >= 200. => side.get(1),
                _ => side.first(),
            };
            if let Some(target) = target {
                target.request_focus();
            }
            return;
        }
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
            walk[target].scroll_to_me(None);
        }
        if delete && let Some(item) = recents.get(focused) {
            acts.push(item.acts(self.start_favorites()).1);
        }
        if menu && focused < recents.len() {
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
        only_stars: bool,
        theme: &Theme,
    ) -> Option<HubRow> {
        let items = Self::start_card_items(item, only_stars);
        let picked = crate::ui::context_menu(ui, response, &items, &|_| ItemState::on(), theme)?;
        match picked.as_str() {
            "open" => Some(HubRow::Open(item.path.clone())),
            "reveal" => Some(HubRow::Reveal(item.path.clone())),
            "star" => Some(HubRow::Star(item.path.clone())),
            "labels" => Some(HubRow::Labels(item.path.clone())),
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
    fn start_card_items(item: &Recent, only_stars: bool) -> Vec<MenuItem> {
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
            let favorite = if only_stars {
                tr!("start-star-off")
            } else {
                tr!("start-star-toggle")
            };
            items.push(MenuItem::action(favorite, "star"));
            items.push(MenuItem::action(tr!("start-label-edit"), "labels"));
            items.push(MenuItem::action(tr!("start-copy-path"), "copy-path"));
            if !only_stars {
                items.push(MenuItem::Separator);
                items.push(MenuItem::action(tr!("start-remove"), "remove"));
            }
        }
        items
    }

    /// Does what Sue START was asked to.
    fn hub_act(&mut self, act: HubRow, io: &mut ShellIo<'_>, now: sue_platform::time::Instant) {
        match act {
            HubRow::Button(button) => self.start_press(button, io, now),
            HubRow::Open(path) => {
                if sue_platform::fs::exists(&path) {
                    io.requests.push(ShellRequest::OpenFile(path));
                }
            }
            // Off the list at once: no question, and no file is touched.
            // The notice's Undo puts it back where it stood.
            HubRow::Remove(path) => {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                self.notify_undoable(
                    tr!("start-removed-from-list", name = name),
                    ShellRequest::PutBack(path.clone()),
                );
                io.requests.push(ShellRequest::Forget(path));
            }
            HubRow::Star(path) => {
                let on = !io.work.is_favorite(&path);
                io.requests
                    .push(ShellRequest::Labels(crate::LabelEdit::Favorite {
                        path,
                        on,
                    }));
            }
            HubRow::Labels(path) => self.hub.library.start_editor(path, io.work),
            HubRow::Recover(id) => io.requests.push(ShellRequest::Recover(id)),
            HubRow::Discard(id) => io.requests.push(ShellRequest::Discard(id)),
            HubRow::Reveal(path) => io.requests.push(ShellRequest::Command(format!(
                "reveal-file:{}",
                path.display()
            ))),
        }
        self.touch();
    }

    /// Runs a button of the side bar: the same code as its key and its
    /// menu item.
    fn start_press(
        &mut self,
        button: StartButton,
        io: &mut ShellIo<'_>,
        now: sue_platform::time::Instant,
    ) {
        let request = match button {
            StartButton::Draw => {
                if self.form_factor() != FormFactor::Desktop && Self::first_drawing(io) {
                    return;
                }
                let studio = io
                    .applets
                    .with_role(crate::AppletRole::Studio)
                    .next()
                    .map(|manifest| manifest.id.clone());
                if let Some(studio) = studio {
                    self.open(studio, io.applets);
                }
                return;
            }
            StartButton::Recovery => ShellRequest::RecoveryPoints,
            StartButton::New => {
                if let Some((studio, _)) = Self::start_new_command(io) {
                    self.start_new(studio, io, now);
                }
                return;
            }
            StartButton::Open => {
                self.page_command(io, now, "file.open");
                return;
            }
            StartButton::Palette => ShellRequest::Palette,
            StartButton::Settings => ShellRequest::OpenSettings(None),
            StartButton::About => ShellRequest::About,
        };
        if let Some(leftover) = self.handle(request, io, now) {
            io.requests.push(leftover);
        }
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
            commands(&Shell::start_card_items(&recent(false, None), false)),
            ["open", "reveal", "star", "labels", "copy-path", "remove"]
        );
        // Removing a star leaves the recent list alone.
        assert_eq!(
            commands(&Shell::start_card_items(&recent(false, None), true)),
            ["open", "reveal", "star", "labels", "copy-path"]
        );
        // A missing file still has editable catalog information.
        assert_eq!(
            commands(&Shell::start_card_items(&recent(true, None), false)),
            ["star", "labels", "copy-path", "remove"]
        );
        // Work Sue kept is recovered, or thrown away.
        assert_eq!(
            commands(&Shell::start_card_items(&recent(false, Some("k")), false)),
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
