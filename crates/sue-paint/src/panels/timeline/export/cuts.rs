//! Several cuts to the render queue at once: one export dialog for all of
//! them, one folder, a job for each. A cut keeps its own size, frame rate
//! and length; what was changed in the dialog is changed for every one.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sue_core::{Arena, EntityId};
use sue_platform::fs;
use sue_wm::{AppletContext, FilePick, ShellRequest};

use super::{Export, Frames, Kind, animation_format};
use crate::anim;
use crate::dialogs::{AnimDialog, Dialog};
use crate::panels::timeline::forms::Range;
use crate::studio::SuePaint;

/// The longest a file is named, without its ending. A folder and a number
/// still fit behind it on any system.
const LONGEST: usize = 80;

/// The export dialog of several cuts.
#[derive(Clone, Debug)]
pub(crate) struct CutsExport {
    /// The dialog one of them would have, [`Self::shown`]'s.
    pub settings: AnimDialog,
    /// The cuts that are made, in story order.
    pub cuts: Vec<EntityId>,
    /// The name of the cut whose numbers the dialog shows.
    pub shown: String,
    /// The names of those left out: they have no timeline.
    pub left_out: Vec<String>,
}

impl CutsExport {
    /// What the dialog says over its settings.
    pub(crate) fn notes(&self) -> Vec<String> {
        let mut notes = vec![tr!("cuts-queue-count", count = self.cuts.len())];
        if self.cuts.len() > 1 {
            notes.push(tr!("cuts-queue-shown", name = self.shown));
        }
        if !self.left_out.is_empty() {
            notes.push(tr!("cuts-queue-left-out", names = some(&self.left_out)));
        }
        notes
    }
}

/// The jobs of a [`CutsExport`] once their folder is known.
#[derive(Clone, Debug)]
pub(crate) struct CutsJobs {
    folder: PathBuf,
    jobs: Vec<(Export, PathBuf)>,
    /// The names of files that are there already.
    taken: Vec<String>,
}

impl CutsJobs {
    /// What is asked before files are replaced.
    pub(crate) fn question(&self) -> String {
        tr!(
            "cuts-queue-taken",
            count = self.taken.len(),
            names = some(&self.taken)
        )
    }
}

/// The first of `names` as one line of text, and how many more there are.
fn some(names: &[String]) -> String {
    const SHOWN: usize = 6;
    let list = names[..names.len().min(SHOWN)].join(", ");
    match names.len().saturating_sub(SHOWN) {
        0 => list,
        more => tr!("cuts-and-more", names = list, count = more),
    }
}

/// `names` as names for files: safe on every system and never two the
/// same, also where capitals do not count.
pub(crate) fn file_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut taken = HashSet::new();
    names
        .into_iter()
        .map(|name| {
            let name = plain_name(name);
            let mut free = name.clone();
            let mut number = 2;
            while !taken.insert(free.to_lowercase()) {
                free = format!("{name} {number}");
                number += 1;
            }
            free
        })
        .collect()
}

fn plain_name(name: &str) -> String {
    let letter = |c: char| !c.is_control() && !c.is_whitespace() && !r#"<>:"/\|?*()."#.contains(c);
    if !name.chars().any(letter) {
        return tr!("cuts-file");
    }
    let name = sue_wm::shared::for_file_name(name);
    let short: String = name.chars().take(LONGEST).collect();
    let mut name = short.trim_end_matches(['.', ' ']).to_owned();
    // Windows keeps these for devices, whatever ending they have.
    let device = name.split('.').next().unwrap_or_default().trim_end();
    let device = device.to_ascii_uppercase();
    let numbered = |stem: &str| {
        let rest = device.strip_prefix(stem);
        rest.is_some_and(|rest| rest.chars().count() == 1 && rest != "0")
    };
    if ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str()) || numbered("COM") || numbered("LPT")
    {
        name.insert(0, '_');
    }
    name
}

/// `own`, a cut's size, changed as the dialog's `source` was to `size`.
fn resized(own: [u32; 2], source: [u32; 2], size: [u32; 2]) -> [u32; 2] {
    if source == size {
        return own;
    }
    let side = |at: usize| {
        let (own, from, to) = (
            u64::from(own[at]),
            u64::from(source[at].max(1)),
            u64::from(size[at]),
        );
        ((own * to + from / 2) / from).clamp(1, 8192) as u32
    };
    [side(0), side(1)]
}

/// The kind of file each cut is made into, in the settings the dialog was
/// left with.
fn kind_for(settings: &AnimDialog, arena: &Arena, cut: EntityId) -> Option<(Kind, Range, bool)> {
    let sequence = anim::timeline(arena, cut)?;
    let own = SuePaint::export_size_of(arena, cut);
    Some(match settings {
        AnimDialog::Movie(form, _) => {
            let mut form = form.clone();
            form.size = resized(own, form.source, form.size);
            if form.rate == form.source_rate {
                form.rate = sequence.rate;
            }
            let kind = Kind::Movie(form.chosen(), form.settings());
            (kind, form.range, form.camera)
        }
        AnimDialog::Animated(form) => {
            let size = resized(own, form.source, form.size);
            let kind = Kind::Animation(
                animation_format(form.kind, form.loops, form.dither),
                Some(size),
            );
            (kind, form.range, form.camera)
        }
        AnimDialog::Sequence(form) => (Kind::Sequence(form.clone()), form.range, form.camera),
        _ => return None,
    })
}

/// The jobs that make `cuts` in `folder`. A sequence gets a folder of its
/// own there, a new one, since its pictures never replace any.
fn jobs(
    arena: &Arena,
    folder: &Path,
    settings: &AnimDialog,
    cuts: &[EntityId],
) -> Result<CutsJobs, String> {
    let named = cuts
        .iter()
        .map(|cut| arena.get_by_id(*cut).map_or("", |cut| cut.name()));
    let mut out = CutsJobs {
        folder: folder.to_path_buf(),
        jobs: Vec::new(),
        taken: Vec::new(),
    };
    for (cut, name) in cuts.iter().zip(file_names(named)) {
        let Some((kind, range, camera)) = kind_for(settings, arena, *cut) else {
            continue;
        };
        let Some(sequence) = anim::timeline(arena, *cut).cloned() else {
            continue;
        };
        let length = anim::length(arena, *cut);
        let played = anim::setup::Settings::of(arena, *cut).range(length);
        let (target, new) = match &kind {
            Kind::Movie(format, _) => {
                (folder.join(format!("{name}.{}", format.extension())), false)
            }
            Kind::Animation(..) => {
                let AnimDialog::Animated(form) = settings else {
                    continue;
                };
                let extension = form.kind.extension();
                (folder.join(format!("{name}.{extension}")), false)
            }
            Kind::Sequence(form) if form.archive => (folder.join(format!("{name}.zip")), false),
            Kind::Sequence(form) => {
                let mut own = folder.join(&name);
                let mut number = 2;
                while fs::exists(&own) {
                    own = folder.join(format!("{name} {number}"));
                    number += 1;
                }
                (own.join(format!("{name}.{}", form.extension())), true)
            }
        };
        if !new && fs::exists(&target) {
            let file = target.file_name().unwrap_or_default();
            out.taken.push(file.to_string_lossy().into_owned());
        }
        let export = Export {
            target,
            picture: *cut,
            frames: range.frames(length, played),
            camera,
            kind,
        };
        // Only the names and the count are asked of these frames: they
        // need no copy of the project.
        let frames = Frames {
            arena: Arena::new(),
            picture: *cut,
            frames: export.frames.clone(),
            camera,
            output: None,
            sequence,
        };
        let first = export.first(&frames)?;
        out.jobs.push((export, first));
    }
    Ok(out)
}

impl SuePaint {
    /// Asks how `cuts` are made, with the dialog the export `command` has,
    /// to be put in the render queue.
    pub(crate) fn ask_queue_cuts(
        &mut self,
        cx: &mut AppletContext<'_>,
        command: &str,
        cuts: &[EntityId],
    ) {
        let arena = &cx.world.arena;
        let named = |cut: EntityId| {
            let cut = arena.get_by_id(cut);
            cut.map_or_else(|_| String::new(), |cut| cut.name().to_owned())
        };
        let (cuts, without): (Vec<EntityId>, Vec<EntityId>) = cuts
            .iter()
            .partition(|cut| anim::timeline(arena, **cut).is_some());
        // The dialog is that of a cut with sound when there is one, so it
        // asks about the sound and offers a format that can hold it.
        let sounds = |cut: &EntityId| {
            anim::timeline(arena, *cut)
                .is_some_and(|sequence| !anim::audio_tracks(sequence).is_empty())
        };
        let shown = cuts.iter().copied().find(sounds).or(cuts.first().copied());
        let Some((shown, mut settings)) =
            shown.and_then(|cut| Some((cut, self.export_dialog(arena, cut, command)?)))
        else {
            cx.fail(tr!("cuts-queue-none"));
            return;
        };
        // One cut that plays only a part is enough to go by what is played.
        let part = cuts.iter().any(|cut| {
            let length = anim::length(arena, *cut);
            let played = anim::setup::Settings::of(arena, *cut).range(length);
            played != (0, length.saturating_sub(1))
        });
        let range = if part { Range::Played } else { Range::All };
        match &mut settings {
            AnimDialog::Movie(form, _) => form.range = range,
            AnimDialog::Animated(form) => form.range = range,
            AnimDialog::Sequence(form) => {
                form.range = range;
                let any = |has: &dyn Fn(EntityId) -> bool| cuts.iter().any(|cut| has(*cut));
                if form.output.is_none() {
                    let mut frames = cuts
                        .iter()
                        .filter_map(|cut| anim::setup::OutputFrame::of(arena, *cut));
                    form.output = frames.next();
                }
                if form.world.is_none() && any(&|cut| crate::exr::has_world(arena, cut)) {
                    form.world = Some(true);
                }
            }
            _ => {}
        }
        let export = CutsExport {
            settings,
            shown: named(shown),
            left_out: without.into_iter().map(named).collect(),
            cuts,
        };
        let dialog = AnimDialog::Cuts(Box::new(export));
        self.dialog = Some(Dialog::Anim(Box::new(dialog)));
    }

    /// The settings are known: which folder do the files go to?
    pub(crate) fn ask_cuts_folder(&mut self, cx: &mut AppletContext<'_>, export: CutsExport) {
        if let AnimDialog::Sequence(form) = &export.settings {
            if !form.valid_prefix() {
                cx.fail(tr!("sequence-invalid-prefix"));
                return;
            }
            self.anim_ui.pending.sequence = Some(form.clone());
        }
        self.anim_ui.pending.cuts = Some(export);
        cx.request(ShellRequest::PickFile(
            FilePick::open(
                Some(sue_wm::AppletId::new(crate::ID).expect("a valid id")),
                "anim-cuts",
                &tr!("cuts-queue-folder"),
            )
            .folder()
            .starting_in(self.last_dir.clone()),
        ));
    }

    /// The folder was picked. Files that are there already are asked
    /// about first.
    pub(crate) fn cuts_folder(&mut self, cx: &mut AppletContext<'_>, folder: &Path) {
        let Some(export) = self.anim_ui.pending.cuts.take() else {
            return;
        };
        match jobs(&cx.world.arena, folder, &export.settings, &export.cuts) {
            Ok(jobs) if jobs.taken.is_empty() => self.queue_cuts(cx, jobs),
            Ok(jobs) => {
                let dialog = AnimDialog::CutsReplace(Box::new(jobs));
                self.dialog = Some(Dialog::Anim(Box::new(dialog)));
            }
            Err(error) => cx.fail(error),
        }
    }

    /// Puts the jobs in the render queue.
    pub(crate) fn queue_cuts(&mut self, cx: &mut AppletContext<'_>, jobs: CutsJobs) {
        let arena = std::sync::Arc::new(cx.world.arena.clone());
        for (export, first) in jobs.jobs {
            if !self.add_cut_to_queue(cx, &arena, export, &first) {
                return;
            }
        }
        self.last_dir = Some(jobs.folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_named_after_the_cuts_and_never_twice_the_same() {
        let names = [
            "c001",
            "C001",
            "c001 2",
            "c001",
            "rain/night: 2",
            "con",
            "Com1.old",
            "computer",
            " ... ",
            "",
            "夜",
        ];
        assert_eq!(
            file_names(names),
            [
                "c001",
                "C001 2",
                "c001 2 2",
                "c001 3",
                "rain night 2",
                "_con",
                "_Com1.old",
                "computer",
                "Cut",
                "Cut 2",
                "夜",
            ]
        );
        let long = "a".repeat(300);
        let both = file_names([long.as_str(), long.as_str()]);
        assert!(both[0] != both[1] && both.iter().all(|name| name.len() < 100));
    }

    #[test]
    fn a_changed_size_changes_every_cut_by_as_much() {
        let own = [1920, 1080];
        assert_eq!(resized(own, [1280, 720], [1280, 720]), own);
        assert_eq!(resized(own, [1280, 720], [640, 360]), [960, 540]);
        assert_eq!(resized([1, 1], [1280, 720], [1, 1]), [1, 1]);
    }
}
