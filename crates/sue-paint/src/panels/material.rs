//! The Material palette and the thumbnail of a material.
//!
//! The palette (gap FG-28 of the 0.0.8 plan) is a tree of folders at the
//! left (All with each kind under it, each with an icon of its own
//! (WS-25), then Favorites and Recent), a search over names and tags, and
//! the materials as small or large thumbnails or as a list. A click picks
//! one, Ctrl or Shift and a click picks several; a double click pastes,
//! and a material dragged onto the canvas lands where it is let go (a
//! picture there, a tone or pattern over the whole canvas). The picked
//! material's tags are typed under the list. Favorites, tags and use are
//! the material library's own. The finder opens the exact library entry.

use std::cmp::Reverse;
use std::hash::{Hash, Hasher};

use egui::{Id, Modifiers, Pos2, Rect, Sense, StrokeKind, Ui, pos2, vec2};
use sue_wm::icons::{Icon, IconStyle};
use sue_wm::ui::{Density, ListRow, Space, TextRole, Tip, TreeRow};
use sue_wm::{AppletContext, Theme};

use crate::hub::Node;
use crate::materials::{Entry, Material};
use crate::panels::item_bank::CanvasDrop;
use crate::studio::SuePaint;

/// The commands of the Material palette's menu.
pub(crate) const MENU_COMMANDS: [&str; 9] = [
    "material.paste",
    "material.favorite",
    "material.select_multiple",
    "material.import_pack",
    "material.export_pack",
    "material.delete",
    "material.size_small",
    "material.size_large",
    "material.size_list",
];

/// How big the materials show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ThumbSize {
    /// Small thumbnails, many to a row.
    Small,
    /// Large thumbnails.
    #[default]
    Large,
    /// A list with a small thumbnail each.
    List,
}

impl ThumbSize {
    /// The size a `material.size_<word>` command picks.
    pub(crate) fn of_command(command: &str) -> Option<Self> {
        match command.strip_prefix("material.size_")? {
            "small" => Some(Self::Small),
            "large" => Some(Self::Large),
            "list" => Some(Self::List),
            _ => None,
        }
    }
}

/// The commands of the menu's Sorting, one per order.
pub(crate) const SORT_COMMANDS: [&str; 4] = [
    "material.sort_name",
    "material.sort_added",
    "material.sort_frequency",
    "material.sort_folder",
];

/// The order the materials show in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Sorting {
    /// By name, whatever the kind.
    Name,
    /// The last one added first; Sue Paint's own come last.
    Added,
    /// The one used most first.
    Frequency,
    /// Folder by folder, each as the library lists it.
    #[default]
    Folder,
}

impl Sorting {
    /// The file in Sue Paint's data folder that keeps it.
    pub(crate) const FILE: &'static str = "material_sorting.txt";

    /// The order a `material.sort_<word>` command picks.
    pub(crate) fn of_command(command: &str) -> Option<Self> {
        Self::of_word(command.strip_prefix("material.sort_")?)
    }

    /// The order called `word` in a command and in the file.
    pub(crate) fn of_word(word: &str) -> Option<Self> {
        [Self::Name, Self::Added, Self::Frequency, Self::Folder]
            .into_iter()
            .find(|sorting| sorting.word() == word)
    }

    const fn word(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Added => "added",
            Self::Frequency => "frequency",
            Self::Folder => "folder",
        }
    }

    /// Puts `shown`, in the library's order, into this one. Equal ones
    /// stay in the library's order.
    fn sort(self, shown: &mut [&Entry]) {
        match self {
            Self::Name => {
                shown.sort_by_cached_key(|entry| {
                    Natural(crate::localize(&entry.material.name).to_lowercase())
                });
            }
            Self::Added => shown.sort_by_key(|entry| Reverse(entry.added)),
            Self::Frequency => shown.sort_by_key(|entry| Reverse((entry.uses, entry.used))),
            Self::Folder => {}
        }
    }
}

/// A name that sorts as people count: 2 before 10.
#[derive(PartialEq, Eq)]
struct Natural(String);

impl Ord for Natural {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        crate::studio::import_many::natural(&self.0, &other.0)
    }
}

impl PartialOrd for Natural {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// What the Material palette shows and has picked.
#[derive(Debug, Default)]
pub(crate) struct MaterialView {
    /// The folder of the tree that is open.
    pub folder: Node,
    /// The search, over names and tags.
    pub search: String,
    /// How big the materials show.
    pub size: ThumbSize,
    /// The order they show in.
    pub sorting: Sorting,
    /// The materials picked, by library key, in the order picked.
    pub picked: Vec<String>,
    /// Pick materials in order by tap without a keyboard modifier.
    pub multiple: bool,
    pub export: Vec<Entry>,
    /// The tags the ones picked share, as typed.
    pub tags: Option<String>,
    /// The tree's All folder is folded.
    pub tree_closed: bool,
    /// The library result to scroll to once when the palette appears.
    pub reveal: Option<sue_core::EntityId>,
}

/// The icon of the kind of material `kind`.
pub(crate) fn kind_icon(kind: &str) -> Icon {
    match kind {
        crate::materials::TONE => Icon::MaterialTone,
        crate::materials::PATTERN => Icon::MaterialPattern,
        crate::materials::IMAGE => Icon::MaterialImage,
        crate::materials::TIP => Icon::MaterialBrushTip,
        crate::materials::POSE => Icon::MaterialPose,
        crate::materials::EFFECT => Icon::ExtractLine,
        crate::materials::BALLOON => Icon::ToolBalloon,
        crate::materials::TEMPLATE => Icon::Template,
        crate::materials::BACKGROUND => Icon::Cube,
        crate::materials::OBJECT => Icon::ToolFigure,
        _ => Icon::Materials,
    }
}

/// Words can span the material's name, its translation and several tags.
pub(crate) fn matches(entry: &Entry, folder: &Node, search: &str) -> bool {
    let in_folder = match folder {
        Node::All => true,
        Node::Kind(kind) => entry.material.kind == *kind,
        Node::Favorite => entry.favorite,
        Node::Recent => entry.used > 0,
    };
    if !in_folder || search.trim().is_empty() {
        return in_folder;
    }
    let text = search_words(entry, &crate::localize(&entry.material.name));
    search
        .split_whitespace()
        .all(|term| text.contains(&term.to_lowercase()))
}

pub(super) fn search_words(entry: &Entry, title: &str) -> String {
    format!("{title} {} {}", entry.material.name, entry.tags.join(" ")).to_lowercase()
}

/// A material's thumbnail, `side` square, over white.
pub(crate) fn material_thumb(material: &crate::materials::Material, side: u32) -> Vec<u8> {
    let tile = match material.placement {
        crate::materials::Placement::Fit => crate::materials::layer(material, [side, side], [0; 3]),
        crate::materials::Placement::Cover
        | crate::materials::Placement::Pose
        | crate::materials::Placement::Layers
        | crate::materials::Placement::Model => {
            crate::materials::picture(material, [side, side], [0; 3])
        }
    };
    let mut out = vec![255_u8; (side * side * 4) as usize];
    if let Some(bytes) = tile.as_ref().and_then(|tile| tile.bytes()) {
        for (into, from) in out.chunks_mut(4).zip(bytes.chunks(4)) {
            let alpha = u32::from(from[3]);
            for channel in 0..3 {
                into[channel] =
                    ((u32::from(from[channel]) * alpha + 255 * (255 - alpha)) / 255) as u8;
            }
        }
    }
    out
}

/// The cache key of `material`'s thumbnail.
fn thumb_key(material: &Material) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    material.key().hash(&mut hasher);
    hasher.finish()
}

/// A pose has a live preview on the canvas. Set its payload once when
/// the drag begins so Escape cannot restart it on the next held frame.
fn material_source(
    ui: &mut Ui,
    id: Id,
    entry: &Entry,
    picture: Option<sue_core::EntityId>,
    cx: &mut AppletContext<'_>,
    paint: impl FnOnce(&mut Ui) -> Rect,
) -> egui::Response {
    if entry.material.kind != crate::materials::POSE {
        return ui
            .dnd_drag_source(id, CanvasDrop::Material(entry.material.key()), paint)
            .response;
    }
    let source = ui.scope(paint);
    let response = ui
        .interact(source.response.rect, id, Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::Grab);
    if response.drag_started_by(egui::PointerButton::Primary)
        && let Some(picture) = picture
    {
        SuePaint::start_pose_drop(ui.ctx(), picture, entry, cx);
    }
    response | source.response
}

/// The outside selection stroke can disappear next to white or black
/// artwork. Keep a check and a star legible over either kind of picture.
fn corner_marks(ui: &Ui, rect: Rect, theme: &Theme, checked: bool, favorite: bool) {
    if !checked && !favorite {
        return;
    }
    let inset = theme.space(Space::P2);
    let side = Density::of(ui).icon().min(rect.width() * 0.44);
    let stamp = |center, icon, solid| {
        let plate = Rect::from_center_size(center, vec2(side, side));
        ui.painter()
            .rect_filled(plate, theme.corner(sue_wm::ui::Radius::Xs), theme.panel);
        let bounds = plate.shrink(inset);
        if solid {
            sue_wm::icons::paint_styled(ui.painter(), bounds, icon, IconStyle::Solid, theme.text);
        } else {
            sue_wm::icons::paint(ui.painter(), bounds, icon, theme.text);
        }
    };
    let d = inset + side * 0.5;
    if favorite {
        stamp(rect.left_top() + vec2(d, d), Icon::Star, true);
    }
    if checked {
        stamp(rect.right_bottom() - vec2(d, d), Icon::Check, false);
    }
}

impl SuePaint {
    /// Every material of the library, without reading its pixels.
    pub(crate) fn material_entries(&mut self, cx: &AppletContext<'_>) -> Vec<Entry> {
        let folder = crate::materials::location(cx);
        self.hub.library(&self.material_kinds, folder).entries()
    }

    /// The picked materials' library entries, in the order picked.
    pub(crate) fn picked_entries(&mut self, cx: &AppletContext<'_>) -> Vec<Entry> {
        let all = self.material_entries(cx);
        self.extras
            .material
            .picked
            .iter()
            .filter_map(|key| {
                all.iter()
                    .find(|entry| entry.material.key() == *key)
                    .cloned()
            })
            .collect()
    }

    /// Whether the first picked material is a favorite.
    pub(crate) fn material_picked_favorite(&self) -> bool {
        self.extras
            .material
            .picked
            .first()
            .is_some_and(|key| self.extras.material_favorites.contains(key))
    }

    /// Whether every picked material is one people added (and may
    /// delete).
    pub(crate) fn material_picked_removable(&self) -> bool {
        !self.extras.material.picked.is_empty()
            && self
                .extras
                .material
                .picked
                .iter()
                .all(|key| key.starts_with("file:"))
    }

    /// Pastes every picked material onto the canvas, one undo step each.
    pub(crate) fn paste_picked_materials(&mut self, cx: &mut AppletContext<'_>) {
        for entry in self.picked_entries(cx) {
            self.paste_entry(&entry, None, cx);
        }
    }

    /// Puts `entry` on the canvas: a picture with its middle at the picture
    /// point `at` (in the middle without one), a tone or pattern over the
    /// whole canvas, a pose onto the figure; and notes it as used.
    fn paste_entry(&mut self, entry: &Entry, at: Option<[f32; 2]>, cx: &mut AppletContext<'_>) {
        if !self.paste_material_at(cx, &entry.material, at) {
            return;
        }
        self.mark_material_used(cx, entry.id);
    }

    pub(crate) fn mark_material_used(
        &mut self,
        cx: &mut AppletContext<'_>,
        id: sue_core::EntityId,
    ) {
        let now = sue_core::clock::system_now()
            .duration_since(sue_platform::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let folder = crate::materials::location(cx);
        let library = self.hub.library(&self.material_kinds, folder);
        if let Err(error) = library.used(id, now) {
            cx.fail(error);
        }
    }

    /// Puts the material whose library key is `key` on the canvas at the
    /// picture point `at`.
    pub(crate) fn drop_material(
        &mut self,
        key: &str,
        at: Option<[f32; 2]>,
        cx: &mut AppletContext<'_>,
    ) {
        if let Some(entry) = self
            .material_entries(cx)
            .into_iter()
            .find(|entry| entry.material.key() == key)
        {
            self.paste_entry(&entry, at, cx);
        }
    }

    /// Makes the picked materials favorites, or not when the first is.
    pub(crate) fn toggle_material_favorite(&mut self, cx: &mut AppletContext<'_>) {
        let picked = self.picked_entries(cx);
        let on = !picked.first().is_some_and(|entry| entry.favorite);
        let folder = crate::materials::location(cx);
        let library = self.hub.library(&self.material_kinds, folder);
        let ids = picked.iter().map(|e| e.id).collect::<Vec<_>>();
        if let Err(error) = library.set_many(
            &ids,
            crate::materials::FAVORITE_KEY,
            sue_core::Value::Bool(on),
        ) {
            cx.fail(error);
        }
    }

    /// Shows the materials in the order `sorting`, and keeps the choice.
    pub(crate) fn sort_materials(&mut self, sorting: Sorting, cx: &mut AppletContext<'_>) {
        self.extras.material.sorting = sorting;
        let folder = crate::colorsets::folder(cx);
        if let Err(error) = crate::extras::write(folder.as_deref(), Sorting::FILE, sorting.word()) {
            cx.fail(tr!(
                "cannot-keep-the-palettes-settings",
                error = crate::why(&error)
            ));
        }
    }

    /// Deletes the picked materials people added (their files).
    pub(crate) fn delete_reviewed_materials(
        &mut self,
        cx: &mut AppletContext<'_>,
        review: &crate::materials::removal::Removal,
    ) {
        if self.picked_entries(cx) != review.entries || !self.material_picked_removable() {
            return cx.fail(tr!("material-pick-again"));
        }
        let folder = crate::materials::location(cx);
        let library = self.hub.library(&self.material_kinds, folder);
        if let Err(error) = review.apply(library) {
            cx.fail(error);
        } else if let [entry] = review.entries.as_slice() {
            cx.notify(tr!(
                "is-no-longer-a-material",
                name = entry.material.name.clone()
            ));
        }
        self.extras.material.picked.clear();
        self.extras.material.tags = None;
        self.hub.materials_changed();
    }

    /// A row of buttons, one per folder of the library (each kind of
    /// material), the open one shown pressed: a click opens the palette
    /// at that folder.
    fn material_folder_buttons(&mut self, ui: &mut Ui, row: Rect, theme: &Theme) {
        let kinds: Vec<(String, String)> = self
            .material_kinds
            .iter()
            .map(|kind| (kind.id.clone(), crate::localize(&kind.name)))
            .collect();
        if kinds.is_empty() {
            return;
        }
        let gap = theme.space(Space::P2);
        let count = kinds.len() as f32;
        let side = ((row.width() - gap * (count - 1.0)) / count)
            .min(row.height())
            .floor()
            .max(12.0);
        let buttons = crate::panels::child(ui, row, "material-folders");
        let mut x = row.left();
        let mut open = None;
        for (id, name) in kinds {
            let rect = Rect::from_min_size(pos2(x, row.center().y - side / 2.0), vec2(side, side));
            let chosen = matches!(&self.extras.material.folder, Node::Kind(kind) if *kind == id);
            let response =
                sue_wm::ui::icon_button(("sue-paint-material-folder", &id), kind_icon(&id), &name)
                    .selected(chosen)
                    .show_at(&buttons, rect, theme);
            if sue_wm::ui::tooltip(response, &Tip::new(&name), theme).clicked() {
                open = Some(id);
            }
            x += side + gap;
        }
        if let Some(id) = open {
            self.show_material_folder(&id);
        }
    }

    /// The Material palette.
    pub(crate) fn material_panel(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        // A palette: Compact rows and controls.
        let density = if sue_wm::widgets::is_touch(ui.ctx()) {
            Density::Touch
        } else {
            Density::Compact
        };
        density.scope(ui, |ui| {
            self.material_panel_body(ui, body, cx, theme);
        });
    }

    fn material_panel_body(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let all = self.material_entries(cx);
        // Edit, Register Material picks the material it made.
        if let Some(name) = self.material_pick.take()
            && let Some(entry) = all.iter().find(|entry| entry.material.name == name)
        {
            self.extras.material.picked = vec![entry.material.key()];
        }
        if self.material_kind != 0 {
            let kinds: Vec<String> = self
                .material_kinds
                .iter()
                .map(|kind| kind.id.clone())
                .collect();
            if let Some(kind) = kinds.get(usize::from(self.material_kind) - 1) {
                self.extras.material.folder = Node::Kind(kind.clone());
            }
            self.material_kind = 0;
        }
        self.extras.material_favorites = all
            .iter()
            .filter(|entry| entry.favorite)
            .map(|entry| entry.material.key())
            .collect();
        let density = Density::of(ui);
        let pad = theme.space(Space::P8);
        let gap = theme.space(Space::P4);
        let control = density.control_height();
        let button = density.icon_button();
        let body = body.shrink(pad);
        // The search and the size buttons.
        let top = Rect::from_min_size(body.min, vec2(body.width(), control));
        let wide = body.width() >= 5. * button + 3. * gap;
        let sizes = if wide { 3. * (button + gap) } else { 0. };
        let mut search = std::mem::take(&mut self.extras.material.search);
        {
            let mut inner = crate::panels::child(ui, top, "material-search");
            let hint = tr!("material-search");
            sue_wm::ui::search_field("sue-paint-material-search", &mut search)
                .hint(&hint)
                .label(&hint)
                .show_at(
                    &mut inner,
                    Rect::from_min_max(top.min, pos2(top.right() - sizes, top.bottom())),
                    theme,
                );
        }
        self.extras.material.search = search;
        if wide {
            let buttons = crate::panels::child(ui, top, "material-sizes");
            let mut x = top.right() - sizes + gap;
            for (command, icon) in [
                ("material.size_small", Icon::ViewGridSmall),
                ("material.size_large", Icon::ViewGrid),
                ("material.size_list", Icon::ViewList),
            ] {
                let rect = Rect::from_min_size(
                    pos2(x, top.center().y - button / 2.0),
                    vec2(button, button),
                );
                self.command_button(&buttons, rect, command, icon, cx, theme);
                x += button + gap;
            }
            // One button per folder, each opening the palette at it, as Clip
            // Studio Paint keeps a Material palette per folder.
        }
        // Use the large picker or tree on touch screens and narrow docks.
        let quick = density != Density::Touch && body.width() >= button * 7.;
        let folders = Rect::from_min_size(
            pos2(body.left(), top.bottom() + gap),
            vec2(body.width(), if quick { button } else { 0. }),
        );
        if quick {
            self.material_folder_buttons(ui, folders, theme);
        }
        // The bottom: the picked material's tags and its buttons.
        let bottom = Rect::from_min_max(
            pos2(body.left(), body.bottom() - control - gap - button),
            body.max,
        );
        let middle = Rect::from_min_max(
            pos2(body.left(), folders.bottom() + gap),
            pos2(body.right(), bottom.top() - gap),
        );
        // The tree of folders, at the left when there is room for its
        // names (400) beside the materials.
        let tree_width = if middle.width() >= theme.space(Space::P8) * 50.0 {
            (middle.width() * 0.38).round()
        } else {
            0.0
        };
        // Without room for the tree, the same folders are a picker above
        // the materials, so Favorites and Recent stay one click away.
        let picker = if tree_width > 0.0 {
            let tree = Rect::from_min_size(middle.min, vec2(tree_width, middle.height()));
            self.material_tree(ui, tree, theme);
            0.0
        } else {
            let rect = Rect::from_min_size(middle.min, vec2(middle.width(), control));
            self.material_folder_picker(ui, rect, theme);
            control + gap
        };
        let grid = Rect::from_min_max(
            pos2(
                middle.left() + tree_width + if tree_width > 0.0 { gap } else { 0.0 },
                middle.top() + picker,
            ),
            middle.max,
        );
        let mut shown: Vec<&Entry> = all
            .iter()
            .filter(|entry| {
                matches(
                    entry,
                    &self.extras.material.folder,
                    &self.extras.material.search,
                )
            })
            .collect();
        if self.extras.material.folder == Node::Recent {
            shown.sort_by_key(|entry| Reverse(entry.used));
        } else {
            self.extras.material.sorting.sort(&mut shown);
        }
        let mut paste = None;
        let mut clicked: Option<(String, Modifiers)> = None;
        {
            let mut inner = crate::panels::child(ui, grid, "materials");
            if shown.is_empty() {
                sue_wm::ui::empty_state("sue-paint-material-empty", &tr!("material-none-here"))
                    .show(&mut inner, theme);
            }
            let size = self.extras.material.size;
            let side = match size {
                ThumbSize::Small => (button * 1.6).round(),
                ThumbSize::Large => (button * 2.6).round(),
                ThumbSize::List => button,
            };
            let multiple = self.extras.material.multiple;
            let picked = self.extras.material.picked.clone();
            let picture = self.picture();
            let thumbs = &mut self.material_thumbs;
            let columns = if size == ThumbSize::List {
                1
            } else {
                ((inner.available_width() + gap) / (side + gap))
                    .floor()
                    .max(1.0) as usize
            };
            let height = if size == ThumbSize::List {
                ListRow::height(theme, density, false)
            } else {
                side
            };
            let reveal = self.extras.material.reveal.take().and_then(|id| {
                shown
                    .iter()
                    .position(|entry| entry.id == id)
                    .map(|n| n / columns)
            });
            sue_wm::ui::ScrollView::vertical("sue-paint-materials")
                .on(theme.panel)
                .show_rows(
                    &mut inner,
                    theme,
                    height,
                    shown.len().div_ceil(columns),
                    |ui, rows| {
                        if let Some(index) = reveal {
                            let step = height + ui.spacing().item_spacing.y;
                            let y = ui.cursor().top() + (index as f32 - rows.start as f32) * step;
                            let rect = Rect::from_min_size(
                                pos2(ui.cursor().left(), y),
                                vec2(ui.available_width(), height),
                            );
                            ui.scroll_to_rect_animation(
                                rect,
                                Some(egui::Align::Center),
                                egui::style::ScrollAnimation::none(),
                            );
                        }
                        for row in shown.chunks(columns).skip(rows.start).take(rows.len()) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for &entry in row {
                                    let material = &entry.material;
                                    let key = material.key();
                                    let name = crate::localize(&material.name);
                                    let thumb = thumbs
                                        .entry(thumb_key(material) ^ side as u64)
                                        .or_insert_with(|| material_thumb(material, side as u32));
                                    let texture = cx.textures.texture(
                                        thumb_key(material) ^ 0x4d41_5445 ^ side as u64,
                                        1,
                                        [side as u32; 2],
                                        4,
                                        thumb,
                                        false,
                                    );
                                    let is_picked = picked.contains(&key);
                                    let id = Id::unique(("sue-paint-material", &key));
                                    let response =
                                        material_source(ui, id, entry, picture, cx, |ui| {
                                            if size == ThumbSize::List {
                                                let leading = texture.map_or(
                                                    sue_wm::ui::Leading::Icon(kind_icon(
                                                        &material.kind,
                                                    )),
                                                    sue_wm::ui::Leading::Picture,
                                                );
                                                let favorite = tr!("material-favorite");
                                                let note = if entry.favorite {
                                                    Some(favorite)
                                                } else {
                                                    None
                                                };
                                                let mut row =
                                                    ListRow::new(("material-row", &key), &name)
                                                        .leading(leading)
                                                        .selected(is_picked);
                                                if let Some(note) = note.as_deref() {
                                                    row = row.note(note);
                                                }
                                                row.show(ui, theme).response.rect
                                            } else {
                                                let (rect, _) = ui.allocate_exact_size(
                                                    vec2(side, side),
                                                    Sense::hover(),
                                                );
                                                if let Some(texture) = texture {
                                                    ui.painter().image(
                                                        texture,
                                                        rect,
                                                        Rect::from_min_max(
                                                            Pos2::ZERO,
                                                            pos2(1.0, 1.0),
                                                        ),
                                                        crate::panels::run_button::UNTINTED,
                                                    );
                                                }
                                                let corner = theme.corner(sue_wm::ui::Radius::Sm);
                                                let stroke = if is_picked {
                                                    theme.selected_stroke()
                                                } else {
                                                    theme.hairline()
                                                };
                                                ui.painter().rect_stroke(
                                                    rect,
                                                    corner,
                                                    stroke,
                                                    StrokeKind::Outside,
                                                );
                                                corner_marks(
                                                    ui,
                                                    rect,
                                                    theme,
                                                    is_picked && (multiple || picked.len() > 1),
                                                    entry.favorite,
                                                );
                                                rect
                                            }
                                        });
                                    let response = response.interact(Sense::click());
                                    let selected = is_picked;
                                    response.widget_info(|| {
                                        egui::WidgetInfo::selected(
                                            egui::Role::Button,
                                            true,
                                            selected,
                                            &name,
                                        )
                                    });
                                    sue_wm::ui::focus_ring(
                                        ui,
                                        &response,
                                        theme.radius(sue_wm::ui::Radius::Sm),
                                        theme,
                                    );
                                    let help = if entry.tags.is_empty() {
                                        tr!("material-help")
                                    } else {
                                        tr!("material-tagged", tags = entry.tags.join(", "))
                                    };
                                    let response = sue_wm::ui::tooltip(
                                        response,
                                        &Tip::new(&name).help(&help),
                                        theme,
                                    );
                                    if response.clicked() {
                                        clicked =
                                            Some((key.clone(), ui.input(|input| input.modifiers)));
                                    }
                                    if !multiple && response.double_clicked() {
                                        paste = Some(entry.clone());
                                    }
                                }
                            });
                        }
                    },
                );
        }
        if let Some((key, modifiers)) = clicked {
            let picked = &mut self.extras.material.picked;
            if self.extras.material.multiple || modifiers.command || modifiers.shift {
                if let Some(at) = picked.iter().position(|known| *known == key) {
                    picked.remove(at);
                } else {
                    picked.push(key);
                }
            } else {
                *picked = vec![key];
            }
            self.extras.material.tags = None;
        }
        // The tags the picked materials share, as typed, and beside them a
        // button that lets go of several.
        let chosen: Vec<_> = self
            .extras
            .material
            .picked
            .iter()
            .filter_map(|key| all.iter().find(|entry| entry.material.key() == *key))
            .cloned()
            .collect();
        let mut tags_row = Rect::from_min_size(bottom.min, vec2(bottom.width(), control));
        if chosen.len() > 1 {
            let title = tr!("pack-clear", count = chosen.len());
            let rect = Rect::from_min_size(
                pos2(tags_row.right() - button, tags_row.top()),
                vec2(button, control),
            );
            tags_row.max.x = rect.left() - gap;
            if sue_wm::ui::icon_button("material-clear-rows", Icon::Close, &title)
                .show_at(ui, rect, theme)
                .clicked()
            {
                self.extras.material.picked.clear();
                self.extras.material.tags = None;
            }
        }
        if !chosen.is_empty() {
            let shared = crate::materials::shared_tags(chosen.iter().map(|e| e.tags.as_slice()));
            let mut typed = self
                .extras
                .material
                .tags
                .take()
                .unwrap_or_else(|| shared.join(", "));
            let mut inner = crate::panels::child(ui, tags_row, "material-tags");
            let label = tr!("material-tags");
            let response = sue_wm::ui::text_field("sue-paint-material-tags", &mut typed)
                .hint(&label)
                .label(&label)
                .show_at(&mut inner, tags_row, theme);
            if response.lost_focus() {
                let after = crate::materials::tags_of(&typed);
                if after != shared {
                    let tags: Vec<_> = chosen
                        .iter()
                        .map(|entry| {
                            let tags = crate::materials::retagged(&entry.tags, &shared, &after);
                            (entry.id, tags)
                        })
                        .collect();
                    let folder = crate::materials::location(cx);
                    let library = self.hub.library(&self.material_kinds, folder);
                    if let Err(error) = library.set_tags(&tags) {
                        cx.fail(error);
                    }
                }
            } else if response.has_focus() || response.changed() {
                self.extras.material.tags = Some(typed);
            }
        } else {
            ui.painter().text(
                tags_row.left_center(),
                egui::Align2::LEFT_CENTER,
                tr!("material-pick-one"),
                theme.text_font(TextRole::Caption),
                theme.text_muted(),
            );
        }
        let row = Rect::from_min_size(
            pos2(bottom.left(), bottom.bottom() - button),
            vec2(bottom.width(), button),
        );
        let buttons = crate::panels::child(ui, row, "material-buttons");
        let mut x = row.left();
        let slots = ((row.width() + gap) / (button + gap)).floor() as usize;
        let compact = slots < 6 && density == Density::Touch;
        let actions = [
            ("material.paste", Icon::Paste, true),
            (
                "material.select_multiple",
                Icon::Check,
                compact || slots >= 6,
            ),
            ("material.favorite", Icon::Star, !compact),
            ("material.delete", Icon::Delete, !compact),
            ("material.import_pack", Icon::Import, true),
            ("material.export_pack", Icon::Export, true),
        ];
        for (command, icon, _) in actions.into_iter().filter(|a| a.2).take(slots) {
            let rect = Rect::from_min_size(pos2(x, row.top()), vec2(button, button));
            self.command_button(&buttons, rect, command, icon, cx, theme);
            x += button + gap;
        }
        if let Some(entry) = paste {
            self.paste_entry(&entry, None, cx);
        }
        self.canvas_drops(ui.ctx(), cx);
    }

    /// The folders of the tree as one picker, for a palette too narrow
    /// for the tree: All, each kind, Favorites and Recent.
    fn material_folder_picker(&mut self, ui: &mut Ui, rect: Rect, theme: &Theme) {
        let mut nodes = vec![
            (Node::All, tr!("all")),
            (Node::Favorite, tr!("material-favorites")),
            (Node::Recent, tr!("material-recent")),
        ];
        nodes.extend(
            self.material_kinds
                .iter()
                .map(|kind| (Node::Kind(kind.id.clone()), crate::localize(&kind.name))),
        );
        let names: Vec<String> = nodes.iter().map(|(_, name)| name.clone()).collect();
        let view = &mut self.extras.material;
        let mut chosen = nodes
            .iter()
            .position(|(node, _)| *node == view.folder)
            .unwrap_or(0);
        let label = tr!("material-folder");
        let mut inner = crate::panels::child(ui, rect, "material-folder");
        let response = sue_wm::ui::dropdown("sue-paint-material-folder", &mut chosen, &names)
            .label(&label)
            .show_at(&mut inner, rect, theme);
        sue_wm::ui::tooltip(response, &Tip::new(&label), theme);
        if let Some((node, _)) = nodes.get(chosen)
            && *node != view.folder
        {
            view.folder = node.clone();
        }
    }

    /// The tree of folders: All with each kind under it, Favorites and
    /// Recent.
    fn material_tree(&mut self, ui: &mut Ui, rect: Rect, theme: &Theme) {
        let kinds: Vec<(String, String)> = self
            .material_kinds
            .iter()
            .map(|kind| (kind.id.clone(), crate::localize(&kind.name)))
            .collect();
        let mut inner = crate::panels::child(ui, rect, "material-tree");
        let view = &mut self.extras.material;
        let mut open = !view.tree_closed;
        sue_wm::ui::ScrollView::vertical("sue-paint-material-tree")
            .on(theme.panel)
            .show(&mut inner, theme, |ui| {
                let all = tr!("all");
                let output = TreeRow::new("material-all", &all)
                    .icon(Icon::Materials)
                    .expanded(open)
                    .selected(view.folder == Node::All)
                    .show(ui, theme);
                if output.toggled {
                    open = !open;
                }
                if output.response.clicked() {
                    view.folder = Node::All;
                }
                if open {
                    for (id, name) in &kinds {
                        let node = Node::Kind(id.clone());
                        if TreeRow::new(("material-kind", id), name)
                            .depth(1)
                            .icon(kind_icon(id))
                            .selected(view.folder == node)
                            .show(ui, theme)
                            .response
                            .clicked()
                        {
                            view.folder = node;
                        }
                    }
                }
                for (node, label, icon) in [
                    (Node::Favorite, tr!("material-favorites"), Icon::Star),
                    (Node::Recent, tr!("material-recent"), Icon::Recent),
                ] {
                    if TreeRow::new(("material-node", &label), &label)
                        .icon(icon)
                        .selected(view.folder == node)
                        .show(ui, theme)
                        .response
                        .clicked()
                    {
                        view.folder = node;
                    }
                }
            });
        self.extras.material.tree_closed = !open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_search_finds_names_and_tags_in_the_folder_open() {
        let kinds = crate::materials::MaterialKinds::builtin();
        let entries = crate::materials::Library::scan(&kinds, None).entries();
        let tone = entries
            .iter()
            .find(|entry| entry.material.kind == crate::materials::TONE)
            .expect("Sue Paint has tones")
            .clone();
        let mut tagged = tone.clone();
        tagged.tags = vec!["Sky".to_owned(), "clouds".to_owned()];
        assert!(matches(&tagged, &Node::All, "sky"));
        assert!(matches(&tagged, &Node::All, "CLOUD"));
        assert!(matches(
            &tagged,
            &Node::All,
            &format!("{} sky CLOUD", tagged.material.name)
        ));
        assert!(!matches(&tagged, &Node::All, "sky rain"));
        assert!(!matches(&tone, &Node::All, "sky"));
        assert!(matches(
            &tone,
            &Node::Kind(crate::materials::TONE.to_owned()),
            ""
        ));
        assert!(!matches(
            &tone,
            &Node::Kind(crate::materials::IMAGE.to_owned()),
            ""
        ));
        assert!(!matches(&tone, &Node::Favorite, ""));
        assert_eq!(
            crate::materials::tags_of(" sky, Sky ,, clouds "),
            ["sky", "clouds"]
        );
        // Several picked: the tags they share are typed, their own stay.
        let words = |text: &str| crate::materials::tags_of(text);
        let (one, two) = (words("sky, night, blue"), words("Blue, sky, field"));
        let shared = crate::materials::shared_tags([one.as_slice(), &two]);
        assert_eq!(shared, ["sky", "blue"]);
        let after = words("sky, summer");
        let retagged = |tags: &[String]| crate::materials::retagged(tags, &shared, &after);
        assert_eq!(retagged(&one), ["sky", "night", "summer"]);
        assert_eq!(retagged(&two), ["sky", "field", "summer"]);
        assert_eq!(
            ThumbSize::of_command("material.size_list"),
            Some(ThumbSize::List)
        );
        for command in SORT_COMMANDS {
            let sorting = Sorting::of_command(command).expect("a sort command");
            assert_eq!(Sorting::of_word(sorting.word()), Some(sorting));
        }
        // Every kind Sue Paint has shows an icon of its own.
        let icons: Vec<Icon> = kinds.iter().map(|kind| kind_icon(&kind.id)).collect();
        for (index, icon) in icons.iter().enumerate() {
            assert!(!icons[..index].contains(icon), "{icon:?} twice");
        }
    }

    #[test]
    fn materials_sort_by_name_date_and_use() {
        let kinds = crate::materials::MaterialKinds::builtin();
        let own = crate::materials::Library::scan(&kinds, None).entries()[0].clone();
        let made = |name: &str, added: i64, used: i64, uses: i64| {
            let mut entry = own.clone();
            entry.material.name = name.to_owned();
            (entry.added, entry.used, entry.uses) = (added, used, uses);
            entry
        };
        let all = [
            made("sky 10", 0, 0, 0),
            made("Sky 2", 50, 900, 3),
            made("brick", 70, 400, 9),
            made("Cloud", 60, 950, 3),
            made("aster", 0, 0, 0),
        ];
        let sorted = |sorting: Sorting| -> Vec<&str> {
            let mut shown: Vec<&Entry> = all.iter().collect();
            sorting.sort(&mut shown);
            shown.iter().map(|e| e.material.name.as_str()).collect()
        };
        assert_eq!(
            sorted(Sorting::Folder),
            ["sky 10", "Sky 2", "brick", "Cloud", "aster"]
        );
        assert_eq!(
            sorted(Sorting::Name),
            ["aster", "brick", "Cloud", "Sky 2", "sky 10"]
        );
        assert_eq!(
            sorted(Sorting::Added),
            ["brick", "Cloud", "Sky 2", "sky 10", "aster"]
        );
        // As often: the one used last comes first. Never used: as listed.
        assert_eq!(
            sorted(Sorting::Frequency),
            ["brick", "Cloud", "Sky 2", "sky 10", "aster"]
        );
    }
}
