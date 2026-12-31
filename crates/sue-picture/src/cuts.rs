//! The Cut List of an anime episode: a [story](crate::story) read as its
//! cuts. A cut is a page, so it is an ordinary picture; what the list adds
//! is how far it has come ([`STAGE`]), whether it goes back for a retake
//! ([`RETAKE`]) and who draws it ([`ARTIST`]). They are optional
//! properties of the page itself: a page nobody marked holds none of them,
//! and they travel with the page into a shared folder and back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use sue_core::txn::{Batch, Rename, SetProperty};
use sue_core::{Arena, EntityId, Rate, ReversibleTransaction, Time, Value};
use sue_model::picture;

use crate::{anim, doc, review, story};

/// How far a cut has come ([`Stage::key`]; `Text`).
pub const STAGE: &str = "paint.cut.stage";
/// A cut that is to be drawn again (`Bool`).
pub const RETAKE: &str = "paint.cut.retake";
/// Who draws a cut (`Text`).
pub const ARTIST: &str = "paint.cut.artist";

type Edit = Batch<Arena>;

/// The step of the work a cut is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    /// The layout and the first roughs.
    Layout,
    /// The key drawings.
    Keys,
    /// The drawings between the keys.
    Inbetweens,
    /// Painting.
    Color,
    /// Putting it together with its background and effects.
    Composite,
    /// Finished.
    Done,
}

impl Stage {
    /// Every stage, first first.
    pub const ALL: [Self; 6] = [
        Self::Layout,
        Self::Keys,
        Self::Inbetweens,
        Self::Color,
        Self::Composite,
        Self::Done,
    ];

    /// The name it is stored under.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Layout => "layout",
            Self::Keys => "keys",
            Self::Inbetweens => "inbetweens",
            Self::Color => "color",
            Self::Composite => "composite",
            Self::Done => "done",
        }
    }

    /// The stage stored as `key`. A stage this build does not know is
    /// none; it stays stored until someone picks another.
    #[must_use]
    pub fn of_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|stage| stage.key() == key)
    }

    /// Its name, in the language in use.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Self::Layout => tr!("cuts-stage-layout"),
            Self::Keys => tr!("cuts-stage-keys"),
            Self::Inbetweens => tr!("cuts-stage-inbetweens"),
            Self::Color => tr!("cuts-stage-color"),
            Self::Composite => tr!("cuts-stage-composite"),
            Self::Done => tr!("cuts-stage-done"),
        }
    }
}

/// How long a cut is: its timeline's frames and their rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Length {
    /// Frames.
    pub frames: u32,
    /// Frames a second.
    pub rate: Rate,
}

impl Length {
    /// `picture`'s length, if it has a timeline.
    #[must_use]
    pub fn of(arena: &Arena, picture: EntityId) -> Option<Self> {
        anim::timeline(arena, picture).map(|sequence| Self {
            frames: anim::length(arena, picture),
            rate: sequence.rate,
        })
    }

    /// Seconds and frames as a time sheet counts them: `3+12`. A second
    /// of 23.976 frames counts as 24.
    #[must_use]
    pub fn text(self) -> String {
        clock(u64::from(self.frames), self.rate)
    }
}

/// `frames` at `rate` as `seconds+frames`.
fn clock(frames: u64, rate: Rate) -> String {
    let second = whole_second(rate);
    format!("{}+{}", frames / second, frames % second)
}

/// The frames a second of `rate` counts as.
fn whole_second(rate: Rate) -> u64 {
    let (numerator, denominator) = (u64::from(rate.numerator()), u64::from(rate.denominator()));
    ((numerator + denominator / 2) / denominator.max(1)).max(1)
}

/// One row of the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    /// The page.
    pub id: EntityId,
    /// Its place in the story, counted from 1 as the Page Manager does.
    pub number: usize,
    /// Its name.
    pub name: String,
    /// Its length, if it has a timeline.
    pub length: Option<Length>,
    /// How far it has come.
    pub stage: Option<Stage>,
    /// It is to be drawn again.
    pub retake: bool,
    /// Who draws it; empty for nobody.
    pub artist: String,
    /// The review notes on it that are not done.
    pub notes: usize,
    /// Its file, when it is no page of the open project but of another
    /// file in the same shared folder.
    pub file: Option<Elsewhere>,
}

/// The file of a cut that is not open here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Elsewhere {
    /// The file.
    pub path: PathBuf,
    /// A number that changes when the file does.
    pub state: u64,
    /// Who has it open.
    pub open: Option<String>,
}

/// The most cuts one file of a shared folder tells of.
const MOST: usize = 1000;

impl Cut {
    fn value(&self) -> Value {
        let mut out = BTreeMap::from([("name".to_owned(), Value::from(self.name.as_str()))]);
        let mut set = |key: &str, value: Value| out.insert(key.to_owned(), value);
        if let Some(length) = self.length {
            set("frames", Value::Int(length.frames.into()));
            set("rate", Value::Int(length.rate.numerator().into()));
            set("denominator", Value::Int(length.rate.denominator().into()));
        }
        if let Some(stage) = self.stage {
            set("stage", Value::from(stage.key()));
        }
        if self.retake {
            set("retake", Value::from(true));
        }
        if !self.artist.is_empty() {
            set("artist", Value::from(self.artist.as_str()));
        }
        if self.notes > 0 {
            set("notes", Value::Int(self.notes as i64));
        }
        Value::Map(out)
    }

    /// The row of a cut in `file`. What cannot be read is left out.
    fn load(value: &Value, file: &Elsewhere, index: usize) -> Option<Self> {
        let Value::Map(data) = value else { return None };
        let number = |key: &str| {
            let number = data.get(key).and_then(Value::as_i64)?;
            u32::try_from(number).ok()
        };
        let text = |key: &str| data.get(key).and_then(Value::as_str);
        let positive = |key: &str| number(key).filter(|number| *number > 0);
        let length = positive("rate").zip(positive("denominator"));
        Some(Self {
            id: stand_in(&file.path, index),
            number: 0,
            name: text("name")?.to_owned(),
            length: length
                .zip(number("frames"))
                .map(|((numerator, denominator), frames)| Length {
                    frames,
                    rate: Rate::new(numerator, denominator),
                }),
            stage: text("stage").and_then(Stage::of_key),
            retake: data.get("retake").and_then(Value::as_bool) == Some(true),
            artist: text("artist").unwrap_or_default().to_owned(),
            notes: number("notes").unwrap_or(0) as usize,
            file: Some(file.clone()),
        })
    }
}

/// What the list knows cut `index` of the file at `path` by. The page has
/// an id too, but a copy of the file has the same.
fn stand_in(path: &Path, index: usize) -> EntityId {
    let bytes = path.as_os_str().as_encoded_bytes().iter().copied();
    let mut hash = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d_u128;
    for byte in bytes.chain(index.to_le_bytes()) {
        hash = (hash ^ u128::from(byte)).wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    EntityId::from_u128(hash.max(1))
}

/// The cuts the list shows for `picture`: those of its story, or the
/// picture alone.
#[must_use]
pub fn beside(arena: &Arena, picture: EntityId) -> Vec<Cut> {
    match story::story_of(arena, picture) {
        Some(story) => cuts(arena, story),
        None => list(arena, &[picture]),
    }
}

/// What a file of a shared folder tells of the cuts in it, so that the
/// lists of others show them without reading a drawing. `picture` is the
/// one on the canvas.
#[must_use]
pub fn card(arena: &Arena, picture: EntityId) -> Value {
    let cuts = beside(arena, picture);
    Value::List(cuts.iter().take(MOST).map(Cut::value).collect())
}

/// The rows of a file that says `card` of itself, or one row with the
/// file's name when it says nothing.
#[must_use]
pub fn of_card(card: Option<&Value>, name: &str, file: &Elsewhere) -> Vec<Cut> {
    let cuts: Vec<Cut> = match card {
        Some(Value::List(cuts)) => cuts
            .iter()
            .take(MOST)
            .enumerate()
            .filter_map(|(index, cut)| Cut::load(cut, file, index))
            .collect(),
        _ => Vec::new(),
    };
    if !cuts.is_empty() {
        return cuts;
    }
    let plain = Value::Map(BTreeMap::from([("name".to_owned(), Value::from(name))]));
    Cut::load(&plain, file, 0).into_iter().collect()
}

/// The names of the cuts `card` tells of.
#[must_use]
pub fn names(card: Option<&Value>) -> Vec<String> {
    let nowhere = Elsewhere::default();
    let cuts = of_card(card, "", &nowhere).into_iter().map(|cut| cut.name);
    cuts.filter(|name| !name.is_empty()).collect()
}

/// The cuts of `story` in their order.
#[must_use]
pub fn cuts(arena: &Arena, story: EntityId) -> Vec<Cut> {
    list(arena, &story::pages(arena, story))
}

/// `pages` as rows, numbered from 1.
#[must_use]
pub fn list(arena: &Arena, pages: &[EntityId]) -> Vec<Cut> {
    pages
        .iter()
        .enumerate()
        .filter_map(|(index, page)| {
            let entity = arena.get_by_id(*page).ok()?;
            let text = |key: &str| entity.property(key).and_then(Value::as_str);
            Some(Cut {
                id: *page,
                number: index + 1,
                name: entity.name().to_owned(),
                length: Length::of(arena, *page),
                stage: text(STAGE).and_then(Stage::of_key),
                retake: entity
                    .property(RETAKE)
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                artist: text(ARTIST).unwrap_or_default().to_owned(),
                notes: review::open_notes(arena, *page),
                file: None,
            })
        })
        .collect()
}

/// What the line over the list says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// How many cuts.
    pub cuts: usize,
    /// How many are [done](Stage::Done).
    pub done: usize,
    /// Their whole length, `seconds+frames`; empty when none has a
    /// timeline.
    pub length: String,
}

impl Summary {
    /// Counts `cuts`. Cuts of different frame rates are added by the time
    /// they take and counted in the frames of the first.
    pub fn of<'a>(cuts: impl IntoIterator<Item = &'a Cut>) -> Self {
        let mut out = Self::default();
        let mut first: Option<Rate> = None;
        let (mut frames, mut time, mut mixed) = (0_u64, Time::ZERO, false);
        for cut in cuts {
            out.cuts += 1;
            out.done += usize::from(cut.stage == Some(Stage::Done));
            if let Some(length) = cut.length {
                let rate = *first.get_or_insert(length.rate);
                mixed |= rate != length.rate;
                frames += u64::from(length.frames);
                time = time + Time::from_frames(i64::from(length.frames), length.rate);
            }
        }
        if let Some(rate) = first {
            if mixed {
                let per_second = f64::from(rate.numerator()) / f64::from(rate.denominator());
                frames = (time.seconds() * per_second).round().max(0.0) as u64;
            }
            out.length = clock(frames, rate);
        }
        out
    }
}

/// Which cuts the list shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Show {
    /// Every one.
    #[default]
    All,
    /// Those to be drawn again.
    Retakes,
    /// Those at a stage.
    Stage(Stage),
    /// Those of one artist.
    Artist(String),
}

impl Show {
    /// Whether `cut` is shown.
    #[must_use]
    pub fn takes(&self, cut: &Cut) -> bool {
        match self {
            Self::All => true,
            Self::Retakes => cut.retake,
            Self::Stage(stage) => cut.stage == Some(*stage),
            Self::Artist(artist) => cut.artist == *artist,
        }
    }

    /// What can be picked for `cuts`: everything, retakes, each stage and
    /// each artist in use.
    #[must_use]
    pub fn choices(cuts: &[Cut]) -> Vec<Self> {
        let stages: BTreeSet<Stage> = cuts.iter().filter_map(|cut| cut.stage).collect();
        let mut out = vec![Self::All, Self::Retakes];
        out.extend(stages.into_iter().map(Self::Stage));
        out.extend(artists(cuts).into_iter().map(Self::Artist));
        out
    }
}

/// The artists named in `cuts`, each once, by name.
#[must_use]
pub fn artists(cuts: &[Cut]) -> Vec<String> {
    let mut names: Vec<String> = cuts
        .iter()
        .filter(|cut| !cut.artist.is_empty())
        .map(|cut| cut.artist.clone())
        .collect();
    names.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    names.dedup();
    names
}

/// The edit that gives `key` of each of `cuts` `value`, or takes it away.
/// `None` when nothing would change.
fn set(
    arena: &Arena,
    cuts: &[EntityId],
    label: String,
    key: &str,
    value: Option<&Value>,
) -> Option<Edit> {
    let changed: Vec<EntityId> = cuts
        .iter()
        .copied()
        .filter(|id| {
            arena
                .get_by_id(*id)
                .is_ok_and(|entity| entity.property(key) != value)
        })
        .collect();
    (!changed.is_empty()).then(|| {
        changed
            .into_iter()
            .fold(Edit::new(label), |edit, id| match value {
                Some(value) => edit.then(SetProperty::new(id, key, value.clone())),
                None => edit.then(SetProperty::remove(id, key)),
            })
    })
}

/// The edit that puts `cuts` at `stage`, one step.
#[must_use]
pub fn set_stage(arena: &Arena, cuts: &[EntityId], stage: Option<Stage>) -> Option<Edit> {
    let value = stage.map(|stage| Value::from(stage.key()));
    set(arena, cuts, tr!("cuts-set-stage"), STAGE, value.as_ref())
}

/// The edit that marks `cuts` as retakes or takes the mark away, one step.
#[must_use]
pub fn set_retake(arena: &Arena, cuts: &[EntityId], retake: bool) -> Option<Edit> {
    let value = retake.then(|| Value::from(true));
    set(arena, cuts, tr!("cuts-set-retake"), RETAKE, value.as_ref())
}

/// The edit that gives `cuts` to `artist`, one step; an empty name takes
/// the artist away.
#[must_use]
pub fn set_artist(arena: &Arena, cuts: &[EntityId], artist: &str) -> Option<Edit> {
    let artist = artist.trim();
    let value = (!artist.is_empty()).then(|| Value::from(artist));
    set(arena, cuts, tr!("cuts-set-artist"), ARTIST, value.as_ref())
}

/// The edit that names `cut` `name`. `None` for the name it has and for
/// an empty one.
#[must_use]
pub fn rename(arena: &Arena, cut: EntityId, name: &str) -> Option<Edit> {
    let name = name.trim();
    let entity = arena.get_by_id(cut).ok()?;
    (!name.is_empty() && entity.name() != name)
        .then(|| Edit::new(tr!("cuts-rename")).then(Rename::new(cut, name)))
}

/// Takes what is only true of the original away from `copy`, a page
/// copied to be another cut: it starts its own way through the stages and
/// nobody asked for it to be drawn again. Its artist stays.
pub fn as_new(copy: &mut sue_core::Entity) {
    let properties = copy.properties_mut();
    properties.remove(STAGE);
    properties.remove(RETAKE);
}

/// The edit that puts a new cut into `story` right after `after`: a blank
/// page of its size, resolution and paper, with an empty timeline of its
/// rate and length if it has one. Returns the new page too.
///
/// # Errors
/// If `after` is not a page of `story`.
pub fn new_cut(
    arena: &Arena,
    story: EntityId,
    after: EntityId,
) -> Result<(Edit, EntityId), String> {
    let pages = story::pages(arena, story);
    let at = pages
        .iter()
        .position(|page| *page == after)
        .ok_or_else(|| tr!("that-is-not-a-page"))?;
    let (mut page, id) = story::add_page(arena, story, after, at + 1)?;
    // The timeline's folder goes over the new page's own layers, so it is
    // made for the page as it will be.
    let timeline = match Length::of(arena, after) {
        Some(length) => {
            let mut with_page = arena.clone();
            page.apply(&mut with_page)
                .map_err(|error| error.to_string())?;
            let made = anim::new_timeline_at_rate(&with_page, id, length.rate, length.frames);
            page.revert(&mut with_page)
                .map_err(|error| error.to_string())?;
            Some(made)
        }
        None => None,
    };
    let names: BTreeSet<&str> = pages
        .iter()
        .filter_map(|page| arena.get_by_id(*page).ok())
        .map(sue_core::Entity::name)
        .collect();
    let before = arena.get_by_id(after).map_or("", |entity| entity.name());
    let edit = Edit::new(tr!("cuts-new"))
        .then(page)
        .then(Rename::new(id, next_name(before, &names)));
    let edit = match timeline {
        Some(timeline) => edit.then(timeline),
        None => edit,
    };
    Ok((edit, id))
}

/// The project of a new cut that is a file of its own in a shared folder:
/// a cut like the one of `picture`, by itself, with the page number
/// `number`. `taken` are the names of the cuts in that folder.
///
/// # Errors
/// If `picture` cannot be read.
pub fn new_file(
    arena: &Arena,
    picture: EntityId,
    number: i64,
    taken: &BTreeSet<&str>,
) -> Result<Arena, String> {
    let why = |error: sue_core::TxnError| error.to_string();
    let mut with = arena.clone();
    let story = match story::story_of(arena, picture) {
        Some(story) => story,
        None => {
            let (mut begin, story) = story::begin(arena, picture);
            begin.apply(&mut with).map_err(why)?;
            story
        }
    };
    let (mut edit, cut) = new_cut(&with, story, picture)?;
    edit.apply(&mut with).map_err(why)?;
    let before = arena.get_by_id(picture).map_or("", |entity| entity.name());
    Rename::new(cut, next_name(before, taken))
        .apply(&mut with)
        .map_err(why)?;
    let mut file = story::alone(&with, cut);
    if let Ok(story) = file.get_by_id_mut(story) {
        story
            .properties_mut()
            .set(story::FIRST_NUMBER, Value::from(number));
    }
    Ok(file)
}

/// The number at the end of `name`, as in `Page 004`.
#[must_use]
pub fn number_of(name: &str) -> Option<i64> {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    name[stem.len()..].parse().ok()
}

/// The name after `name` that `taken` does not hold: the number at its
/// end counted on, as wide as it was (`c009` to `c010`), or a 2 after a
/// name without one.
#[must_use]
pub fn next_name(name: &str, taken: &BTreeSet<&str>) -> String {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &name[stem.len()..];
    let (stem, width, mut number) = match digits.parse::<u64>() {
        Ok(number) => (stem.to_owned(), digits.len(), number),
        Err(_) => (format!("{} ", name.trim_end()), 1, 1),
    };
    loop {
        number = number.saturating_add(1);
        let next = format!("{stem}{number:0width$}");
        if !taken.contains(next.as_str()) || number == u64::MAX {
            return next;
        }
    }
}

/// The project a job of the render queue needs for `cut`: that page alone,
/// numbered as it was, with the pages its linked layers take their picture
/// from.
#[must_use]
pub fn alone(arena: &Arena, cut: EntityId) -> Arena {
    let linked: BTreeSet<EntityId> = arena
        .iter()
        .filter_map(|(_, layer)| Some((layer.id(), doc::linked::source(arena, layer.id())?)))
        .filter(|(layer, _)| picture::picture_of(arena, *layer) == Some(cut))
        .filter_map(|(_, source)| picture::picture_of(arena, source))
        .collect();
    let linked: Vec<EntityId> = linked.into_iter().collect();
    story::alone_with(arena, cut, &linked)
}

/// `cuts` as text with a tab between columns and a line for each row, the
/// column names first, for any table program.
#[must_use]
pub fn table<'a>(cuts: impl IntoIterator<Item = &'a Cut>) -> String {
    let plain = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = [
        tr!("cuts-column-number"),
        tr!("cuts-column-name"),
        tr!("cuts-column-length"),
        tr!("cuts-column-stage"),
        tr!("cuts-column-retake"),
        tr!("cuts-column-artist"),
        tr!("cuts-column-notes"),
    ]
    .join("\t");
    out.push('\n');
    for cut in cuts {
        let row = [
            cut.number.to_string(),
            plain(&cut.name),
            cut.length.map(Length::text).unwrap_or_default(),
            cut.stage.map(Stage::name).unwrap_or_default(),
            if cut.retake {
                tr!("cuts-column-retake")
            } else {
                String::new()
            },
            plain(&cut.artist),
            match cut.notes {
                0 => String::new(),
                notes => notes.to_string(),
            },
        ];
        out.push_str(&row.join("\t"));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::NewPicture;
    use sue_core::UndoStack;

    fn spec() -> NewPicture {
        NewPicture {
            name: "c001".into(),
            width: 40,
            height: 30,
            dpi: 144.0,
            paper: Some(sue_core::Color::srgb8(250, 240, 230)),
            timelapse: false,
            deep: false,
        }
    }

    /// An episode of three cuts, `c001` to `c003`: 84 and 36 frames at 24
    /// a second and one without a timeline.
    fn episode() -> (Arena, UndoStack<Arena>, EntityId, Vec<EntityId>) {
        let mut arena = Arena::new();
        let mut history = UndoStack::new();
        let (edit, story, pages) = story::create(&spec(), 3, "Episode", false).unwrap();
        history.apply(&mut arena, edit).unwrap();
        for (index, page) in pages.iter().enumerate() {
            let edit = Edit::new("name").then(Rename::new(*page, format!("c00{}", index + 1)));
            history.apply(&mut arena, edit).unwrap();
        }
        for (page, frames) in [(pages[0], 84), (pages[1], 36)] {
            let edit = anim::new_timeline(&arena, page, 24, frames);
            history.apply(&mut arena, edit).unwrap();
        }
        (arena, history, story, pages)
    }

    #[test]
    fn a_page_nobody_marked_holds_nothing_and_reads_as_empty() {
        let (arena, _, story, pages) = episode();
        let cuts = cuts(&arena, story);
        assert_eq!(cuts.len(), 3);
        assert_eq!((cuts[0].number, cuts[0].name.as_str()), (1, "c001"));
        assert_eq!(cuts[0].length.unwrap().text(), "3+12");
        assert_eq!(cuts[1].length.unwrap().text(), "1+12");
        assert_eq!(cuts[2].length, None);
        for (cut, page) in cuts.iter().zip(&pages) {
            assert_eq!((cut.stage, cut.retake, cut.notes), (None, false, 0));
            assert!(cut.artist.is_empty());
            let entity = arena.get_by_id(*page).unwrap();
            assert!(
                [STAGE, RETAKE, ARTIST]
                    .iter()
                    .all(|key| entity.property(key).is_none())
            );
        }
        let summary = Summary::of(&cuts);
        assert_eq!((summary.cuts, summary.done), (3, 0));
        assert_eq!(summary.length, "5+0");
    }

    #[test]
    fn several_cuts_change_in_one_step_and_undo_exactly() {
        let (mut arena, mut history, story, pages) = episode();
        let before = cuts(&arena, story);
        let depth = history.depth();
        let edit = set_stage(&arena, &pages, Some(Stage::Color)).unwrap();
        history.apply(&mut arena, edit).unwrap();
        let edit = set_retake(&arena, &pages[..2], true).unwrap();
        history.apply(&mut arena, edit).unwrap();
        let edit = set_artist(&arena, &pages[1..], "  Mei ").unwrap();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(history.depth(), depth + 3);
        let now = cuts(&arena, story);
        assert!(now.iter().all(|cut| cut.stage == Some(Stage::Color)));
        assert_eq!(
            now.iter().map(|cut| cut.retake).collect::<Vec<_>>(),
            [true, true, false]
        );
        assert_eq!(now[2].artist, "Mei");
        // The same again is nothing to do.
        assert!(set_stage(&arena, &pages, Some(Stage::Color)).is_none());
        assert!(set_retake(&arena, &pages[2..], false).is_none());
        assert!(set_artist(&arena, &pages[1..], "Mei").is_none());
        assert!(rename(&arena, pages[0], " c001 ").is_none());
        assert!(rename(&arena, pages[0], "  ").is_none());
        // Emptied again, the properties are gone.
        for edit in [
            set_stage(&arena, &pages, None),
            set_retake(&arena, &pages, false),
            set_artist(&arena, &pages, ""),
        ] {
            history.apply(&mut arena, edit.unwrap()).unwrap();
        }
        assert_eq!(cuts(&arena, story), before);
        for _ in 0..6 {
            history.undo(&mut arena).unwrap();
        }
        assert_eq!(cuts(&arena, story), before);
        assert_eq!(history.depth(), depth);
    }

    #[test]
    fn a_stage_of_a_newer_build_reads_as_none_and_stays_stored() {
        let (mut arena, _, story, pages) = episode();
        let mut edit = Edit::new("later").then(SetProperty::new(pages[0], STAGE, "grading"));
        edit.apply(&mut arena).unwrap();
        assert_eq!(cuts(&arena, story)[0].stage, None);
        assert_eq!(
            arena.get_by_id(pages[0]).unwrap().property(STAGE),
            Some(&Value::from("grading"))
        );
        for stage in Stage::ALL {
            assert_eq!(Stage::of_key(stage.key()), Some(stage));
        }
    }

    #[test]
    fn the_filter_offers_only_what_is_in_use() {
        let (mut arena, _, story, pages) = episode();
        assert_eq!(
            Show::choices(&cuts(&arena, story)),
            [Show::All, Show::Retakes]
        );
        for mut edit in [
            set_stage(&arena, &pages[..1], Some(Stage::Done)).unwrap(),
            set_stage(&arena, &pages[1..], Some(Stage::Keys)).unwrap(),
            set_artist(&arena, &pages[..1], "ren").unwrap(),
            set_artist(&arena, &pages[1..], "Aiko").unwrap(),
            set_retake(&arena, &pages[2..], true).unwrap(),
        ] {
            edit.apply(&mut arena).unwrap();
        }
        let cuts = cuts(&arena, story);
        assert_eq!(
            Show::choices(&cuts),
            [
                Show::All,
                Show::Retakes,
                Show::Stage(Stage::Keys),
                Show::Stage(Stage::Done),
                Show::Artist("Aiko".into()),
                Show::Artist("ren".into()),
            ]
        );
        let shown = |show: Show| -> Vec<usize> {
            let taken = cuts.iter().filter(|cut| show.takes(cut));
            taken.map(|cut| cut.number).collect()
        };
        assert_eq!(shown(Show::All), [1, 2, 3]);
        assert_eq!(shown(Show::Retakes), [3]);
        assert_eq!(shown(Show::Stage(Stage::Keys)), [2, 3]);
        assert_eq!(shown(Show::Artist("ren".into())), [1]);
        let summary = Summary::of(cuts.iter().filter(|cut| Show::Retakes.takes(cut)));
        assert_eq!((summary.cuts, summary.length.as_str()), (1, ""));
    }

    #[test]
    fn lengths_count_in_whole_seconds_at_every_rate() {
        let text = |frames, rate| Length { frames, rate }.text();
        assert_eq!(text(1, Rate::FPS_24), "0+1");
        assert_eq!(text(24, Rate::FPS_23_976), "1+0");
        assert_eq!(text(75, Rate::FPS_29_97), "2+15");
        assert_eq!(text(7, Rate::new(1, 2)), "7+0");
        // A second at 24 and a second at 30 are two seconds.
        let (mut arena, _, story, pages) = episode();
        for (page, rate, frames) in [(pages[0], 24, 24), (pages[1], 30, 30)] {
            anim::new_timeline(&arena, page, rate, frames)
                .apply(&mut arena)
                .unwrap();
        }
        assert_eq!(Summary::of(&cuts(&arena, story)).length, "2+0");
    }

    #[test]
    fn a_new_cut_is_blank_and_as_long_as_the_one_before_it() {
        let (mut arena, mut history, story, pages) = episode();
        let edit = set_stage(&arena, &pages, Some(Stage::Done)).unwrap();
        history.apply(&mut arena, edit).unwrap();
        let entities = arena.len();
        let (edit, added) = new_cut(&arena, story, pages[0]).unwrap();
        history.apply(&mut arena, edit).unwrap();
        let now = cuts(&arena, story);
        assert_eq!(now[1].id, added);
        // c002 and c003 are taken.
        assert_eq!(now[1].name, "c004");
        assert_eq!((now[1].stage, now[1].length), (None, now[0].length));
        let page = arena.get_by_id(added).unwrap();
        assert_eq!(picture::size(page), Some([40, 30]));
        assert_eq!(
            page.property(picture::DPI).and_then(Value::as_f64),
            Some(144.0)
        );
        let layers = doc::layers(&arena, added);
        assert_eq!(layers.len(), 3, "paper, a layer and the cels' folder");
        assert!(doc::is_folder(&arena, layers[2].id), "the folder on top");
        let sequence = anim::timeline(&arena, added).unwrap();
        assert!(sequence.tracks.iter().all(|track| track.clips().is_empty()));
        history.undo(&mut arena).unwrap();
        assert_eq!(arena.len(), entities);
        assert_eq!(story::pages(&arena, story), pages);

        // After a cut without a timeline comes one without.
        let (edit, added) = new_cut(&arena, story, pages[2]).unwrap();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(story::pages(&arena, story).last(), Some(&added));
        assert_eq!(cuts(&arena, story)[3].length, None);
        assert!(new_cut(&arena, story, story).is_err());
    }

    #[test]
    fn names_count_on() {
        let taken: BTreeSet<&str> = ["c009", "c010", "Opening", "Opening 2"].into();
        assert_eq!(next_name("c009", &taken), "c011");
        assert_eq!(next_name("c099", &taken), "c100");
        assert_eq!(next_name("Opening", &taken), "Opening 3");
        assert_eq!(next_name("Page 1", &taken), "Page 2");
        assert_eq!(next_name("7", &taken), "8");
    }

    #[test]
    fn a_duplicated_cut_starts_afresh_and_halves_keep_what_they_are() {
        let (mut arena, _, story, pages) = episode();
        for mut edit in [
            set_stage(&arena, &pages, Some(Stage::Done)).unwrap(),
            set_retake(&arena, &pages, true).unwrap(),
            set_artist(&arena, &pages, "Mei").unwrap(),
        ] {
            edit.apply(&mut arena).unwrap();
        }
        let (mut edit, copy) = story::duplicate_page(&arena, story, pages[0]).unwrap();
        edit.apply(&mut arena).unwrap();
        let read = |arena: &Arena, id| {
            let cuts = cuts(arena, story);
            cuts.into_iter().find(|cut| cut.id == id).unwrap()
        };
        let cut = read(&arena, copy);
        assert_eq!((cut.stage, cut.retake), (None, false));
        assert_eq!(cut.artist, "Mei");
        assert_eq!(cut.length, read(&arena, pages[0]).length);
        assert!(read(&arena, pages[0]).retake, "the original is as it was");
        let (mut edit, half) = story::separate(&arena, story, pages[2]).unwrap();
        edit.apply(&mut arena).unwrap();
        let half = read(&arena, half);
        assert_eq!((half.stage, half.retake), (Some(Stage::Done), true));
    }

    #[test]
    fn the_table_has_a_line_for_each_cut() {
        let (mut arena, _, story, pages) = episode();
        for mut edit in [
            rename(&arena, pages[0], "c001\tnight\nrain").unwrap(),
            set_stage(&arena, &pages[..1], Some(Stage::Keys)).unwrap(),
            set_retake(&arena, &pages[1..2], true).unwrap(),
            set_artist(&arena, &pages[..1], "Mei").unwrap(),
        ] {
            edit.apply(&mut arena).unwrap();
        }
        let mut rows = cuts(&arena, story);
        rows[1].notes = 2;
        assert_eq!(
            table(&rows),
            "No.\tName\tLength\tStage\tRetake\tArtist\tNotes\n\
             1\tc001 night rain\t3+12\tKeys\t\tMei\t\n\
             2\tc002\t1+12\t\tRetake\t\t2\n\
             3\tc003\t\t\t\t\t\n"
        );
    }

    #[test]
    fn open_notes_are_counted_without_the_done_ones() {
        let (mut arena, _, story, pages) = episode();
        let mut ids = Vec::new();
        for text in ["higher", "slower"] {
            let by = review::By {
                author: "Mei",
                date: "2026-12-30",
            };
            let (mut edit, id) = review::add(&arena, pages[0], 3, None, by, text);
            edit.apply(&mut arena).unwrap();
            ids.push(id);
        }
        assert_eq!(cuts(&arena, story)[0].notes, 2);
        let mut edit = review::set_done(&arena, ids[0], true);
        edit.apply(&mut arena).unwrap();
        assert_eq!(cuts(&arena, story)[0].notes, 1);
        assert_eq!(cuts(&arena, story)[1].notes, 0);
    }

    #[test]
    fn a_new_file_has_the_next_cut_by_itself() {
        let (arena, _, _, pages) = episode();
        let taken = BTreeSet::from(["c002", "c003", "c004"]);
        for from in [pages[1], pages[0]] {
            let file = new_file(&arena, from, 7, &taken).unwrap();
            let page = file.iter().map(|(_, entity)| entity);
            let page = page.filter(|entity| sue_model::picture::is_picture(entity));
            let own = beside(&file, page.map(sue_core::Entity::id).next().unwrap());
            let [cut] = &own[..] else {
                panic!("one cut: {own:?}")
            };
            assert_eq!((&*cut.name, cut.stage, cut.notes), ("c005", None, 0));
            assert_eq!(cut.length, Length::of(&arena, from));
            let folio = story::Folio::of(&file, story::story_of(&file, cut.id).unwrap());
            assert_eq!(folio.first, 7);
            assert!(!pages.contains(&cut.id));
        }
        assert_eq!(number_of("Page 004"), Some(4));
        assert_eq!(number_of("Page"), None);
        assert_eq!(number_of("7 trees"), None);
    }

    #[test]
    fn a_file_tells_of_its_cuts_and_a_strange_card_harms_nothing() {
        let (mut arena, _, story, pages) = episode();
        for edit in [
            set_stage(&arena, &pages[..2], Some(Stage::Keys)),
            set_artist(&arena, &pages[1..], "Mei"),
            set_retake(&arena, &pages[2..], true),
        ] {
            edit.unwrap().apply(&mut arena).unwrap();
        }
        let file = Elsewhere {
            path: "folder/Page 001.sue".into(),
            state: 7,
            open: Some("Ann".into()),
        };
        let told = of_card(Some(&card(&arena, pages[1])), "Page 001", &file);
        let own = cuts(&arena, story);
        assert_eq!(told.len(), own.len());
        for (told, own) in told.iter().zip(&own) {
            assert_ne!(told.id, own.id);
            let same = Cut {
                id: own.id,
                number: own.number,
                file: None,
                ..told.clone()
            };
            assert_eq!(same, *own);
            assert_eq!(told.file.as_ref(), Some(&file));
        }
        assert_ne!(told[0].id, told[1].id);

        // Nothing told, or nothing that can be read: the file's name.
        let cut = |fields: &[(&str, Value)]| {
            let fields = fields
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()));
            Value::Map(fields.collect())
        };
        for strange in [
            None,
            Some(Value::Int(3)),
            Some(Value::List(vec![Value::from(true), cut(&[])])),
        ] {
            let rows = of_card(strange.as_ref(), "Page 009", &file);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].name, "Page 009");
        }
        let odd = cut(&[
            ("name", Value::from("c001")),
            ("frames", Value::Int(-4)),
            ("rate", Value::Int(0)),
            ("denominator", Value::Int(1)),
            ("stage", Value::from("polish")),
            ("notes", Value::Int(i64::MAX)),
        ]);
        let rows = of_card(Some(&Value::List(vec![odd])), "Page 009", &file);
        let [row] = &rows[..] else { panic!("one row") };
        assert_eq!((&*row.name, row.length, row.stage), ("c001", None, None));
        assert_eq!(row.notes, 0);
    }

    #[test]
    fn a_cut_for_the_queue_brings_only_the_pages_it_takes_pictures_from() {
        let (mut arena, mut history, story, pages) = episode();
        let layer = doc::layers(&arena, pages[0])
            .iter()
            .map(|info| info.id)
            .find(|layer| doc::linked::artwork(&arena, *layer).is_some())
            .unwrap();
        let (edit, _) = doc::linked::paste(&arena, pages[2], None, layer).unwrap();
        history.apply(&mut arena, edit).unwrap();

        let lone = alone(&arena, pages[1]);
        let left = cuts(&lone, story);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, pages[1]);
        assert_eq!(story::Folio::of(&lone, story).first, 2);
        assert_eq!(left[0].length.unwrap().text(), "1+12");

        let lone = alone(&arena, pages[2]);
        // The third page is the second one left, and still page 3.
        assert_eq!(story::pages(&lone, story), [pages[0], pages[2]]);
        assert_eq!(story::Folio::of(&lone, story).first, 2);
        assert!(doc::linked::artwork(&lone, layer).is_some());
        assert_eq!(cuts(&arena, story).len(), 3);
    }
}
