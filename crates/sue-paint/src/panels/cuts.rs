//! The Cut List: the pages of a story as the cuts of an episode, a row
//! each, with their length, stage, retake, artist and open notes, and the
//! way of several of them into the render queue.
//!
//! In a shared folder the files beside the open one are rows too. They
//! show what each file tells of its cuts and are changed where they are
//! open; from here they are opened.
//!
//! What a cut holds and every change of it is in [`crate::cuts`]; here it
//! is seen and asked for. The list is read once for each state of the
//! project and only the rows on screen are laid out.

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::ops::Range;
use std::sync::Arc;

use egui::{
    Align2, Color32, CornerRadius, CursorIcon, Event, Key, PointerButton, Pos2, Rect, Response,
    Sense, Ui, Vec2, pos2, vec2,
};
use sue_core::{Arena, EntityId};
use sue_platform::TextureUpload;
use sue_wm::shared::{PageSeen, Pages, SharedAsk};
use sue_wm::ui::{
    self as wm_ui, Density, EmptyState, MenuEvent, MenuRequest, MenuState, ScrollView, Space,
    TextRole, Tip,
};
use sue_wm::{AppletContext, ItemState, MenuItem, ShellRequest, Theme, icons::Icon};

use crate::cuts::{self, Cut, Elsewhere, Show, Stage, Summary};
use crate::studio::SuePaint;
use crate::{doc, story};

#[cfg(test)]
mod tests;
mod thumbs;

use thumbs::Thumbs;

/// What the queue can make of a cut: the name in the menu of Add to Queue
/// and the export command whose dialog asks for the rest.
const FORMATS: [(&str, &str); 5] = [
    ("movie-ellipsis", "file.export.movie"),
    ("image-sequence-ellipsis", "file.export.sequence"),
    ("animated-gif-ellipsis", "file.export.gif"),
    ("animated-sticker-apng-ellipsis", "file.export.apng"),
    ("animated-webp-ellipsis", "file.export.webp_animation"),
];

/// How wide the columns are. The name takes what is left.
const NUMBER: f32 = 34.0;
const LENGTH: f32 = 56.0;
const STAGE: f32 = 120.0;
const RETAKE: f32 = 46.0;
const ARTIST: f32 = 128.0;
const NOTES: f32 = 40.0;
/// The least a name gets. Below it columns are left out.
const NAME: f32 = 108.0;
/// The shape a small picture is fitted into.
const PICTURE_SHAPE: f32 = 16.0 / 9.0;
/// How long after a click on a picked name typing begins, in seconds: a
/// double click opens the cut instead.
const RENAME_AFTER: f64 = 0.35;

/// The lines of a row's menu.
const OPEN: &str = "cuts.open";
const RENAME: &str = "cuts.rename";
const NEW: &str = "cuts.new";
const PICK_ALL: &str = "cuts.pick_all";

/// What is being typed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Name,
    Artist,
}

#[derive(Clone, Debug)]
struct Typing {
    cut: EntityId,
    field: Field,
    text: String,
    /// The field still has to take the keys.
    fresh: bool,
}

/// The list as it is at one state of the project.
#[derive(Debug)]
struct List {
    /// The story, or the picture that is in none.
    of: EntityId,
    story: Option<EntityId>,
    revision: u64,
    show: Show,
    /// The folder of the open project as it was when this was read.
    folder: u64,
    cuts: Vec<Cut>,
    /// Which of them the open project holds. The others are in files of
    /// their own.
    own: Range<usize>,
    /// Which of them are shown, by index.
    shown: Vec<usize>,
    summary: Summary,
    choices: Vec<Show>,
    artists: Vec<String>,
}

impl List {
    /// `picture`'s story as cuts, those `show` takes, among the files of
    /// the shared folder it lies in.
    fn read(arena: &Arena, picture: EntityId, show: &Show, folder: Option<&Pages>) -> Self {
        let story = story::story_of(arena, picture);
        let (cuts, own) = among(cuts::beside(arena, picture), folder);
        let choices = Show::choices(&cuts);
        // What nobody has any more is no choice: everything shows again.
        let show = match choices.contains(show) {
            true => show.clone(),
            false => Show::All,
        };
        let shown: Vec<usize> = (0..cuts.len())
            .filter(|index| show.takes(&cuts[*index]))
            .collect();
        Self {
            of: story.unwrap_or(picture),
            story,
            revision: arena.revision(),
            summary: Summary::of(shown.iter().map(|index| &cuts[*index])),
            artists: cuts::artists(&cuts),
            show,
            folder: 0,
            cuts,
            own,
            shown,
            choices,
        }
    }

    /// Whether the open project holds `cut`.
    fn holds(&self, cut: EntityId) -> bool {
        self.cuts[self.own.clone()]
            .iter()
            .any(|known| known.id == cut)
    }

    /// The cut in row `row`.
    fn at(&self, row: usize) -> Option<&Cut> {
        self.cuts.get(*self.shown.get(row)?)
    }

    fn row_of(&self, cut: EntityId) -> Option<usize> {
        self.shown
            .iter()
            .position(|index| self.cuts[*index].id == cut)
    }

    /// The line over the list.
    fn text(&self) -> String {
        let all = self.cuts.len();
        let Summary { cuts, done, length } = &self.summary;
        let mut parts = vec![if *cuts == all {
            tr!("cuts-count", count = all)
        } else {
            tr!("cuts-count-of", shown = cuts, count = all)
        }];
        parts.push(tr!("cuts-done", count = done));
        if !length.is_empty() {
            parts.push(tr!("cuts-length", length = length));
        }
        parts.join(", ")
    }

    /// Where a cut let go over place `gap` between the rows ends up in
    /// the story. It cannot leave its file.
    fn landing(&self, cut: EntityId, gap: usize) -> Option<usize> {
        let from = self.cuts.iter().position(|known| known.id == cut)?;
        if !self.own.contains(&from) {
            return None;
        }
        let to = match self.shown.get(gap) {
            Some(index) => *index,
            None => self.shown.last()? + 1,
        };
        let to = if from < to { to - 1 } else { to };
        Some(to.clamp(self.own.start, self.own.end - 1) - self.own.start)
    }
}

/// `own`, the cuts of the open project, in their place among those of the
/// other files in `folder`, all numbered from 1, and where they are.
fn among(own: Vec<Cut>, folder: Option<&Pages>) -> (Vec<Cut>, Range<usize>) {
    let count = own.len();
    let Some(folder) = folder else {
        return (own, 0..count);
    };
    let mut own = Some(own);
    let mut start = 0;
    let mut cuts = Vec::new();
    for seen in &folder.all {
        if seen.page.path == folder.open {
            start = cuts.len();
            cuts.extend(own.take().unwrap_or_default());
        } else {
            let page = &seen.page;
            cuts.extend(cuts::of_card(page.card.as_ref(), &page.name, &file(seen)));
        }
    }
    // A page that has no file yet comes last.
    if let Some(own) = own {
        start = cuts.len();
        cuts.extend(own);
    }
    for (index, cut) in cuts.iter_mut().enumerate() {
        cut.number = index + 1;
    }
    (cuts, start..start + count)
}

fn file(seen: &PageSeen) -> Elsewhere {
    let mut state = DefaultHasher::new();
    seen.page.modified.hash(&mut state);
    if let Some(saved) = &seen.look.saved {
        saved.version.to_string().hash(&mut state);
    }
    Elsewhere {
        path: seen.page.path.clone(),
        state: state.finish(),
        open: seen.open.first().map(|claim| claim.person.clone()),
    }
}

/// What the palette asks for once it is drawn.
#[derive(Debug, PartialEq)]
enum Ask {
    Stage(Vec<EntityId>, Option<Stage>),
    Retake(Vec<EntityId>, bool),
    Artist(Vec<EntityId>, String),
    Name(EntityId, String),
    Open(EntityId),
    Notes(EntityId),
    /// A new cut after this one.
    New(EntityId),
    /// This cut to this place in the story.
    Move(EntityId, usize),
    /// The table on the clipboard.
    Copy,
    /// The cuts to the render queue, as this export command makes them.
    Queue(&'static str),
}

/// The palette's own state. Nothing of it is saved.
#[derive(Debug, Default)]
pub(crate) struct CutsUi {
    list: Option<Arc<List>>,
    show: Show,
    picked: BTreeSet<EntityId>,
    /// Where a range picked with Shift begins.
    anchor: Option<EntityId>,
    /// The cut the arrow keys go on from: the one last picked.
    at: Option<EntityId>,
    /// A row was pressed: the list takes the arrow keys.
    takes_keys: bool,
    typing: Option<Typing>,
    /// A name to type over once no double click came.
    rename: Option<(EntityId, f64)>,
    drag: Option<EntityId>,
    /// A cut to scroll to.
    reveal: Option<EntityId>,
    thumbs: Thumbs,
    /// The shared folder the open project is a page of, and how often it
    /// was handed over.
    folder: Option<Pages>,
    handed: u64,
    /// The files there were when New Cut asked for one more.
    awaited: Option<BTreeSet<std::path::PathBuf>>,
    /// The list is on screen.
    pub open: bool,
}

impl CutsUi {
    /// The list for the state `arena` is in.
    fn list(&mut self, arena: &Arena, picture: EntityId) -> Arc<List> {
        let of = story::story_of(arena, picture).unwrap_or(picture);
        if let Some(list) = &self.list
            && list.of == of
            && list.revision == arena.revision()
            && list.show == self.show
            && list.folder == self.handed
        {
            return Arc::clone(list);
        }
        let mut list = List::read(arena, picture, &self.show, self.folder.as_ref());
        list.folder = self.handed;
        let list = Arc::new(list);
        self.show = list.show.clone();
        if !self.picked.is_empty() {
            let shown: BTreeSet<EntityId> = list
                .shown
                .iter()
                .map(|index| list.cuts[*index].id)
                .collect();
            self.picked.retain(|cut| shown.contains(cut));
        }
        self.list = Some(Arc::clone(&list));
        list
    }

    /// Takes in what the shared folder holds.
    pub(crate) fn see(&mut self, folder: Option<Pages>) {
        if folder.is_none() && self.folder.is_none() {
            return;
        }
        // The file New Cut asked for.
        let new = self.awaited.as_ref().and_then(|known| {
            let all = &folder.as_ref()?.all;
            all.iter().find(|seen| !known.contains(&seen.page.path))
        });
        if let Some(seen) = new {
            let page = &seen.page;
            let cuts = cuts::of_card(page.card.as_ref(), &page.name, &file(seen));
            let cut = cuts.first().map(|cut| cut.id);
            self.awaited = None;
            self.show = Show::All;
            cut.into_iter().for_each(|cut| self.pick_only(cut));
            self.reveal = cut;
        }
        self.folder = folder;
        self.handed += 1;
    }

    /// The cuts a change in `cut`'s row is for: every picked one of the
    /// open project when it is among them.
    fn targets(&mut self, list: &List, cut: EntityId) -> Vec<EntityId> {
        if !self.picked.contains(&cut) {
            self.pick_only(cut);
        }
        let mut picked = self.picked_in_order(list);
        picked.retain(|cut| list.holds(*cut));
        picked
    }

    fn picked_in_order(&self, list: &List) -> Vec<EntityId> {
        let shown = list.shown.iter().map(|index| list.cuts[*index].id);
        shown.filter(|cut| self.picked.contains(cut)).collect()
    }

    /// The cuts the buttons over the list are for: the picked ones when
    /// they are several, else all that show.
    fn meant(&self, list: &List) -> Vec<EntityId> {
        if self.picked.len() > 1 {
            return self.picked_in_order(list);
        }
        list.shown
            .iter()
            .map(|index| list.cuts[*index].id)
            .collect()
    }

    fn pick_only(&mut self, cut: EntityId) {
        self.picked = BTreeSet::from([cut]);
        (self.anchor, self.at) = (Some(cut), Some(cut));
    }

    /// A click on `cut`: alone, more with Ctrl (or `add`), up to it with
    /// Shift.
    fn click(&mut self, list: &List, cut: EntityId, keys: egui::Modifiers, add: bool) {
        self.at = Some(cut);
        self.takes_keys = true;
        if keys.shift
            && let (Some(from), Some(to)) = (
                self.anchor.and_then(|anchor| list.row_of(anchor)),
                list.row_of(cut),
            )
        {
            let range = (from.min(to)..=from.max(to)).filter_map(|row| list.at(row));
            self.picked = range.map(|cut| cut.id).collect();
        } else if keys.command || add {
            if !self.picked.remove(&cut) {
                self.picked.insert(cut);
            }
            self.anchor = Some(cut);
        } else {
            self.pick_only(cut);
        }
    }

    /// The arrow keys, while the list has them: up and down go from cut to
    /// cut (Home and End to the first and the last, with Shift the range
    /// grows), Enter opens the cut.
    fn keys(&mut self, ui: &Ui, view: Rect, list: &List, theme: &Theme, asks: &mut Vec<Ask>) {
        let sense = Sense::focusable_noninteractive();
        let whole = ui.interact(view, ui.scope_id().with("cuts-list"), sense);
        whole.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::ListBox, true, tr!("cuts-title"))
        });
        if std::mem::take(&mut self.takes_keys) {
            whole.request_focus();
        }
        if self.typing.is_some() || !whole.has_focus() {
            return;
        }
        wm_ui::focus_ring(ui, &whole, 0.0, theme);
        ui.memory_mut(|memory| {
            let arrows = egui::EventFilter {
                vertical_arrows: true,
                ..Default::default()
            };
            memory.set_focus_lock_filter(whole.id, arrows);
        });
        let last = list.shown.len().saturating_sub(1);
        let from = self.at.and_then(|cut| list.row_of(cut));
        let pressed = |key| ui.input(|input| input.key_pressed(key));
        let to = if pressed(Key::Home) {
            Some(0)
        } else if pressed(Key::End) {
            Some(last)
        } else if pressed(Key::ArrowDown) {
            Some(from.map_or(0, |row| (row + 1).min(last)))
        } else if pressed(Key::ArrowUp) {
            Some(from.map_or(last, |row| row.saturating_sub(1)))
        } else {
            None
        };
        if let Some(cut) = to.and_then(|row| list.at(row)) {
            let shift = ui.input(|input| input.modifiers.shift);
            let keys = match shift {
                true => egui::Modifiers::SHIFT,
                false => egui::Modifiers::NONE,
            };
            self.rename = None;
            self.click(list, cut.id, keys, false);
            self.reveal = Some(cut.id);
        }
        let Some(cut) = self.at.and_then(|at| list.at(list.row_of(at)?)) else {
            return;
        };
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Enter)) {
            asks.push(Ask::Open(cut.id));
        }
    }

    /// Ends the typing: what was typed is kept when `keep` says so.
    fn finish(&mut self, list: &List, keep: bool, asks: &mut Vec<Ask>) {
        let Some(Typing {
            cut, field, text, ..
        }) = self.typing.take()
        else {
            return;
        };
        let Some(known) = list
            .cuts
            .iter()
            .find(|known| known.id == cut && known.file.is_none())
            .filter(|_| keep)
        else {
            return;
        };
        match field {
            Field::Name if known.name != text.trim() => asks.push(Ask::Name(cut, text)),
            Field::Artist if known.artist != text.trim() => {
                asks.push(Ask::Artist(self.targets(list, cut), text));
            }
            _ => {}
        }
    }
}

/// Where the columns of a row are, by its left and right edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Columns {
    picture: Option<[f32; 2]>,
    number: [f32; 2],
    name: [f32; 2],
    /// Without a column of its own the length is under the name.
    length: Option<[f32; 2]>,
    stage: [f32; 2],
    retake: [f32; 2],
    artist: Option<[f32; 2]>,
    notes: [f32; 2],
}

impl Columns {
    /// The columns of a row from `left` to `right`, `tall` high. When a
    /// name would have no room the picture goes, then the artist, then
    /// the length moves under the name.
    fn new(left: f32, right: f32, tall: f32, gap: f32) -> Self {
        let picture = (tall - gap) * PICTURE_SHAPE;
        let fixed = NUMBER + STAGE + RETAKE + NOTES + gap * 5.0;
        let room = right - left - fixed - NAME;
        let extra = |widths: &[f32]| widths.iter().map(|width| width + gap).sum::<f32>();
        let [with_picture, with_artist, with_length] = [
            room >= extra(&[picture, ARTIST, LENGTH]),
            room >= extra(&[ARTIST, LENGTH]),
            room >= extra(&[LENGTH]),
        ];
        let mut from = left;
        let mut take = |width: f32| {
            let at = [from, from + width];
            from += width + gap;
            at
        };
        let picture = with_picture.then(|| take(picture));
        let number = take(NUMBER);
        let name_from = from;
        // The rest from the right.
        let mut to = right;
        let mut take = |width: f32| {
            let at = [to - width, to];
            to -= width + gap;
            at
        };
        let notes = take(NOTES);
        let artist = with_artist.then(|| take(ARTIST));
        let retake = take(RETAKE);
        let stage = take(STAGE);
        let length = with_length.then(|| take(LENGTH));
        Self {
            picture,
            number,
            name: [name_from, to.max(name_from)],
            length,
            stage,
            retake,
            artist,
            notes,
        }
    }
}

/// The part of `row` a column takes.
fn cell(row: Rect, [left, right]: [f32; 2]) -> Rect {
    Rect::from_min_max(pos2(left, row.top()), pos2(right, row.bottom()))
}

/// One line of text in `rect`, cut where it does not fit.
fn words(
    ui: &Ui,
    rect: Rect,
    align: Align2,
    text: &str,
    role: TextRole,
    ink: Color32,
    theme: &Theme,
) {
    let font = theme.text_font(role);
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(1.0));
    let galley = ui.painter().layout_job(job);
    let at = align.anchor_size(align.pos_in_rect(&rect), galley.size());
    ui.painter().galley(at.min, galley, ink);
}

/// What the rows need of the rest of Sue.
struct Around<'a> {
    list: &'a List,
    arena: &'a Arena,
    textures: &'a mut dyn TextureUpload,
    theme: &'a Theme,
    density: Density,
    /// The cut on the canvas.
    open: EntityId,
    /// A stroke is under way: no new small pictures.
    still: bool,
}

impl CutsUi {
    /// How tall a row is: room for a picture, and on a touch screen for a
    /// finger.
    fn row_height(density: Density, theme: &Theme) -> f32 {
        density.control_height() + theme.space(Space::P12)
    }

    fn bar(&mut self, ui: &mut Ui, around: &Around<'_>, asks: &mut Vec<Ask>) {
        let theme = around.theme;
        ui.spacing_mut().item_spacing.x = theme.space(Space::P4);
        ui.horizontal(|ui| {
            let new = wm_ui::button("cuts-new", &tr!("cuts-new"))
                .icon(Icon::Plus)
                .show(ui, theme);
            if new.clicked()
                && let Some(after) = self.after(around)
            {
                asks.push(Ask::New(after));
            }
            if crate::studio::queue::offered() {
                self.queue_button(ui, around, asks);
            }
            let copy = wm_ui::icon_button("cuts-copy", Icon::Copy, &tr!("cuts-copy"))
                .enabled(!around.list.shown.is_empty())
                .show(ui, theme);
            if copy.clicked() {
                asks.push(Ask::Copy);
            }
        });
    }

    /// The cut a new one comes after: the last one picked, else the one
    /// on the canvas.
    fn after(&self, around: &Around<'_>) -> Option<EntityId> {
        let picked = self.picked_in_order(around.list);
        let own = |cut: &&EntityId| around.list.holds(**cut);
        picked.iter().rfind(own).copied().or(Some(around.open))
    }

    /// Add to Queue and its menu of formats.
    fn queue_button(&self, ui: &mut Ui, around: &Around<'_>, asks: &mut Vec<Ask>) {
        let theme = around.theme;
        let id = ui.scope_id().with("cuts-queue-menu");
        let mut menu: MenuState = ui.data(|data| data.get_temp(id)).unwrap_or_default();
        let button = wm_ui::button("cuts-queue", &tr!("cuts-queue"))
            .enabled((around.list.shown.iter()).any(|index| around.list.own.contains(index)))
            .show(ui, theme);
        if button.clicked() {
            match menu.is_open() {
                true => menu.close(),
                false => menu.open(),
            }
        }
        let (rect, title) = (button.rect, tr!("cuts-queue"));
        if !menu.is_open() {
            let tip = Tip::new(&title);
            wm_ui::tooltip(button, &tip.help(&tr!("cuts-queue-help")), theme);
        }
        let items =
            FORMATS.map(|(name, command)| MenuItem::action(sue_lang::text("paint", name), command));
        let request = MenuRequest {
            id,
            anchor: rect.left_bottom() + Vec2::Y * theme.space(Space::P2),
            owner: rect,
            items: &items,
            state: &|_| ItemState::on(),
            density: around.density,
        };
        if let MenuEvent::Picked(command) = menu.show(ui.ctx(), &request, theme) {
            let known = FORMATS.iter().find(|(_, known)| *known == command);
            asks.extend(known.map(|(_, command)| Ask::Queue(command)));
        }
        ui.data_mut(|data| data.insert_temp(id, menu));
    }

    /// The line that counts the cuts, and what is shown of them.
    fn summary(&mut self, ui: &mut Ui, rect: Rect, around: &Around<'_>) {
        let (list, theme) = (around.list, around.theme);
        let names: Vec<String> = list
            .choices
            .iter()
            .map(|show| match show {
                Show::All => tr!("cuts-show-all"),
                Show::Retakes => tr!("cuts-show-retakes"),
                Show::Stage(stage) => stage.name(),
                Show::Artist(artist) => artist.clone(),
            })
            .collect();
        let gap = theme.space(Space::P8);
        let width = STAGE.max(ARTIST).min(rect.width() / 2.0);
        let field = Rect::from_min_max(pos2(rect.right() - width, rect.top()), rect.max);
        let label = tr!("cuts-show");
        let (font, soft) = (theme.text_font(TextRole::Body), theme.text_muted());
        let galley = ui.painter().layout_no_wrap(label.clone(), font, soft);
        let beside = pos2(field.left() - gap, rect.center().y);
        let named = Align2::RIGHT_CENTER.anchor_size(beside, galley.size());
        ui.painter().galley(named.min, galley, soft);
        let line = Rect::from_min_max(rect.min, pos2(named.left() - gap, rect.bottom()));
        words(
            ui,
            line,
            Align2::LEFT_CENTER,
            &list.text(),
            TextRole::Body,
            theme.text,
            theme,
        );
        let mut chosen = list
            .choices
            .iter()
            .position(|show| *show == list.show)
            .unwrap_or(0);
        let picked = wm_ui::dropdown("cuts-show", &mut chosen, &names)
            .label(&label)
            .show_at(ui, field, theme);
        if picked.changed()
            && let Some(show) = list.choices.get(chosen)
        {
            self.show = show.clone();
        }
    }

    /// The names of the columns.
    fn heads(ui: &Ui, rect: Rect, columns: &Columns, theme: &Theme) {
        let head = |at: [f32; 2], text: String, align: Align2| {
            let (role, ink) = (TextRole::Caption, theme.text_muted());
            words(ui, cell(rect, at), align, &text, role, ink, theme);
        };
        if let Some(at) = columns.picture {
            head(at, tr!("cuts-column-picture"), Align2::LEFT_CENTER);
        }
        head(
            columns.number,
            tr!("cuts-column-number"),
            Align2::LEFT_CENTER,
        );
        head(columns.name, tr!("cuts-column-name"), Align2::LEFT_CENTER);
        if let Some(at) = columns.length {
            head(at, tr!("cuts-column-length"), Align2::LEFT_CENTER);
        }
        head(columns.stage, tr!("cuts-column-stage"), Align2::LEFT_CENTER);
        head(
            columns.retake,
            tr!("cuts-column-retake"),
            Align2::CENTER_CENTER,
        );
        if let Some(at) = columns.artist {
            head(at, tr!("cuts-column-artist"), Align2::LEFT_CENTER);
        }
        head(
            columns.notes,
            tr!("cuts-column-notes"),
            Align2::CENTER_CENTER,
        );
        ui.painter().hline(
            rect.x_range(),
            wm_ui::snap_line(rect.bottom()),
            theme.hairline(),
        );
    }

    /// The rows on screen.
    fn rows(&mut self, ui: &mut Ui, view: Rect, around: &mut Around<'_>, asks: &mut Vec<Ask>) {
        let (list, theme) = (around.list, around.theme);
        let tall = Self::row_height(around.density, theme);
        ui.spacing_mut().item_spacing.y = Vec2::ZERO.y;
        self.keys(ui, view, list, theme, asks);
        let mut typed = false;
        ScrollView::vertical("sue-paint-cuts")
            .on(theme.panel)
            .show_rows(ui, theme, tall, list.shown.len(), |ui, range| {
                let top = ui.cursor().top() - range.start as f32 * tall;
                let wide = ui.available_width();
                let left = ui.cursor().left();
                let place = |row: usize| {
                    let from = pos2(left, top + row as f32 * tall);
                    Rect::from_min_size(from, vec2(wide, tall))
                };
                if let Some(row) = self.reveal.take().and_then(|cut| list.row_of(cut)) {
                    // Only as far as it takes to see it.
                    ui.scroll_to_rect(place(row), None);
                }
                for row in range {
                    let Some(cut) = list.at(row) else {
                        continue;
                    };
                    let rect = ui.allocate_space(vec2(wide, tall)).1;
                    typed |= self.row(ui, rect, cut, around, asks);
                }
                self.dragged(ui, view, place, around, asks);
            });
        // A row that was scrolled away takes its field with it.
        if !typed && self.typing.as_ref().is_some_and(|typing| !typing.fresh) {
            self.finish(list, true, asks);
        }
    }

    /// Follows the row that is dragged and moves its cut when it is let
    /// go.
    fn dragged(
        &mut self,
        ui: &Ui,
        view: Rect,
        place: impl Fn(usize) -> Rect,
        around: &Around<'_>,
        asks: &mut Vec<Ask>,
    ) {
        let Some(cut) = self.drag else {
            return;
        };
        let (down, pointer, escape, time) = ui.input(|input| {
            (
                input.pointer.primary_down(),
                input.pointer.latest_pos(),
                input.key_pressed(Key::Escape),
                input.stable_dt,
            )
        });
        let Some(pointer) = pointer.filter(|_| !escape) else {
            self.drag = None;
            return;
        };
        let first = place(0);
        let rows = around.list.shown.len();
        let gap = ((pointer.y - first.top()) / first.height()).round();
        let gap = (gap.max(0.0) as usize).min(rows);
        let landing = around.list.landing(cut, gap);
        if !down {
            self.drag = None;
            asks.extend(landing.map(|to| Ask::Move(cut, to)));
            return;
        }
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let y = if gap < rows {
            place(gap).top()
        } else {
            place(rows.saturating_sub(1)).bottom()
        };
        let theme = around.theme;
        ui.painter().hline(
            first.x_range(),
            y.clamp(view.top(), view.bottom()),
            egui::Stroke::new(Theme::STRONG_STROKE, theme.border_active),
        );
        // Near an end the list goes on.
        let past = (view.top() + first.height() / 2.0 - pointer.y).max(0.0)
            - (pointer.y - view.bottom() + first.height() / 2.0).max(0.0);
        if past != 0.0 {
            let speed = past.clamp(-first.height(), first.height()) * time.min(0.1) * 12.0;
            ui.scroll_with_delta(Vec2::Y * speed);
            ui.ctx().request_repaint();
        }
    }

    /// One row. Tells whether a field in it is being typed in.
    fn row(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cut: &Cut,
        around: &mut Around<'_>,
        asks: &mut Vec<Ask>,
    ) -> bool {
        let (list, theme, density) = (around.list, around.theme, around.density);
        let pad = theme.space(Space::P8);
        let gap = theme.space(Space::P8);
        let columns = Columns::new(rect.left() + pad, rect.right() - pad, rect.height(), gap);
        let touch = density == Density::Touch;
        // A finger that drags the list must not carry a row off: there the
        // row is moved, and picked beside others, by its number.
        // The list takes the keys, not each of its rows.
        let sense = if touch {
            Sense::CLICK
        } else {
            Sense::CLICK | Sense::DRAG
        };
        let id = ui.scope_id().with(("cuts-row", cut.id));
        let whole = ui.interact(rect, id, sense);
        let picked = self.picked.contains(&cut.id);
        let title = &cut.name;
        whole.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, picked, title)
        });
        let front = columns.picture.unwrap_or(columns.number)[0];
        let front = cell(rect, [front, columns.number[1]]);
        let grip = touch.then(|| ui.interact(front, id.with("grip"), Sense::click_and_drag()));

        let fill = if picked {
            theme.fill_selected()
        } else if whole.hovered() && self.drag.is_none() {
            theme.fill_hover()
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, CornerRadius::ZERO, fill);
        if cut.id == around.open {
            let mark = theme.space(Space::P2);
            let bar = Rect::from_min_size(rect.min, vec2(mark, rect.height()));
            ui.painter()
                .rect_filled(bar, CornerRadius::ZERO, theme.border_active);
        }
        let ink = theme.text;
        let soft = match picked {
            true => theme.text_muted_on(theme.fill_selected()),
            false => theme.text_muted(),
        };
        if let Some(at) = columns.picture {
            let at = cell(rect, at).shrink2(Vec2::Y * gap / 2.0);
            ui.painter().rect_filled(at, CornerRadius::ZERO, theme.void);
            let shown = around
                .thumbs(self, cut)
                .map(|(texture, [w, h])| (texture, w as f32, h.max(1) as f32));
            if let Some((texture, w, h)) = shown {
                let scale = (at.width() / w).min(at.height() / h);
                let fitted = Rect::from_center_size(at.center(), vec2(w, h) * scale);
                let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                ui.painter()
                    .image(texture, fitted, whole, super::run_button::UNTINTED);
            }
        }
        let number = cut.number.to_string();
        let left = Align2::LEFT_CENTER;
        let at = cell(rect, columns.number);
        words(ui, at, left, &number, TextRole::Body, soft, theme);

        // The name, with the length under it when that has no column, and
        // who has its file open.
        let mut named = cell(rect, columns.name);
        let mut under = Vec::new();
        let length = cut.length.map(cuts::Length::text).unwrap_or_default();
        match columns.length {
            Some(at) => {
                let at = cell(rect, at);
                words(ui, at, left, &length, TextRole::Body, ink, theme);
            }
            None if !length.is_empty() => under.push(length),
            None => {}
        }
        if let Some(person) = cut.file.as_ref().and_then(|file| file.open.as_ref()) {
            under.push(tr!("cuts-has-it", name = person));
        }
        if !under.is_empty() {
            let low = Rect::from_min_max(pos2(named.left(), named.center().y), named.max);
            let under = under.join(", ");
            words(ui, low, left, &under, TextRole::Caption, soft, theme);
            named.max.y = named.center().y + gap / 2.0;
        }
        let naming = |typing: &Typing| typing.cut == cut.id && typing.field == Field::Name;
        let mut typed = false;
        if self.typing.as_ref().is_some_and(naming) {
            typed = self.name_field(ui, cell(rect, columns.name), list, asks, around);
        } else {
            words(ui, named, left, &cut.name, TextRole::Body, ink, theme);
        }
        if cut.file.is_some() {
            Self::told(ui, rect, &columns, cut, theme, density);
            self.worked(ui, &whole, grip.as_ref(), named, cut, around, asks);
            let tip = tr!("cuts-elsewhere");
            wm_ui::tooltip(whole, &Tip::new(title).help(&tip), theme);
            return typed;
        }
        self.stage(ui, cell(rect, columns.stage), cut, around, asks);
        let label = tr!("cuts-column-retake");
        let retake = wm_ui::checkbox(("cuts-retake", cut.id), &label, cut.retake).bare();
        let size = retake.size(ui.painter(), theme, density);
        let at = Rect::from_center_size(cell(rect, columns.retake).center(), size);
        if retake.show_at(ui, at, theme).clicked() {
            asks.push(Ask::Retake(self.targets(list, cut.id), !cut.retake));
        }
        if let Some(at) = columns.artist {
            typed |= self.artist(ui, cell(rect, at), cut, around, asks);
        }
        if cut.notes > 0 {
            let count = cut.notes.to_string();
            let link = wm_ui::link(("cuts-notes", cut.id), &count);
            let size = link.size(ui.painter(), theme);
            let at = Rect::from_center_size(cell(rect, columns.notes).center(), size);
            let response = link.show_at(ui, at, theme);
            if response.clicked() {
                self.pick_only(cut.id);
                asks.push(Ask::Notes(cut.id));
            }
            wm_ui::tooltip(response, &Tip::new(&tr!("cuts-open-notes")), theme);
        }
        self.worked(ui, &whole, grip.as_ref(), named, cut, around, asks);
        typed
    }

    /// The rest of a row that is changed where its file is open.
    fn told(
        ui: &mut Ui,
        rect: Rect,
        columns: &Columns,
        cut: &Cut,
        theme: &Theme,
        density: Density,
    ) {
        let (left, center) = (Align2::LEFT_CENTER, Align2::CENTER_CENTER);
        let say = |ui: &Ui, at: [f32; 2], align: Align2, text: &str| {
            // As far in as the text of the fields above and below it.
            let at = cell(rect, at).shrink2(Vec2::X * theme.space(Space::P8));
            words(ui, at, align, text, TextRole::Body, theme.text, theme);
        };
        if let Some(stage) = cut.stage {
            say(ui, columns.stage, left, &stage.name());
        }
        let label = tr!("cuts-column-retake");
        let retake = wm_ui::checkbox(("cuts-retake", cut.id), &label, cut.retake)
            .bare()
            .enabled(false);
        let size = retake.size(ui.painter(), theme, density);
        let at = Rect::from_center_size(cell(rect, columns.retake).center(), size);
        retake.show_at(ui, at, theme);
        if let Some(at) = columns.artist {
            say(ui, at, left, &cut.artist);
        }
        if cut.notes > 0 {
            say(ui, columns.notes, center, &cut.notes.to_string());
        }
    }

    /// What was done with the row itself: picked, opened, dragged, its
    /// menu.
    #[allow(clippy::too_many_arguments, reason = "one row's parts")]
    fn worked(
        &mut self,
        ui: &Ui,
        whole: &Response,
        grip: Option<&Response>,
        name: Rect,
        cut: &Cut,
        around: &Around<'_>,
        asks: &mut Vec<Ask>,
    ) {
        let (list, now) = (around.list, ui.input(|input| input.time));
        let keys = ui.input(|input| input.modifiers);
        let own = cut.file.is_none();
        if grip.is_some_and(Response::clicked) {
            self.click(list, cut.id, keys, true);
        }
        // Two quick clicks on two rows pick both, they open nothing.
        let twice = whole.double_clicked() && !keys.any() && self.anchor == Some(cut.id);
        if twice {
            self.rename = None;
            asks.push(Ask::Open(cut.id));
        } else if whole.clicked() {
            let alone = self.picked.len() == 1 && self.picked.contains(&cut.id);
            let on_name = whole
                .interact_pointer_pos()
                .is_some_and(|at| name.contains(at));
            if alone && on_name && own && !keys.any() {
                self.rename = Some((cut.id, now + RENAME_AFTER));
            }
            self.click(list, cut.id, keys, false);
        }
        if self.rename.is_some_and(|(id, _)| id == cut.id)
            && let Some((_, due)) = self.rename
        {
            if now >= due {
                self.rename = None;
                self.type_name(cut);
            } else {
                let left = (due - now) as f32;
                ui.ctx().request_repaint_after_secs(left);
            }
        }
        let started = grip.unwrap_or(whole);
        // One cut alone in its file has nowhere to go.
        let moves = own && list.story.is_some() && list.own.len() > 1;
        if started.drag_started_by(PointerButton::Primary) && moves {
            self.rename = None;
            self.drag = Some(cut.id);
        }
        if whole.secondary_clicked() && !self.picked.contains(&cut.id) {
            self.pick_only(cut.id);
        }
        let items = [
            MenuItem::action(tr!("cuts-open"), OPEN),
            MenuItem::action(tr!("cuts-rename"), RENAME),
            MenuItem::action(tr!("cuts-new"), NEW),
            MenuItem::Separator,
            MenuItem::action(tr!("cuts-pick-all"), PICK_ALL),
        ];
        let on = |item: &str| ItemState {
            enabled: own || item != RENAME,
            ..ItemState::on()
        };
        match wm_ui::context_menu(ui, whole, &items, &on, around.theme).as_deref() {
            Some(OPEN) => asks.push(Ask::Open(cut.id)),
            Some(RENAME) => {
                self.pick_only(cut.id);
                self.type_name(cut);
            }
            Some(NEW) if own => asks.push(Ask::New(cut.id)),
            Some(NEW) => asks.push(Ask::New(around.open)),
            Some(PICK_ALL) => {
                self.picked = list.shown.iter().map(|at| list.cuts[*at].id).collect();
            }
            _ => {}
        }
    }

    /// The palette was closed: nothing stays half typed or half dragged.
    pub(crate) fn close(&mut self) {
        (self.typing, self.rename, self.drag) = (None, None, None);
        self.open = false;
    }

    fn type_name(&mut self, cut: &Cut) {
        self.typing = Some(Typing {
            cut: cut.id,
            field: Field::Name,
            text: cut.name.clone(),
            fresh: true,
        });
    }

    /// The field a name is typed in.
    fn name_field(
        &mut self,
        ui: &mut Ui,
        room: Rect,
        list: &List,
        asks: &mut Vec<Ask>,
        around: &Around<'_>,
    ) -> bool {
        let Some(typing) = &mut self.typing else {
            return false;
        };
        let tall = around.density.control_height();
        let at = Rect::from_center_size(room.center(), vec2(room.width(), tall));
        let response = wm_ui::text_field(("cuts-name", typing.cut), &mut typing.text)
            .label(&tr!("cuts-column-name"))
            .show_at(ui, at, around.theme);
        if typing.fresh {
            typing.fresh = false;
            response.request_focus();
            let end = egui::text::CCursor::new(typing.text.chars().count());
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), end);
            let mut state = egui::TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), response.id);
        } else if !response.has_focus() {
            let keep = !ui.input(|input| input.key_pressed(Key::Escape));
            self.finish(list, keep, asks);
            return false;
        }
        true
    }

    fn stage(
        &mut self,
        ui: &mut Ui,
        room: Rect,
        cut: &Cut,
        around: &Around<'_>,
        asks: &mut Vec<Ask>,
    ) {
        let mut names = vec![String::new()];
        names.extend(Stage::ALL.map(Stage::name));
        let now = Stage::ALL
            .iter()
            .position(|stage| Some(*stage) == cut.stage)
            .map_or(0, |at| at + 1);
        let mut chosen = now;
        let tall = around.density.control_height();
        let at = Rect::from_center_size(room.center(), vec2(room.width(), tall));
        let response = wm_ui::input::dropdown_wheel_on_focus(ui, |ui| {
            wm_ui::dropdown(("cuts-stage", cut.id), &mut chosen, &names)
                .label(&tr!("cuts-column-stage"))
                .show_at(ui, at, around.theme)
        });
        if chosen != now {
            // The wheel is the list's again once a stage was picked.
            if ui.input(|input| input.pointer.any_released()) {
                response.surrender_focus();
            }
            let stage = chosen.checked_sub(1).map(|at| Stage::ALL[at]);
            asks.push(Ask::Stage(self.targets(around.list, cut.id), stage));
        }
    }

    /// The artist, typed or picked from the names in use. Tells whether
    /// it is being typed.
    fn artist(
        &mut self,
        ui: &mut Ui,
        room: Rect,
        cut: &Cut,
        around: &Around<'_>,
        asks: &mut Vec<Ask>,
    ) -> bool {
        let ours = |typing: &&Typing| typing.cut == cut.id && typing.field == Field::Artist;
        let known = self.typing.as_ref().filter(ours);
        let typing = known.is_some();
        let mut text = known.map_or_else(|| cut.artist.clone(), |typing| typing.text.clone());
        let tall = around.density.control_height();
        let at = Rect::from_center_size(room.center(), vec2(room.width(), tall));
        let names = &around.list.artists;
        let response = wm_ui::combo(("cuts-artist", cut.id), &mut text, names)
            .label(&tr!("cuts-column-artist"))
            .show_at(ui, at, around.theme);
        let (letters, down, escape) = ui.input(|input| {
            (
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, Event::Text(_) | Event::Paste(_) | Event::Ime(_))),
                input.pointer.any_down(),
                input.key_pressed(Key::Escape),
            )
        });
        let chosen = response.changed() && !letters && names.contains(&text);
        if typing || response.has_focus() || response.changed() {
            if !typing {
                self.finish(around.list, true, asks);
            }
            self.typing = Some(Typing {
                cut: cut.id,
                field: Field::Artist,
                text,
                fresh: false,
            });
        }
        // A press in the list of names takes the keys from the field: the
        // name is known only when it is let go.
        if chosen || typing && !response.has_focus() && !down {
            self.finish(around.list, chosen || !escape, asks);
            return false;
        }
        self.typing
            .as_ref()
            .is_some_and(|typing| typing.cut == cut.id)
    }
}

impl Around<'_> {
    fn thumbs(&mut self, own: &mut CutsUi, cut: &Cut) -> Option<(egui::TextureId, [u32; 2])> {
        match &cut.file {
            Some(file) => own.thumbs.show_file(cut.id, file, self.textures),
            None => (own.thumbs).show(self.arena, cut.id, self.still, self.textures),
        }
    }
}

impl SuePaint {
    /// Shows the Cut List.
    pub(crate) fn open_cuts(&mut self) {
        let cuts = crate::dock::Palette::Cuts;
        if self.bare {
            // Simple Mode has no palettes.
            self.sheet = Some(crate::phone::Sheet::Desktop(cuts));
        } else {
            self.show_palette(cuts);
        }
    }

    /// The palette: the buttons, the line that counts, and the rows.
    pub(crate) fn cuts_panel(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let density = match sue_wm::widgets::is_touch(ui.ctx()) {
            true => Density::Touch,
            false => Density::of(ui),
        };
        density.scope(ui, |ui| self.cuts_window(ui, body, density, cx, theme));
    }

    fn cuts_window(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        density: Density,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let Some(open) = self.picture() else {
            let mut inner = super::child(ui, body, "cuts-empty");
            EmptyState::new("cuts-empty", &tr!("cuts-empty")).show(&mut inner, theme);
            return;
        };
        let mut own = std::mem::take(&mut self.cuts);
        own.open = true;
        let list = own.list(&cx.world.arena, open);
        own.thumbs.poll();
        let mut asks = Vec::new();
        let mut around = Around {
            list: &list,
            arena: &cx.world.arena,
            textures: &mut *cx.textures,
            theme,
            density,
            open,
            still: self.gesture.is_some(),
        };
        let pad = theme.space(Space::P8);
        let tall = density.control_height();
        let mut rest = body;
        let mut strip = |tall: f32| {
            let at = Rect::from_min_size(rest.min, vec2(rest.width(), tall));
            rest.min.y += tall;
            at
        };
        let inset = |rect: Rect| rect.shrink2(Vec2::X * pad);
        strip(pad);
        let bar = inset(strip(tall));
        strip(theme.space(Space::P4));
        let line = inset(strip(tall));
        let heads = inset(strip(tall));
        let mut inner = super::child(ui, bar, "cuts-bar");
        own.bar(&mut inner, &around, &mut asks);
        own.summary(ui, line, &around);
        let columns = Columns::new(
            heads.left(),
            heads.right(),
            CutsUi::row_height(density, theme),
            pad,
        );
        CutsUi::heads(ui, heads, &columns, theme);
        let mut inner = super::child(ui, rest, "cuts-rows");
        if list.shown.is_empty() {
            EmptyState::new("cuts-none", &tr!("cuts-none")).show(&mut inner, theme);
            own.finish(&list, true, &mut asks);
        } else {
            own.rows(&mut inner, rest, &mut around, &mut asks);
        }
        own.thumbs.make(&cx.world.arena);
        if own.thumbs.busy() {
            let soon = std::time::Duration::from_millis(30);
            ui.ctx().request_repaint_after(soon);
        }
        self.cuts = own;
        for ask in asks {
            self.cuts_ask(ui, ask, &list, cx);
        }
    }

    fn cuts_ask(&mut self, ui: &Ui, ask: Ask, list: &List, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let edit = match ask {
            Ask::Stage(cuts, stage) => cuts::set_stage(arena, &cuts, stage),
            Ask::Retake(cuts, retake) => cuts::set_retake(arena, &cuts, retake),
            Ask::Artist(cuts, artist) => cuts::set_artist(arena, &cuts, &artist),
            Ask::Name(cut, name) => cuts::rename(arena, cut, &name),
            Ask::Move(cut, to) => list
                .story
                .and_then(|story| story::move_page(arena, story, cut, to)),
            Ask::Open(cut) => {
                let known = list.cuts.iter().find(|known| known.id == cut);
                match known.and_then(|cut| cut.file.as_ref()) {
                    Some(file) => {
                        let open = SharedAsk::Open(file.path.clone());
                        cx.request(ShellRequest::Shared(open));
                    }
                    None => self.open_cut(cx, cut),
                }
                None
            }
            Ask::Notes(cut) => {
                self.open_cut(cx, cut);
                self.show_palette(crate::dock::Palette::Review);
                None
            }
            Ask::New(after) => {
                self.new_cut(cx, after);
                None
            }
            Ask::Copy => {
                let meant: BTreeSet<EntityId> = self.cuts.meant(list).into_iter().collect();
                let rows = list.cuts.iter().filter(|cut| meant.contains(&cut.id));
                ui.ctx().copy_text(cuts::table(rows));
                None
            }
            Ask::Queue(command) => {
                let mut meant = self.cuts.meant(list);
                meant.retain(|cut| list.holds(*cut));
                self.ask_queue_cuts(cx, command, &meant);
                None
            }
        };
        if let Some(edit) = edit {
            self.apply_to_cuts(cx, edit);
        }
    }

    /// Applies a change of the list. No page may show it, yet the project
    /// wants saving.
    fn apply_to_cuts(&mut self, cx: &mut AppletContext<'_>, edit: doc::Edit) -> bool {
        let done = Self::apply(cx, edit);
        if done && let Some(picture) = self.picture() {
            self.clean.insert(picture, u64::MAX);
        }
        done
    }

    /// Shows `cut` on the canvas. The list stays, but where it covers the
    /// canvas it makes room.
    fn open_cut(&mut self, cx: &mut AppletContext<'_>, cut: EntityId) {
        self.go_to_page(cx, cut);
        if self.sheet == Some(crate::phone::Sheet::Desktop(crate::dock::Palette::Cuts)) {
            self.sheet = None;
        }
    }

    /// Puts a blank cut after `after`, one undo step together with the
    /// story it may begin.
    ///
    /// In a shared folder, where each cut is a file, it is a file too.
    fn new_cut(&mut self, cx: &mut AppletContext<'_>, after: EntityId) {
        if let Some(folder) = &self.cuts.folder
            && cuts::beside(&cx.world.arena, after).len() == 1
        {
            let known = folder.all.iter().map(|seen| seen.page.path.clone());
            self.cuts.awaited = Some(known.collect());
            cx.request(ShellRequest::Shared(SharedAsk::NewCut));
            return;
        }
        crate::commands::story::one_step(cx, tr!("cuts-new"), |cx| {
            let Some(story) = self.ensure_story(cx) else {
                return;
            };
            match cuts::new_cut(&cx.world.arena, story, after) {
                Ok((edit, cut)) => {
                    // It waits in the list until it is opened.
                    self.closed.insert(cut);
                    if self.apply_to_cuts(cx, edit) {
                        self.cuts.show = Show::All;
                        self.cuts.pick_only(cut);
                        self.cuts.reveal = Some(cut);
                    }
                }
                Err(error) => cx.fail(error),
            }
        });
    }
}
