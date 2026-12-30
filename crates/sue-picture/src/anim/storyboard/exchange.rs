//! The storyboard as an edit list for an editing program, and a revised
//! list as the storyboard.
//!
//! Every panel becomes a shot whose movie or pictures hold exactly its
//! frames, so nothing about a shot has to be guessed on the other side.
//! A shot is known again by the id of its panel, else by its name. Only
//! the order, the lengths and the fades of the panels come back. What the
//! list has beyond that is told in [`Revision::lost`].

use std::collections::HashMap;

use sue_core::{Arena, ComponentKind, EntityId, Rate, Time};
use sue_io::cut::{Cut, Media, Origin, Shot, Sound, SoundTrack, Unread};
use sue_model::Clip;

use super::{Board, Frame, MAX_FRAMES, MAX_PANELS, Panel, Transition, setup, timeline};
use crate::anim::audio::{self, Window, mix::Strip};

#[cfg(test)]
mod tests;

/// A board as an edit list.
#[derive(Clone, Debug)]
pub struct Sent {
    /// The list. Its shots name no files yet, its sounds the names in
    /// [`Self::recordings`].
    pub cut: Cut,
    /// How many frames of the list each frame of the board lasts.
    pub held: u32,
    /// The recordings that are heard, with a file name for each.
    pub recordings: Vec<(EntityId, String)>,
    /// What of the sound an edit list cannot say.
    pub lost: Vec<String>,
}

/// What a list would make of the board.
#[derive(Clone, Debug)]
pub struct Revision {
    /// The board after it.
    pub board: Board,
    /// What changes, a line each.
    pub changes: Vec<String>,
    /// What the list has that the board cannot take over, a line each.
    pub lost: Vec<String>,
}

/// A name as a file name on every system.
fn clean(name: &str) -> String {
    let name = name.replace(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c), " ");
    let words: Vec<&str> = name.split_whitespace().collect();
    let short: String = words.join(" ").chars().take(60).collect();
    let short = short.trim_matches(['.', ' ']);
    if short.is_empty() {
        tr!("board-tab-panel")
    } else {
        short.to_owned()
    }
}

/// A name of letters that mean the same in a path and in a URL. Programs
/// put the names of numbered pictures together without looking at them.
fn safe(name: &str) -> String {
    let letter = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let words: Vec<&str> = name
        .split(|c: char| !letter(c))
        .filter(|word| !word.is_empty())
        .collect();
    words.join("_")
}

/// A name without its case and without the ending of a media file.
fn plain(name: &str) -> String {
    const ENDINGS: [&str; 16] = [
        "mp4", "avi", "mov", "mxf", "mkv", "webm", "png", "exr", "tif", "tiff", "jpg", "wav",
        "aif", "aiff", "flac", "mp3",
    ];
    let name = name.trim().to_lowercase();
    match name.rsplit_once('.') {
        Some((stem, ending)) if ENDINGS.contains(&ending) => stem.trim().to_owned(),
        _ => name,
    }
}

/// Close enough to a whole frame to be one.
fn snapped(frames: f64) -> f64 {
    let whole = frames.round();
    if (frames - whole).abs() < 1e-6 {
        whole
    } else {
        frames
    }
}

/// A sound that is heard under a panel, on the track of this name.
struct Heard {
    row: String,
    sound: Sound,
}

impl Board {
    /// The picture's storyboard or, while it has none, its timeline as
    /// one: a panel for each label, else one for the whole of it.
    ///
    /// # Errors
    /// As [`Self::open`], or with more labels than a board has room for.
    pub fn of_film(arena: &Arena, picture: EntityId) -> Result<Self, String> {
        let mut board = Self::open(arena, picture)?;
        if !board.panels.is_empty() {
            return Ok(board);
        }
        let source = &board.sources[board.active];
        let (length, name) = (source.length, source.name.clone());
        let first = setup::labels(arena, picture)
            .into_iter()
            .map(|label| label.frame)
            .filter(|frame| *frame < length)
            .min();
        let lead = first.unwrap_or(length);
        if lead > 0 {
            let panel = board.add(board.active, 0, lead - 1, name)?;
            board.panels[panel].duration = lead.min(MAX_FRAMES);
        }
        if first.is_some() {
            board.add_labels(arena)?;
        }
        Ok(board)
    }

    /// The name of a panel's file, without its ending.
    #[must_use]
    pub fn file_stem(&self, index: usize) -> String {
        let title = self.panels.get(index).map_or("", |panel| &panel.title);
        format!("{:03} {}", index + 1, clean(title))
    }

    /// What the names of a panel's numbered pictures begin with.
    #[must_use]
    pub fn picture_stem(&self, index: usize) -> String {
        safe(&self.file_stem(index))
    }

    /// A panel's own picture at one of its frames, without the panel it
    /// fades from.
    #[must_use]
    pub fn own_frame(&self, index: usize, local: u32) -> Option<Frame> {
        let panel = self.panels.get(index)?;
        let source = &self.sources[self.source(index)?];
        (local < panel.duration && panel.first.max(panel.last) < source.length).then(|| Frame {
            picture: self.picture,
            holder: source.holder,
            frame: panel.frame(local),
            camera: self.camera,
            blend: None,
        })
    }

    /// The rate the board's edit list runs at, and how many of its frames
    /// each frame of the board lasts. Editing programs and their timecode
    /// know few rates: a film at 12 fps goes out at 24, on twos.
    #[must_use]
    pub fn list_rate(&self) -> (Rate, u32) {
        const KNOWN: [Rate; 10] = [
            Rate::new(24_000, 1001),
            Rate::new(24, 1),
            Rate::new(25, 1),
            Rate::new(30_000, 1001),
            Rate::new(30, 1),
            Rate::new(48_000, 1001),
            Rate::new(48, 1),
            Rate::new(50, 1),
            Rate::new(60_000, 1001),
            Rate::new(60, 1),
        ];
        (1..=60)
            .filter_map(|held| {
                let fast = self.rate.numerator().checked_mul(held)?;
                Some((Rate::new(fast, self.rate.denominator()), held))
            })
            .find(|(rate, _)| KNOWN.contains(rate))
            .unwrap_or((self.rate, 1))
    }

    /// The board as an edit list called `name`, its first frame at one
    /// hour as editing programs have it.
    ///
    /// # Errors
    /// As [`Self::validate`].
    pub fn to_cut(&self, arena: &Arena, name: &str) -> Result<Sent, String> {
        let (rate, held) = self.list_rate();
        self.sent(arena, name, rate, held)
    }

    fn sent(&self, arena: &Arena, name: &str, rate: Rate, held: u32) -> Result<Sent, String> {
        self.validate()?;
        let shots = self
            .panels
            .iter()
            .map(|panel| Shot {
                id: panel.id.to_string(),
                name: panel.title.clone(),
                media: None,
                first: 0.0,
                length: panel.duration * held,
                overlap: panel.overlap * held,
                wipe: panel.transition == Transition::Wipe,
                speed: 1.0,
                notes: panel.notes.clone(),
                origin: Some(Origin {
                    timeline: panel.source.to_string(),
                    first: panel.first,
                    last: panel.last,
                    frames: panel.duration,
                }),
            })
            .collect();
        let mut recordings = Vec::new();
        let mut tracks = rows(self.heard(arena, &mut recordings));
        for sound in tracks.iter_mut().flat_map(|row| &mut row.sounds) {
            let mut times = vec![&mut sound.start, &mut sound.length, &mut sound.first];
            if let Some(Media::File { length, .. }) = &mut sound.media {
                times.push(length);
            }
            for time in times {
                *time *= f64::from(held);
            }
        }
        Ok(Sent {
            cut: Cut {
                name: name.to_owned(),
                rate,
                start: i64::from(rate.timecode_base()) * 3600,
                shots,
                tracks,
            },
            held,
            recordings,
            lost: self.unsaid(arena),
        })
    }

    /// The timelines the panels show, each once.
    fn shown(&self) -> Vec<usize> {
        let mut shown = Vec::new();
        for source in (0..self.panels.len()).filter_map(|index| self.source(index)) {
            if !shown.contains(&source) {
                shown.push(source);
            }
        }
        shown
    }

    /// What an edit list has no words for: mutes and the mixer.
    fn unsaid(&self, arena: &Arena) -> Vec<String> {
        let mut lost = Vec::new();
        let (mut mixed, mut effects) = (false, false);
        for source in self.shown() {
            let Some(sequence) = timeline(arena, self.sources[source].holder) else {
                continue;
            };
            for strip in Strip::all(sequence) {
                if !strip.heard(sequence) {
                    if let Strip::Track(track) = strip {
                        let name = sequence.tracks[track].name.as_str();
                        lost.push(tr!("cut-muted", name = name));
                    }
                    continue;
                }
                mixed |= strip.keyed(arena, sequence) != [false; 2]
                    || strip.values(arena, sequence, Time::ZERO) != [0.0; 2];
                effects |= strip.effects(sequence).on();
                if let Strip::Track(track) = strip {
                    mixed |= sequence.tracks[track].clips().iter().any(|clip| {
                        crate::anim::volume_of(clip) != 1.0 || audio::fades(clip) != [0.0; 2]
                    });
                }
            }
        }
        if effects {
            lost.push(tr!("cut-mixed-effects"));
        } else if mixed {
            lost.push(tr!("cut-mixed"));
        }
        lost
    }

    /// The sounds of every panel as they are heard, in frames of the
    /// board. `recordings` gets a file name for each one it meets.
    fn heard(&self, arena: &Arena, recordings: &mut Vec<(EntityId, String)>) -> Vec<Heard> {
        let mut out = Vec::new();
        let rate = self.rate.as_f64();
        let total = f64::from(self.frames());
        for (index, panel) in self.panels.iter().enumerate() {
            let Some(source) = self.source(index).map(|source| &self.sources[source]) else {
                continue;
            };
            let Some(sequence) = timeline(arena, source.holder) else {
                continue;
            };
            let own = source.rate.as_f64();
            let start = f64::from(self.start(index));
            let length = f64::from(panel.duration);
            // Seconds of the timeline this panel shows.
            let from = f64::from(panel.first.min(panel.last)) / own;
            let until = f64::from(panel.first.max(panel.last) + 1) / own;
            let hold = panel.first == panel.last;
            // Timeline seconds for each second of the board.
            let natural = (until - from) / (length / rate);
            let pace = if hold || (natural - 1.0).abs() < 1e-6 {
                1.0
            } else {
                natural
            };
            let back = panel.first > panel.last;
            // Where on the board the timeline seconds `a` to `b` play.
            let placed = |a: f64, b: f64| {
                if back {
                    [until - b, until - a]
                } else {
                    [a - from, b - from]
                }
                .map(|seconds| start + seconds * rate / pace)
            };
            let bounds = [
                [0.0, total],
                [
                    start + f64::from(panel.sound_in),
                    start + length + f64::from(panel.sound_out),
                ],
                placed(0.0, f64::from(source.length) / own),
            ];
            for track in crate::anim::audio_tracks(sequence) {
                if !Strip::Track(track).heard(sequence) {
                    continue;
                }
                let track = &sequence.tracks[track];
                for clip in track.clips().iter().filter(|clip| clip.enabled) {
                    let Some((name, seconds, played)) = recording(arena, clip) else {
                        continue;
                    };
                    let begins = clip.start.seconds();
                    let mut span = placed(begins, begins + played);
                    for [low, high] in bounds {
                        span = [span[0].max(low), span[1].min(high)];
                    }
                    let [low, high] = span.map(snapped);
                    // Less than a sample is nothing.
                    if (high - low) / rate * f64::from(crate::anim::MIX_RATE) < 1.0 {
                        continue;
                    }
                    // The earliest second of the timeline that is heard.
                    let earliest = if back {
                        until - (high - start) * pace / rate
                    } else {
                        from + (low - start) * pace / rate
                    };
                    let first = clip.source_in.seconds() + earliest - begins;
                    out.push(Heard {
                        row: track.name.clone(),
                        sound: Sound {
                            media: Some(Media::File {
                                path: file_of(recordings, clip.source, &name),
                                length: snapped(seconds * rate),
                            }),
                            name,
                            start: low,
                            length: snapped(high - low),
                            first: snapped((first * rate).max(0.0)),
                            speed: if back { -pace } else { pace },
                        },
                    });
                }
            }
        }
        out
    }

    /// What the board becomes with a list that was changed elsewhere.
    ///
    /// # Errors
    /// A list with none of the board's shots in it, or too many.
    pub fn revise(&self, arena: &Arena, cut: &Cut, unread: &[Unread]) -> Result<Revision, String> {
        let mut changes = Vec::new();
        let scale = self.rate.as_f64() / cut.rate.as_f64();
        let here = |frame: i64| (frame as f64 * scale).round() as i64;
        let mut lost: Vec<String> = unread
            .iter()
            .map(|unread| match unread {
                Unread::Gap { after, frames } => told(&Unread::Gap {
                    after: after.clone(),
                    frames: here(i64::from(*frames)).max(1) as u32,
                }),
                other => told(other),
            })
            .collect();
        let before = lost.len();
        let mut rounded = false;
        let names = self.names();
        let mut board = self.clone();
        board.panels.clear();
        // The old place of every new panel.
        let mut places: Vec<usize> = Vec::new();
        let mut at = 0_i64;
        let mut joined = false;
        for (index, shot) in cut.shots.iter().enumerate() {
            let (start, end) = (at, at + i64::from(shot.length));
            at = end
                - cut
                    .shots
                    .get(index + 1)
                    .map_or(0, |next| i64::from(next.overlap));
            let Some(place) = self.known(shot, &names, &places) else {
                lost.push(tr!("cut-unknown", name = shot.name.as_str()));
                joined = false;
                continue;
            };
            if board.panels.len() >= MAX_PANELS {
                return Err(tr!("board-full"));
            }
            rounded |= [
                start as f64,
                end as f64,
                f64::from(shot.overlap),
                shot.first,
            ]
            .iter()
            .any(|frame| snapped(frame * scale).fract() != 0.0);
            let duration = (here(end) - here(start)).clamp(1, i64::from(MAX_FRAMES)) as u32;
            let mut panel = self.taken(place, shot, scale, duration, &mut lost);
            if joined {
                panel.overlap = (here(start + i64::from(shot.overlap)) - here(start)) as u32;
                panel.transition = if shot.wipe {
                    Transition::Wipe
                } else {
                    Transition::Dissolve
                };
            } else {
                panel.overlap = 0;
                panel.transition = Transition::Dissolve;
                if shot.overlap > 0 {
                    lost.push(tr!("cut-fade-lost", name = panel.title.as_str()));
                }
            }
            joined = true;
            board.panels.push(panel);
            places.push(place);
        }
        if board.panels.is_empty() {
            return Err(tr!("cut-no-shots"));
        }
        if rounded && cut.rate != self.rate {
            let from = shown_rate(cut.rate);
            let to = shown_rate(self.rate);
            lost.insert(before, tr!("cut-rate", from = from, to = to));
        }
        for index in 0..board.panels.len() {
            let most = board.max_overlap(index);
            let panel = &mut board.panels[index];
            if panel.overlap > most {
                panel.overlap = most;
                lost.push(tr!(
                    "cut-fade-short",
                    name = panel.title.as_str(),
                    count = most
                ));
            }
        }
        // A shot cut in two keeps where its sound starts on the first
        // part and where it ends on the last.
        for index in 0..places.len() {
            let first = !places[..index].contains(&places[index]);
            let last = !places[index + 1..].contains(&places[index]);
            let panel = &mut board.panels[index];
            if !first {
                panel.id = EntityId::new();
                panel.sound_in = 0;
            }
            if !last {
                panel.sound_out = 0;
            }
            // A shorter panel may leave no room between its sound cuts.
            let room = i64::from(panel.duration) + i64::from(panel.sound_out);
            if i64::from(panel.sound_in) > room {
                panel.sound_in = 0;
                panel.sound_out = panel.sound_out.max(-(panel.duration as i32));
            }
        }
        self.compare(&board, &places, &mut changes);
        let moved = board.sounds_moved(arena, cut, scale);
        if moved > 0 {
            lost.push(tr!("cut-sounds", count = moved));
        }
        Ok(Revision {
            board,
            changes,
            lost,
        })
    }

    /// The names of every panel's file and its title, as they compare.
    fn names(&self) -> Vec<[String; 3]> {
        (0..self.panels.len())
            .map(|index| {
                [
                    plain(&self.file_stem(index)),
                    plain(&self.panels[index].title),
                    plain(&self.picture_stem(index)),
                ]
            })
            .collect()
    }

    /// Whether a shot of a list was made from this board.
    pub fn knows(&self) -> impl Fn(&Shot) -> bool + '_ {
        let names = self.names();
        move |shot| self.known(shot, &names, &[]).is_some()
    }

    /// The panel a shot was made from: by its id, by the name of its file
    /// or its own name. Of several with one name the first not taken yet.
    fn known(&self, shot: &Shot, names: &[[String; 3]], taken: &[usize]) -> Option<usize> {
        if let Ok(id) = shot.id.parse::<EntityId>()
            && let Some(place) = self.panels.iter().position(|panel| panel.id == id)
        {
            return Some(place);
        }
        let said: Vec<String> = [
            Some(shot.name.as_str()),
            shot.media.as_ref().map(Media::name),
        ]
        .into_iter()
        .flatten()
        .map(plain)
        .collect();
        // "003 Boat" was the third shot when the list was written.
        let bare: Vec<&str> = said
            .iter()
            .filter_map(|name| {
                let (number, name) = name.split_once(' ')?;
                (number.len() >= 3 && number.bytes().all(|byte| byte.is_ascii_digit()))
                    .then_some(name)
            })
            .collect();
        // "002_Boat_[0001-0024].png" are the pictures of the second one.
        let numbered = |stem: &str| {
            said.iter().any(|name| {
                safe(name)
                    .strip_prefix(stem)
                    .is_some_and(|rest| rest.chars().all(|c| matches!(c, '0'..='9' | '-' | '_')))
            })
        };
        let find = |wanted: &dyn Fn(usize) -> bool| {
            let mut all = (0..self.panels.len()).filter(|place| wanted(*place));
            all.clone()
                .find(|place| !taken.contains(place))
                .or_else(|| all.next())
        };
        find(&|place| said.contains(&names[place][0]))
            .or_else(|| find(&|place| numbered(&names[place][2])))
            .or_else(|| find(&|place| said.contains(&names[place][1])))
            .or_else(|| {
                find(&|place| {
                    let title = plain(&clean(&self.panels[place].title));
                    bare.iter().any(|name| *name == title)
                })
            })
    }

    /// The panel at `place` showing the frames that `shot` shows.
    fn taken(
        &self,
        place: usize,
        shot: &Shot,
        scale: f64,
        duration: u32,
        lost: &mut Vec<String>,
    ) -> Panel {
        let mut panel = self.panels[place].clone();
        // What the shot's media holds: the panel as it was then.
        let mut made = panel.clone();
        if let Some(origin) = &shot.origin
            && let Ok(key) = origin.timeline.parse::<EntityId>()
            && let Some(source) = self.sources.iter().find(|source| source.key == key)
            && origin.first.max(origin.last) < source.length
            && (1..=MAX_FRAMES).contains(&origin.frames)
        {
            made.source = key;
            made.first = origin.first;
            made.last = origin.last;
            made.duration = origin.frames;
        }
        let length = self
            .sources
            .iter()
            .find(|source| source.key == made.source)
            .map_or(1, |source| i64::from(source.length));
        let media =
            |local: u32| (shot.first * scale + f64::from(local) * shot.speed).clamp(-1e9, 1e9);
        // One timeline frame for each of its own: there may be more of
        // them than the panel showed.
        let even = made.first.abs_diff(made.last) + 1 == made.duration && made.duration > 1;
        let frame = |media: f64| -> (u32, u32) {
            // Between two frames the first of them is seen.
            let wanted = (media + 1e-3).floor() as i64;
            if even {
                let step = if made.first > made.last {
                    -wanted
                } else {
                    wanted
                };
                let at = i64::from(made.first) + step;
                let kept = at.clamp(0, length - 1);
                (kept as u32, at.abs_diff(kept) as u32)
            } else {
                let kept = wanted.clamp(0, i64::from(made.duration) - 1);
                let still = made.first == made.last;
                let missing = if still {
                    0
                } else {
                    wanted.abs_diff(kept) as u32
                };
                (made.frame(kept as u32), missing)
            }
        };
        let (first, before) = frame(media(0));
        let (last, after) = frame(media(duration - 1));
        panel.source = made.source;
        panel.first = first;
        panel.last = last;
        panel.duration = duration;
        let name = panel.title.as_str();
        if before + after > 0 {
            lost.push(tr!("cut-short", name = name, count = before + after));
        } else {
            let step = (duration as usize / 256).max(1);
            if (0..duration)
                .step_by(step)
                .any(|local| panel.frame(local) != frame(media(local)).0)
            {
                lost.push(tr!("cut-pace", name = name));
            }
        }
        // Another program names a clip after its file. A new name is one
        // that is neither.
        let said = plain(&shot.name);
        let stems = [plain(&panel.title), plain(&clean(&panel.title))];
        let numbered = said.split_once(' ').is_some_and(|(number, rest)| {
            number.bytes().all(|byte| byte.is_ascii_digit()) && stems.iter().any(|s| s == rest)
        });
        if !said.is_empty() && !stems.contains(&said) && !numbered && shot.name.len() <= 1024 {
            shot.name.trim().clone_into(&mut panel.title);
        }
        panel
    }

    /// Lines for what is different on `new`, whose panels were at
    /// `places` before.
    fn compare(&self, new: &Self, places: &[usize], changes: &mut Vec<String>) {
        let stay = in_order(places);
        let mut told: HashMap<usize, u32> = HashMap::new();
        for (index, (panel, place)) in new.panels.iter().zip(places).enumerate() {
            let old = &self.panels[*place];
            let name = old.title.as_str();
            let uses = told.entry(*place).or_default();
            *uses += 1;
            if *uses > 1 {
                changes.push(tr!("cut-again", name = name, number = index + 1));
            } else if !stay.contains(&index) {
                changes.push(tr!(
                    "cut-moved",
                    name = name,
                    to = index + 1,
                    from = place + 1
                ));
            }
            if panel.title != old.title {
                changes.push(tr!("cut-renamed", name = name, to = panel.title.as_str()));
            }
            if panel.duration != old.duration {
                changes.push(tr!(
                    "cut-length",
                    name = name,
                    to = panel.duration,
                    from = old.duration
                ));
            }
            // A shot that only got shorter or longer at its end is told.
            let runs = |panel: &Panel| {
                let end = i64::from(panel.first) + i64::from(panel.duration) - 1;
                i64::from(panel.last) == end
            };
            let trimmed = panel.duration != old.duration
                && (panel.source, panel.first) == (old.source, old.first)
                && runs(panel)
                && runs(old);
            if !trimmed
                && (panel.source, panel.first, panel.last) != (old.source, old.first, old.last)
            {
                changes.push(tr!(
                    "cut-range",
                    name = name,
                    first = panel.first + 1,
                    last = panel.last + 1
                ));
            }
            let kind = |panel: &Panel| (panel.overlap > 0).then_some(panel.transition);
            if panel.overlap != old.overlap || kind(panel) != kind(old) {
                changes.push(match kind(panel) {
                    None => tr!("cut-hard", name = name),
                    Some(Transition::Dissolve) => {
                        tr!("cut-dissolve", name = name, count = panel.overlap)
                    }
                    Some(Transition::Wipe) => tr!("cut-wipe", name = name, count = panel.overlap),
                });
            }
        }
        for (place, panel) in self.panels.iter().enumerate() {
            if !places.contains(&place) {
                changes.push(tr!("cut-removed", name = panel.title.as_str()));
            }
        }
    }

    /// How many sounds of the list are not where this board plays them,
    /// or are missing from it. A list without any sound says nothing.
    fn sounds_moved(&self, arena: &Arena, cut: &Cut, scale: f64) -> usize {
        let theirs: Vec<&Sound> = cut.tracks.iter().flat_map(|row| &row.sounds).collect();
        if theirs.is_empty() {
            return 0;
        }
        let mut ours = self.heard(arena, &mut Vec::new());
        let names = |sound: &Sound| {
            [
                plain(&sound.name),
                sound
                    .media
                    .as_ref()
                    .map_or_else(String::new, |m| plain(m.name())),
            ]
        };
        let mut moved = 0;
        for sound in theirs {
            let said = names(sound);
            let near = |ours: f64, theirs: f64| (ours - theirs * scale).abs() < 1.01;
            let found = ours.iter().position(|Heard { sound: own, .. }| {
                names(own).iter().any(|name| said.contains(name))
                    && near(own.start, sound.start)
                    && near(own.length, sound.length)
                    && near(own.first, sound.first)
            });
            match found {
                Some(found) => {
                    ours.swap_remove(found);
                }
                None => moved += 1,
            }
        }
        // One that moved is missing at its old place too.
        moved.max(ours.len())
    }
}

/// The sound a clip plays: its name, how long the recording is and how
/// much of it the clip plays, in seconds.
fn recording(arena: &Arena, clip: &Clip) -> Option<(String, f64, f64)> {
    let entity = arena.get_by_id(clip.source).ok()?;
    let pcm = entity.component(ComponentKind::PCMFloat1D)?.as_pcm()?;
    let frames = Window::new(clip, pcm).frames();
    let played = frames as f64 / f64::from(pcm.sample_rate());
    // A clip that ends before its recording ends where its time does.
    let played = played.min(clip.duration.seconds());
    (frames > 0).then(|| (entity.name().to_owned(), pcm.duration_seconds(), played))
}

/// The file name of a recording, the same each time it is met.
fn file_of(recordings: &mut Vec<(EntityId, String)>, id: EntityId, name: &str) -> String {
    if let Some((_, file)) = recordings.iter().find(|(known, _)| *known == id) {
        return file.clone();
    }
    let stem = clean(name.strip_suffix(".wav").unwrap_or(name));
    let taken = |file: &str| {
        recordings
            .iter()
            .any(|(_, known)| known.eq_ignore_ascii_case(file))
    };
    let mut file = format!("{stem}.wav");
    let mut number = 2;
    while taken(&file) {
        file = format!("{stem} {number}.wav");
        number += 1;
    }
    recordings.push((id, file.clone()));
    file
}

/// Sounds by track, no two of a track at once: what overlaps goes to a
/// second track of the same name.
fn rows(mut heard: Vec<Heard>) -> Vec<SoundTrack> {
    let mut names: Vec<String> = Vec::new();
    for sound in &heard {
        if !names.contains(&sound.row) {
            names.push(sound.row.clone());
        }
    }
    heard.sort_by(|a, b| a.sound.start.total_cmp(&b.sound.start));
    let mut out = Vec::new();
    for name in names {
        let mut lanes: Vec<Vec<Sound>> = Vec::new();
        for Heard { row, sound } in &heard {
            if *row != name {
                continue;
            }
            let free = lanes.iter_mut().find(|lane| {
                lane.last()
                    .is_none_or(|last| last.start + last.length <= sound.start + 1e-6)
            });
            match free {
                Some(lane) => lane.push(sound.clone()),
                None => lanes.push(vec![sound.clone()]),
            }
        }
        for (index, sounds) in lanes.into_iter().enumerate() {
            let name = if index == 0 {
                name.clone()
            } else {
                format!("{name} {}", index + 1)
            };
            out.push(SoundTrack { name, sounds });
        }
    }
    out
}

/// The places of the longest run of `places` that is still in order:
/// the shots that did not move. Of two as long, the one with more shots
/// at their old place.
fn in_order(places: &[usize]) -> Vec<usize> {
    let mut best: Vec<([usize; 2], Option<usize>)> = Vec::with_capacity(places.len());
    for (index, place) in places.iter().enumerate() {
        let before = (0..index)
            .filter(|earlier| places[*earlier] < *place)
            .max_by_key(|earlier| (best[*earlier].0, usize::MAX - *earlier));
        let [run, same] = before.map_or([0, 0], |before| best[before].0);
        best.push(([run + 1, same + usize::from(index == *place)], before));
    }
    let mut at = (0..best.len()).max_by_key(|index| (best[*index].0, usize::MAX - *index));
    let mut out = Vec::new();
    while let Some(index) = at {
        out.push(index);
        at = best[index].1;
    }
    out
}

/// A rate as people write it: 24, 23.976.
#[must_use]
pub fn shown_rate(rate: sue_core::Rate) -> String {
    let text = format!("{:.3}", rate.as_f64());
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// What a list has that a board cannot take over, in words.
#[must_use]
pub fn told(unread: &Unread) -> String {
    match unread {
        Unread::Gap { after, frames } if after.is_empty() => {
            tr!("cut-gap-start", count = *frames)
        }
        Unread::Gap { after, frames } => {
            tr!("cut-gap", name = after.as_str(), count = *frames)
        }
        Unread::Off(name) => tr!("cut-off", name = name.as_str()),
        Unread::Nested(name) => tr!("cut-nested", name = name.as_str()),
        Unread::Over(name) => tr!("cut-over", name = name.as_str()),
        Unread::Effect { clip, effect } => {
            tr!("cut-effect", name = clip.as_str(), effect = effect.as_str())
        }
        Unread::Fade(name) if name.is_empty() => tr!("cut-fade-black"),
        Unread::Fade(name) => tr!("cut-fade-lost", name = name.as_str()),
        Unread::Kind { clip, kind } => {
            tr!("cut-kind", name = clip.as_str(), kind = kind.as_str())
        }
        Unread::SoundFades(count) => tr!("cut-sound-fades", count = *count),
        Unread::Markers(count) => tr!("cut-markers", count = *count),
        Unread::Edit(name) => tr!("cut-second", name = name.as_str()),
        Unread::Track(name) => tr!("cut-track", name = name.as_str()),
    }
}
