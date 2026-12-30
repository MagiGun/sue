//! CMX3600 edit decision lists. The format counts whole frames, holds one
//! picture track and four sound tracks and says neither where a file is
//! nor how fast the edit runs. Names, files and panel ids go in the
//! comment lines editing programs read and write.

use std::collections::HashMap;

use sue_core::{Rate, Timecode};

use super::{
    Cut, CutError, Fade, MAX_CLIPS, MAX_CUT_BYTES, Media, Piece, Shot, Sound, SoundTrack, Unread,
    line, shots,
};

/// The sound tracks an edit decision list holds.
pub const EDL_SOUNDS: usize = 4;

/// A file as an edit decision list names it. Pictures are named as one
/// clip with their numbers in brackets.
fn file(media: &Media) -> String {
    match media {
        Media::File { path, .. } => line(path),
        Media::Pictures {
            folder,
            prefix,
            digits,
            suffix,
            count,
        } => {
            let digits = usize::from(*digits);
            line(&format!(
                "{}/{prefix}[{:0digits$}-{count:0digits$}]{suffix}",
                folder.trim_end_matches(['/', '\\']),
                1
            ))
        }
    }
}

/// The name an editing program finds the clip by: its file's, else its
/// own.
fn name(own: &str, media: Option<&Media>) -> String {
    line(media.map_or(own, Media::name))
}

/// One event of the list, with the lines below it.
struct Event {
    start: i64,
    /// Two for a fade: the clip it leaves and the one it goes to.
    rows: Vec<String>,
    notes: String,
}

struct Writer {
    rate: Rate,
    start: i64,
}

impl Writer {
    fn clock(&self, frame: i64) -> String {
        Timecode::from_frame(frame, self.rate, false).to_string()
    }

    /// The part after the event number.
    fn row(&self, reel: &str, on: &str, how: &str, source: [i64; 2], place: [i64; 2]) -> String {
        format!(
            "{reel:<8} {on:<5} {how:<8} {} {} {} {}\n",
            self.clock(source[0]),
            self.clock(source[1]),
            self.clock(self.start + place[0]),
            self.clock(self.start + place[1]),
        )
    }

    /// How fast a clip runs, where it is not as it was made.
    fn motion(&self, reel: &str, speed: f64, first: i64) -> String {
        if speed == 1.0 {
            return String::new();
        }
        let fps = (speed * f64::from(self.rate.timecode_base())).abs();
        let back = if speed < 0.0 { "-" } else { "" };
        let fps = format!("{back}{fps:05.1}");
        format!("M2   {reel:<8} {fps:<7} {:>19}\n", self.clock(first))
    }
}

/// The sounds by the track each goes on: as they are while there are
/// enough tracks, else each on the first one that is free.
fn placed<'a>(tracks: &'a [SoundTrack], unread: &mut Vec<Unread>) -> Vec<(usize, &'a Sound)> {
    let all = tracks.iter().enumerate();
    let mut all: Vec<(usize, &Sound)> = all
        .flat_map(|(track, row)| row.sounds.iter().map(move |sound| (track, sound)))
        .collect();
    if tracks.len() <= EDL_SOUNDS {
        return all;
    }
    all.sort_by(|a, b| a.1.start.total_cmp(&b.1.start));
    let mut free = [f64::NEG_INFINITY; EDL_SOUNDS];
    all.retain_mut(|(track, sound)| {
        let start = sound.start.round();
        let Some(lane) = free.iter().position(|end| *end <= start) else {
            unread.push(Unread::Track(sound.name.clone()));
            return false;
        };
        free[lane] = (sound.start + sound.length).round().max(start + 1.0);
        *track = lane;
        true
    });
    all
}

/// The list as an `.edl` file, and the sounds it has no track for.
///
/// # Errors
/// [`CutError::Rate`] above 60 frames a second, where timecode ends.
pub fn write_edl(cut: &Cut) -> Result<(String, Vec<Unread>), CutError> {
    if cut.rate.timecode_base() > 60 {
        return Err(CutError::Rate);
    }
    let writer = Writer {
        rate: cut.rate,
        start: cut.start,
    };
    let mut events = Vec::new();
    let mut at = 0_i64;
    // The reel and the media frame at the end of the shot before.
    let mut before: Option<(String, i64, String)> = None;
    for (i, shot) in cut.shots.iter().enumerate() {
        let reel = format!("S{:03}", i + 1);
        let shared = cut.shots.get(i + 1).map_or(0, |next| next.overlap);
        // The shot after takes the frames they share.
        let own = i64::from(shot.length.saturating_sub(shared));
        let first = shot.first.round() as i64;
        let spent = |frames: i64| (frames as f64 * shot.speed.abs()).round() as i64;
        let source = if shot.speed == 1.0 { own } else { spent(own) };
        let name = name(&shot.name, shot.media.as_ref());
        let mut rows = Vec::new();
        let from = before.as_ref().filter(|_| shot.overlap > 0);
        if let Some((reel, last, _)) = from {
            rows.push(writer.row(reel, "V", "C", [*last; 2], [at; 2]));
        }
        let how = match (shot.overlap, shot.wipe) {
            (0, _) => "C".to_owned(),
            (frames, false) => format!("D    {frames:03}"),
            (frames, true) => format!("W001 {frames:03}"),
        };
        rows.push(writer.row(&reel, "V", &how, [first, first + source], [at, at + own]));
        let mut text = writer.motion(&reel, shot.speed, first);
        if let Some((_, _, from)) = from {
            text += &format!("* FROM CLIP NAME: {from}\n");
        }
        let side = if from.is_some() { "TO" } else { "FROM" };
        text += &format!("* {side} CLIP NAME: {name}\n");
        if let Some(media) = &shot.media {
            text += &format!("* {side} FILE: {}\n", file(media));
        }
        if !shot.id.is_empty() {
            text += &format!("* SUE SHOT: {}\n", line(&shot.id));
        }
        if !shot.notes.trim().is_empty() {
            text += &format!("* COMMENT: {}\n", line(&shot.notes));
        }
        events.push(Event {
            start: at,
            rows,
            notes: text,
        });
        before = Some((reel, first + source, name));
        at += own;
    }
    let mut reels: HashMap<String, usize> = HashMap::new();
    let mut unread = Vec::new();
    for (track, sound) in placed(&cut.tracks, &mut unread) {
        let on = ["A", "A2", "A3", "A4"][track];
        let name = name(&sound.name, sound.media.as_ref());
        let count = reels.len() + 1;
        let number = *reels.entry(name.clone()).or_insert(count);
        let reel = format!("A{number:03}");
        let start = sound.start.round() as i64;
        let end = ((sound.start + sound.length).round() as i64).max(start + 1);
        let first = sound.first.round() as i64;
        let source = if sound.speed == 1.0 {
            end - start
        } else {
            (sound.length * sound.speed.abs()).round() as i64
        };
        let row = writer.row(&reel, on, "C", [first, first + source], [start, end]);
        let mut text = writer.motion(&reel, sound.speed, first);
        text += &format!("* FROM CLIP NAME: {name}\n");
        if let Some(media) = &sound.media {
            text += &format!("* FROM FILE: {}\n", file(media));
        }
        events.push(Event {
            start,
            rows: vec![row],
            notes: text,
        });
    }
    // In the order they play, a picture before the sounds under it.
    events.sort_by_key(|event| event.start);
    let mut out = format!("TITLE: {}\nFCM: NON-DROP FRAME\n", line(&cut.name));
    for (i, event) in events.iter().enumerate() {
        out.push('\n');
        for row in &event.rows {
            out += &format!("{:03}  {row}", i + 1);
        }
        out += &event.notes;
    }
    Ok((out, unread))
}

/// `V`, `A2`, `AA/V` and so on: the picture track (from 0) and the sound
/// tracks an event is on.
fn channels(code: &str) -> Option<(Option<usize>, Vec<usize>)> {
    let code = code.to_ascii_uppercase();
    match code.as_str() {
        "B" => return Some((Some(0), vec![0])),
        "NONE" => return Some((None, Vec::new())),
        _ => {}
    }
    let mut picture = None;
    let mut sounds = Vec::new();
    let mut rest = code.as_str();
    while let Some(kind) = rest.chars().next() {
        rest = &rest[kind.len_utf8()..];
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let number = rest[..digits].parse::<usize>().ok();
        rest = &rest[digits..];
        if number.is_some_and(|n| n == 0 || n > 64) {
            return None;
        }
        match kind {
            'V' => picture = Some(number.unwrap_or(1) - 1),
            // AA is the first two tracks.
            'A' => sounds.push(number.map_or(sounds.len(), |n| n - 1)),
            '/' | '+' => {}
            _ => return None,
        }
    }
    (picture.is_some() || !sounds.is_empty()).then_some((picture, sounds))
}

/// One line of an event.
struct Row<'a> {
    number: &'a str,
    reel: String,
    /// The channels it is on.
    on: &'a str,
    how: String,
    /// How long the transition takes.
    frames: f64,
    source: [f64; 2],
    place: [f64; 2],
}

fn row(text: &str, rate: Rate, drop: bool) -> Result<Option<Row<'_>>, CutError> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let Some(number) = words
        .first()
        .filter(|word| word.starts_with(|c: char| c.is_ascii_digit()))
    else {
        return Ok(None);
    };
    let Some(split) = words.len().checked_sub(4).filter(|n| *n >= 4) else {
        return Ok(None);
    };
    let mut times = [0.0; 4];
    for (time, word) in times.iter_mut().zip(&words[split..]) {
        let Ok(mut code) = word.parse::<Timecode>() else {
            return Ok(None);
        };
        if code.minutes > 59 || code.seconds > 59 || code.frames >= rate.timecode_base() {
            return Err(CutError::Rate);
        }
        code.drop_frame |= drop;
        *time = code.to_frame(rate) as f64;
    }
    // The transition's length stands between its kind and the times.
    let (kind, frames) = match words[split - 1].parse::<f64>() {
        Ok(frames) if split >= 5 => (split - 2, frames),
        _ => (split - 1, 0.0),
    };
    let [a, b, c, d] = times;
    if kind < 2 || !(0.0..=100_000.0).contains(&frames) || d < c {
        return Err(CutError::Damaged);
    }
    Ok(Some(Row {
        number,
        // Some programs write reels with spaces.
        reel: words[1..kind - 1].join(" "),
        on: words[kind - 1],
        how: words[kind].to_ascii_uppercase(),
        frames,
        source: [a, b],
        place: [c, d],
    }))
}

impl Row<'_> {
    fn fades(&self) -> bool {
        self.frames > 0.0 && matches!(self.how.as_bytes().first(), Some(b'D' | b'W'))
    }
}

/// Where a clip went: a picture track or a sound track, and which.
type At = (bool, usize, usize);

#[derive(Default)]
struct Reader {
    pictures: Vec<Vec<Piece>>,
    sounds: Vec<Vec<Piece>>,
    serial: u32,
    /// The clips of the event being read, and those of its first line
    /// when it has two (the one faded from and the one faded to).
    now: Vec<At>,
    from: Vec<At>,
    /// It is a fade.
    fading: bool,
    unread: Vec<Unread>,
    fades: u32,
    markers: u32,
}

impl Reader {
    fn piece(&mut self, at: At) -> &mut Piece {
        let (sound, row, index) = at;
        let rows = if sound {
            &mut self.sounds
        } else {
            &mut self.pictures
        };
        &mut rows[row][index]
    }

    fn add(&mut self, row: &Row<'_>, sound: bool, track: usize) {
        let rows = if sound {
            &mut self.sounds
        } else {
            &mut self.pictures
        };
        if rows.len() <= track {
            rows.resize_with(track + 1, Vec::new);
        }
        self.serial += 1;
        if matches!(row.reel.as_str(), "BL" | "BLACK" | "BLK") {
            if row.fades() && !sound {
                self.unread.push(Unread::Fade(String::new()));
            }
            return;
        }
        if row.place[1] <= row.place[0] {
            return;
        }
        let mut piece = Piece {
            serial: self.serial,
            reel: row.reel.clone(),
            start: row.place[0],
            end: row.place[1],
            shot: Shot {
                name: row.reel.clone(),
                first: row.source[0],
                speed: 1.0,
                ..Shot::default()
            },
            fade: None,
        };
        if row.fades() && sound {
            self.fades += 1;
        } else if row.fades() {
            piece.fade = Some(Fade {
                from: rows[track].last().map_or(0, |last| last.serial),
                before: 0.0,
                after: row.frames,
                wipe: row.how.starts_with('W'),
            });
        }
        rows[track].push(piece);
        self.now.push((sound, track, rows[track].len() - 1));
    }

    fn event(&mut self, row: &Row<'_>, again: bool) -> Result<(), CutError> {
        if self.serial as usize >= MAX_CLIPS {
            return Err(CutError::TooLarge);
        }
        let before = std::mem::take(&mut self.now);
        self.from.clear();
        self.fading = row.fades();
        match again {
            true if self.fading => self.from = before,
            // The picture and the sound of one event, a line each.
            true => self.now = before,
            false => {}
        }
        if row.how.starts_with('K') {
            self.unread.push(Unread::Effect {
                clip: row.reel.clone(),
                effect: "Key".to_owned(),
            });
        }
        let Some((picture, sounds)) = channels(row.on) else {
            self.unread.push(Unread::Track(row.on.to_owned()));
            return Ok(());
        };
        if let Some(track) = picture {
            self.add(row, false, track);
        }
        for track in sounds {
            self.add(row, true, track);
        }
        Ok(())
    }

    /// `* KEY: text` and the lines without a star.
    fn note(&mut self, text: &str, rate: Rate) {
        if let Some(rest) = text.strip_prefix("M2") {
            let words: Vec<&str> = rest.split_whitespace().collect();
            let Some(fps) = words
                .iter()
                .rev()
                .nth(1)
                .and_then(|n| n.parse::<f64>().ok())
            else {
                return;
            };
            let speed = fps / f64::from(rate.timecode_base());
            if !speed.is_finite() || speed.abs() > 1000.0 {
                return;
            }
            let reel = words[..words.len() - 2].join(" ");
            let now = self.now.clone();
            for at in now {
                let piece = self.piece(at);
                if piece.reel == reel || reel.is_empty() {
                    piece.shot.speed = speed;
                }
            }
            return;
        }
        let star = text.trim_start_matches(['*', ' ']);
        let upper = star.to_ascii_uppercase();
        let body = |key: &str| {
            upper.starts_with(key).then(|| {
                star[key.len()..]
                    .trim_start_matches([':', ' '])
                    .trim()
                    .to_owned()
            })
        };
        let now = self.now.clone();
        let from = if self.fading {
            self.from.clone()
        } else {
            now.clone()
        };
        if let Some(name) = body("FROM CLIP NAME") {
            self.each(&from, |shot| shot.name.clone_from(&name));
        } else if let Some(name) = body("TO CLIP NAME") {
            self.each(&now, |shot| shot.name.clone_from(&name));
        } else if let Some(path) = body("FROM FILE").or_else(|| body("FROM CLIP:")) {
            self.each(&from, |shot| {
                shot.media = Some(Media::File {
                    path: path.clone(),
                    length: 0.0,
                })
            });
        } else if let Some(path) = body("TO FILE").or_else(|| body("SOURCE FILE")) {
            self.each(&now, |shot| {
                shot.media = Some(Media::File {
                    path: path.clone(),
                    length: 0.0,
                })
            });
        } else if let Some(id) = body("SUE SHOT") {
            self.each(&now, |shot| shot.id.clone_from(&id));
        } else if let Some(notes) = body("COMMENT") {
            self.each(&now, |shot| shot.notes.clone_from(&notes));
        } else if body("FREEZE FRAME").is_some() {
            self.each(&now, |shot| shot.speed = 0.0);
        } else if body("LOC").is_some() {
            self.markers += 1;
        } else if let Some(effect) = body("EFFECT NAME") {
            // A plain dissolve says so here as well.
            if !effect.to_ascii_uppercase().contains("DISSOLVE") {
                let clip = now
                    .first()
                    .map_or_else(String::new, |at| self.piece(*at).shot.name.clone());
                self.unread.push(Unread::Effect { clip, effect });
            }
        }
    }

    fn each(&mut self, all: &[At], change: impl Fn(&mut Shot)) {
        for at in all {
            change(&mut self.piece(*at).shot);
        }
    }
}

/// Reads an `.edl` file. The list does not say its frame rate: `rate` is
/// the one it was made for. `known` says which shots are the caller's own:
/// another one above them on a second track does not hide them.
///
/// # Errors
/// A file that is too large, damaged, not an edit decision list, empty or
/// with timecode that `rate` does not have.
pub fn read_edl(
    bytes: &[u8],
    rate: Rate,
    known: &dyn Fn(&Shot) -> bool,
) -> Result<(Cut, Vec<Unread>), CutError> {
    if bytes.len() > MAX_CUT_BYTES {
        return Err(CutError::TooLarge);
    }
    if bytes.contains(&0) {
        return Err(CutError::NotAList);
    }
    let text = String::from_utf8_lossy(bytes);
    let mut reader = Reader::default();
    let mut name = String::new();
    let mut drop = false;
    let mut number = String::new();
    for text in text.trim_start_matches('\u{feff}').lines() {
        let text = text.trim();
        let upper = text.to_ascii_uppercase();
        if upper.starts_with("TITLE:") {
            name = text[6..].trim().to_owned();
        } else if upper.starts_with("FCM:") {
            drop = !upper.contains("NON");
        } else if let Some(row) = row(text, rate, drop)? {
            let again = row.number == number;
            row.number.clone_into(&mut number);
            reader.event(&row, again)?;
        } else if !text.is_empty() {
            reader.note(text, rate);
        }
    }
    if reader.serial == 0 {
        return Err(CutError::NotAList);
    }
    // The clock starts with the first event.
    let start = reader
        .pictures
        .iter()
        .chain(&reader.sounds)
        .flatten()
        .map(|piece| piece.start)
        .fold(f64::INFINITY, f64::min);
    for piece in reader
        .pictures
        .iter_mut()
        .chain(&mut reader.sounds)
        .flatten()
    {
        piece.start -= start;
        piece.end -= start;
    }
    let mut unread = reader.unread;
    let shots = shots(reader.pictures, known, &mut unread);
    if shots.is_empty() {
        return Err(CutError::Empty);
    }
    if reader.fades > 0 {
        unread.push(Unread::SoundFades(reader.fades));
    }
    if reader.markers > 0 {
        unread.push(Unread::Markers(reader.markers));
    }
    let tracks = reader
        .sounds
        .into_iter()
        .enumerate()
        .filter(|(_, sounds)| !sounds.is_empty())
        .map(|(i, sounds)| SoundTrack {
            name: format!("A{}", i + 1),
            sounds: sounds.into_iter().map(Piece::sound).collect(),
        })
        .collect();
    let cut = Cut {
        name,
        rate,
        start: start as i64,
        shots,
        tracks,
    };
    Ok((cut, unread))
}
