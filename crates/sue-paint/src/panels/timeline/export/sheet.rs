//! File, Export Animation, Sprite Sheet: the drawings of the timeline in
//! one picture, and a file beside it that says where each of them is.
//!
//! A drawing that is held is one frame of the sheet; how long it shows is
//! in the data. Nothing of the Paper layer is on a sheet: what is empty
//! is clear.

use std::path::{Path, PathBuf};

use sue_core::{PixelFormat, RasterTile2D};
use sue_io::ase;
use sue_io::sheet::{About, LONGEST, Layout, Maker, Settings, Sheet, Tag, Trouble, json};
use sue_io::zip::ZipWriter;
use sue_platform::fs;
use sue_wm::{AppletContext, FileType};

use super::{Done, Frames, Kind, Steps, cropped, write_file, write_whole};
use crate::ase_io::{self, Reel, millis};
use crate::panels::timeline::forms::{Range, archive_required};
use crate::studio::SuePaint;

/// The file beside the sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Data {
    /// JSON with the frames as a list.
    #[default]
    List,
    /// JSON with the frames by name.
    Names,
    /// None.
    Nothing,
}

impl Data {
    pub(crate) const ALL: [Self; 3] = [Self::List, Self::Names, Self::Nothing];

    /// Its name in the render queue's file.
    pub(super) const fn id(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Names => "names",
            Self::Nothing => "nothing",
        }
    }

    pub(super) fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|data| data.id() == id)
    }
}

/// What the sheet's dialog holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SheetForm {
    /// How the frames lie, their gaps and their size.
    pub settings: Settings,
    /// A row of frames for each layer rather than all of them together.
    pub layers: bool,
    pub data: Data,
}

impl SheetForm {
    /// Whether the sheet and its data go into one file, where only one
    /// can be picked.
    fn zipped(&self) -> bool {
        self.data != Data::Nothing && archive_required()
    }

    /// It as words for the render queue's file.
    pub(super) fn to_text(&self) -> String {
        let Settings {
            layout,
            outside,
            between,
            trim,
            merge,
            scale,
        } = self.settings;
        let (layout, across) = match layout {
            Layout::Row => ("row", 0),
            Layout::Column => ("column", 0),
            Layout::Grid(across) => ("grid", across),
            Layout::Packed => ("packed", 0),
        };
        let data = self.data.id();
        let layers = self.layers;
        format!("{layout} {across} {outside} {between} {trim} {merge} {scale} {layers} {data}")
    }

    /// Reads [`Self::to_text`].
    pub(super) fn from_text(text: &str) -> Option<Self> {
        let words: Vec<&str> = text.split(' ').collect();
        let [
            layout,
            across,
            outside,
            between,
            trim,
            merge,
            scale,
            layers,
            data,
        ] = words[..]
        else {
            return None;
        };
        Some(Self {
            settings: Settings {
                layout: match layout {
                    "row" => Layout::Row,
                    "column" => Layout::Column,
                    "grid" => Layout::Grid(across.parse().ok()?),
                    "packed" => Layout::Packed,
                    _ => return None,
                },
                outside: outside.parse().ok()?,
                between: between.parse().ok()?,
                trim: trim.parse().ok()?,
                merge: merge.parse().ok()?,
                scale: scale.parse().ok()?,
            },
            layers: layers.parse().ok()?,
            data: Data::from_id(data)?,
        })
    }
}

/// The frames of the sheet: where each starts and how long it shows.
struct Shots {
    /// The timeline's frame each shows, and its place among the reel's.
    at: Vec<(u32, usize)>,
    ms: Vec<u32>,
    tags: Vec<Tag>,
}

impl Shots {
    /// Those of `reel` that show in `range`, cut to it.
    fn of(reel: &Reel, range: &std::ops::Range<u32>) -> Self {
        let mut out = Self {
            at: Vec::new(),
            ms: Vec::new(),
            tags: Vec::new(),
        };
        let mut first = None;
        for (index, start) in reel.starts.iter().enumerate() {
            let end = reel.starts.get(index + 1).copied().unwrap_or(reel.length);
            let (from, to) = (range.start.max(*start), range.end.min(end));
            if from >= to {
                continue;
            }
            first.get_or_insert(index);
            out.at.push((from, index));
            out.ms.push(u32::from(if (from, to) == (*start, end) {
                reel.ms[index]
            } else {
                millis(to - from, reel.rate)
            }));
        }
        let (first, last) = match (first, out.at.last()) {
            (Some(first), Some((_, last))) => (first, *last),
            _ => return out,
        };
        out.tags = reel
            .tags
            .iter()
            .filter_map(|tag: &ase::Tag| {
                let from = usize::from(tag.from).max(first);
                let to = usize::from(tag.to).min(last);
                (from <= to).then(|| Tag {
                    name: tag.name.clone(),
                    from: from - first,
                    to: to - first,
                    play: tag.play,
                    repeat: tag.repeat,
                })
            })
            .collect();
        out
    }
}

/// What stands in the way of a sheet, in the reader's words.
fn trouble(trouble: Trouble) -> String {
    match trouble {
        Trouble::Empty => tr!("sprites-empty"),
        Trouble::TooLarge([0, 0]) => tr!("sprites-too-large"),
        Trouble::TooLarge([width, height]) => tr!(
            "sprites-too-large-size",
            width = width,
            height = height,
            most = LONGEST
        ),
    }
}

/// `names` with a number after each that was there before.
fn apart(names: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let mut own = name.clone();
        let mut number = 2;
        while out.contains(&own) {
            own = format!("{name} {number}");
            number += 1;
        }
        out.push(own);
    }
    out
}

/// What goes into the files: the sheet, and the JSON when it has one.
struct Made {
    sheet: Sheet,
    json: Option<String>,
}

/// Draws the frames and lays them out. `name` is the sheet's own.
fn make(frames: &Frames, form: &SheetForm, name: &str, steps: Steps<'_>) -> Result<Made, String> {
    let (arena, picture) = (&*frames.arena, frames.picture);
    let reel = ase_io::reel(arena, picture)?.ok_or_else(|| trouble(Trouble::Empty))?;
    let shots = Shots::of(&reel, &frames.frames);
    let mut maker = Maker::new(form.settings);
    let stem = Path::new(name)
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    let mut names = Vec::new();
    let mut layers = Vec::new();
    let mut add = |row: usize, tile: &RasterTile2D| {
        let rgba = tile.bytes().ok_or_else(|| trouble(Trouble::Empty))?;
        let size = [tile.width(), tile.height()];
        maker.add(row as u32, size, rgba).map_err(trouble)
    };
    if form.layers {
        let file = ase_io::save(arena, picture, None)?.ase;
        // The topmost layer first, as the Layer palette has them.
        let rows = file.layers.iter().enumerate().rev();
        let rows: Vec<usize> = rows
            .filter(|(at, layer)| !layer.group && file.shows(*at))
            .map(|(at, _)| at)
            .collect();
        layers = apart(
            rows.iter()
                .map(|at| file.layers[*at].name.clone())
                .collect(),
        );
        let total = rows.len() * shots.at.len();
        for (row, at) in rows.iter().enumerate() {
            for (number, (_, index)) in shots.at.iter().enumerate() {
                steps.go_on()?;
                steps.part(row * shots.at.len() + number, total, 0.9);
                let tile = file
                    .cel_over(*at, *index)
                    .and_then(|rgba| {
                        let [width, height] = [file.width, file.height];
                        RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, rgba).ok()
                    })
                    .and_then(|tile| match frames.output {
                        Some(rect) => cropped(&tile, rect),
                        None => Some(tile),
                    })
                    .ok_or_else(|| trouble(Trouble::Empty))?;
                add(row, &tile)?;
                names.push(format!("{stem} ({}) {number}", layers[row]));
            }
        }
    } else {
        let mut render = frames.renderer(frames.output, false);
        let mut before = None;
        for (number, (frame, _)) in shots.at.iter().enumerate() {
            steps.go_on()?;
            steps.part(number, shots.at.len(), 0.9);
            let failed = || tr!("movie-frame-unavailable", number = u64::from(*frame) + 1);
            let view = frames.view((frame - frames.first()) as usize);
            let view = view.ok_or_else(failed)?;
            let tile = match before.take() {
                Some((was, tile)) if was == view => tile,
                _ => render(&view).ok_or_else(failed)?,
            };
            add(0, &tile)?;
            before = Some((view, tile));
            names.push(format!("{stem} {number}"));
        }
    }
    let sheet = maker.finish().map_err(trouble)?;
    let json = (form.data != Data::Nothing).then(|| {
        let named: Vec<(String, u32)> = names
            .into_iter()
            .zip(shots.ms.iter().copied().cycle())
            .collect();
        json(
            &sheet,
            &About {
                image: name,
                frames: &named,
                tags: &shots.tags,
                layers: &layers,
                by_name: form.data == Data::Names,
            },
        )
    });
    Ok(Made { sheet, json })
}

/// Writes the sheet to `target`, and its data beside it.
pub(super) fn write(
    target: &Path,
    frames: &Frames,
    form: &SheetForm,
    steps: Steps<'_>,
) -> Result<Done, String> {
    let name = |path: &Path| {
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    };
    let zipped = form.zipped();
    let image = if zipped {
        target.with_extension("png")
    } else {
        target.to_path_buf()
    };
    let beside: PathBuf = image.with_extension("json");
    // The picker asked about the picture only.
    if !zipped && form.data != Data::Nothing && fs::exists(&beside) && !fs::exists(target) {
        return Err(tr!("animation-file-exists", name = beside.display()));
    }
    let Made { sheet, json } = make(frames, form, &name(&image), steps)?;
    steps.go_on()?;
    let [width, height] = sheet.size;
    let count = sheet.places.len();
    let png = sue_io::encode_png_small(width, height, &sheet.rgba)?;
    let mut bytes = png.len();
    if let (true, Some(json)) = (zipped, &json) {
        let mut zip = ZipWriter::new();
        zip.add(&name(&image), &png, true);
        zip.add(&name(&beside), json.as_bytes(), false);
        write_file(target, steps, |out| {
            bytes = zip.finish_to(out)?;
            Ok(())
        })?;
    } else {
        write_whole(target, &png, steps)?;
        if let Some(json) = &json {
            bytes += json.len();
            sue_platform::write_atomic(&beside, json.as_bytes())
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(Done {
        frames: count,
        bytes,
        files: 1,
    })
}

impl SuePaint {
    /// The sheet's settings were kept: where does it go?
    pub(crate) fn ask_sheet_file(
        &mut self,
        cx: &mut AppletContext<'_>,
        form: SheetForm,
        range: Range,
    ) {
        if form.zipped() {
            self.pick_animation_zip(cx, "anim-sprites");
        } else {
            let types = vec![FileType::new(&tr!("pref-png"), &["png"])];
            self.pick_export(cx, "anim-sprites", types, "png");
        }
        self.anim_ui.pending.sheet = Some((form, range));
    }

    /// Writes the sprite sheet to `path` in the background.
    pub(crate) fn export_sheet(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let kept = self.anim_ui.pending.sheet.clone();
        let (form, range) = kept.unwrap_or_else(|| (SheetForm::default(), Range::All));
        self.deliver(cx, path, range, true, Kind::Sheet(form));
    }
}
