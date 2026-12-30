//! OpenTimelineIO, the JSON of its published schema. Sue writes the
//! schema versions of OpenTimelineIO 0.15 and later and reads those of
//! every release since the first. The panel ids and the timeline part a
//! shot was made from travel in `metadata.sue`.

use serde_json::{Map, Value, json};
use sue_core::Rate;

use super::{
    Cut, CutError, Fade, MAX_CLIPS, MAX_CUT_BYTES, MAX_LENGTH, Media, Origin, Piece, Shot,
    SoundTrack, Unread, exact_rate, shots,
};

fn time(value: f64, rate: f64) -> Value {
    json!({"OTIO_SCHEMA": "RationalTime.1", "rate": rate, "value": value})
}

fn range(start: f64, length: f64, rate: f64) -> Value {
    json!({
        "OTIO_SCHEMA": "TimeRange.1",
        "start_time": time(start, rate),
        "duration": time(length, rate),
    })
}

/// What a URL may hold as it is. A colon is for the drive letter.
fn plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.~/:".contains(&byte)
}

/// A path as a URL: absolute ones as `file:`, others relative to the list.
fn url(path: &str) -> String {
    let path = path.replace('\\', "/");
    let mut out = String::with_capacity(path.len() + 8);
    if path.as_bytes().get(1) == Some(&b':') {
        out.push_str("file:///");
    } else if path.starts_with("//") {
        out.push_str("file:");
    } else if path.starts_with('/') {
        out.push_str("file://");
    }
    for byte in path.bytes() {
        if plain(byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The path of a URL, or the text as it is where it is none.
fn path(url: &str) -> String {
    let rest = url.strip_prefix("file:").map_or(url, |rest| {
        let rest = rest.strip_prefix("//localhost").unwrap_or(rest);
        match rest.strip_prefix("//") {
            Some(local) if local.starts_with('/') => local,
            _ => rest,
        }
    });
    let raw = rest.as_bytes();
    let mut bytes = Vec::with_capacity(raw.len());
    let mut at = 0;
    while at < raw.len() {
        let hex = raw
            .get(at + 1..at + 3)
            .filter(|_| raw[at] == b'%')
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        bytes.push(hex.unwrap_or(raw[at]));
        at += if hex.is_some() { 3 } else { 1 };
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // /N:/folder
    match text.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => text[1..].to_owned(),
        _ => text,
    }
}

fn media(media: Option<&Media>, rate: f64) -> Value {
    match media {
        None => json!({"OTIO_SCHEMA": "MissingReference.1", "metadata": {}, "name": ""}),
        Some(file @ Media::File { path, length }) => json!({
            "OTIO_SCHEMA": "ExternalReference.1",
            "metadata": {},
            "name": file.name(),
            "available_range": range(0.0, *length, rate),
            "target_url": url(path),
        }),
        Some(
            pictures @ Media::Pictures {
                folder,
                prefix,
                digits,
                suffix,
                count,
            },
        ) => json!({
            "OTIO_SCHEMA": "ImageSequenceReference.1",
            "metadata": {},
            "name": pictures.name(),
            "available_range": range(0.0, f64::from(*count), rate),
            "target_url_base": format!("{}/", url(folder).trim_end_matches('/')),
            "name_prefix": prefix,
            "name_suffix": suffix,
            "start_frame": 1,
            "frame_step": 1,
            "rate": rate,
            "frame_zero_padding": digits,
            "missing_frame_policy": "error",
        }),
    }
}

/// How the clip runs, when it is not as it was made.
fn speed(speed: f64) -> Value {
    if speed == 1.0 {
        return json!([]);
    }
    let (schema, name) = if speed == 0.0 {
        ("FreezeFrame.1", "FreezeFrame")
    } else {
        ("LinearTimeWarp.1", "LinearTimeWarp")
    };
    json!([{
        "OTIO_SCHEMA": schema,
        "metadata": {},
        "name": "",
        "effect_name": name,
        "time_scalar": speed,
    }])
}

fn track(name: &str, kind: &str, children: Vec<Value>) -> Value {
    json!({
        "OTIO_SCHEMA": "Track.1",
        "metadata": {},
        "name": name,
        "source_range": null,
        "effects": [],
        "markers": [],
        "enabled": true,
        "kind": kind,
        "children": children,
    })
}

fn clip(name: &str, seen: Value, file: Value, effects: Value) -> Map<String, Value> {
    let Value::Object(clip) = json!({
        "OTIO_SCHEMA": "Clip.2",
        "metadata": {},
        "name": name,
        "source_range": seen,
        "effects": effects,
        "markers": [],
        "enabled": true,
        "media_references": {"DEFAULT_MEDIA": file},
        "active_media_reference_key": "DEFAULT_MEDIA",
    }) else {
        unreachable!("an object");
    };
    clip
}

/// The frames two shots share before the cut between them, and past it.
fn split(overlap: u32) -> [f64; 2] {
    let before = overlap / 2;
    [f64::from(before), f64::from(overlap - before)]
}

/// The list as an `.otio` file.
#[must_use]
pub fn write_otio(cut: &Cut) -> String {
    let rate = cut.rate.as_f64();
    let mut pictures = Vec::new();
    for (i, shot) in cut.shots.iter().enumerate() {
        let next = cut.shots.get(i + 1).map_or(0, |next| next.overlap);
        let ([lead, _], [_, tail]) = (split(shot.overlap), split(next));
        if shot.overlap > 0 {
            let [before, after] = split(shot.overlap);
            pictures.push(json!({
                "OTIO_SCHEMA": "Transition.1",
                "metadata": {},
                "name": "",
                "in_offset": time(before, rate),
                "out_offset": time(after, rate),
                "transition_type": if shot.wipe { "SMPTE_Wipe" } else { "SMPTE_Dissolve" },
            }));
        }
        let start = shot.first + lead * shot.speed;
        let seen = range(start, f64::from(shot.length) - lead - tail, rate);
        let mut clip = clip(
            &shot.name,
            seen.clone(),
            media(shot.media.as_ref(), rate),
            speed(shot.speed),
        );
        let mut sue = Map::new();
        if !shot.id.is_empty() {
            sue.insert("shot".into(), json!(shot.id));
        }
        if let Some(origin) = &shot.origin {
            sue.insert("timeline".into(), json!(origin.timeline));
            sue.insert("first".into(), json!(origin.first));
            sue.insert("last".into(), json!(origin.last));
            sue.insert("frames".into(), json!(origin.frames));
        }
        if !sue.is_empty() {
            clip.insert("metadata".into(), json!({"sue": sue}));
        }
        if !shot.notes.trim().is_empty() {
            clip.insert(
                "markers".into(),
                json!([{
                    "OTIO_SCHEMA": "Marker.2",
                    "metadata": {"sue": {"notes": true}},
                    "name": "Notes",
                    "color": "GREEN",
                    "marked_range": seen,
                    "comment": shot.notes,
                }]),
            );
        }
        pictures.push(Value::Object(clip));
    }
    let mut tracks = vec![track("Shots", "Video", pictures)];
    for row in &cut.tracks {
        let mut at = 0.0;
        let mut children = Vec::new();
        for sound in &row.sounds {
            if sound.start > at {
                children.push(json!({
                    "OTIO_SCHEMA": "Gap.1",
                    "metadata": {},
                    "name": "",
                    "source_range": range(0.0, sound.start - at, rate),
                    "effects": [],
                    "markers": [],
                    "enabled": true,
                }));
            }
            at = sound.start + sound.length;
            children.push(Value::Object(clip(
                &sound.name,
                range(sound.first, sound.length, rate),
                media(sound.media.as_ref(), rate),
                speed(sound.speed),
            )));
        }
        tracks.push(track(&row.name, "Audio", children));
    }
    let list = json!({
        "OTIO_SCHEMA": "Timeline.1",
        "metadata": {"sue": {"rate": [cut.rate.numerator(), cut.rate.denominator()]}},
        "name": cut.name,
        "global_start_time": time(cut.start as f64, rate),
        "tracks": {
            "OTIO_SCHEMA": "Stack.1",
            "metadata": {},
            "name": "tracks",
            "source_range": null,
            "effects": [],
            "markers": [],
            "enabled": true,
            "children": tracks,
        },
    });
    let mut text = serde_json::to_string_pretty(&list).unwrap_or_default();
    text.push('\n');
    text
}

/// The schema's name, without its version.
fn schema(node: &Value) -> &str {
    node["OTIO_SCHEMA"]
        .as_str()
        .and_then(|name| name.split('.').next())
        .unwrap_or_default()
}

fn text(node: &Value, key: &str) -> String {
    node[key].as_str().unwrap_or_default().to_owned()
}

fn list(node: &Value) -> &[Value] {
    node.as_array().map_or(&[], Vec::as_slice)
}

/// Whether the clip or track is switched on (nothing said is on).
fn on(node: &Value) -> bool {
    node["enabled"].as_bool().unwrap_or(true)
}

/// A `RationalTime` as frames of the edit.
fn frames(node: &Value, rate: f64) -> Result<f64, CutError> {
    if node.is_null() {
        return Ok(0.0);
    }
    let (Some(value), Some(own)) = (node["value"].as_f64(), node["rate"].as_f64()) else {
        return Err(CutError::Damaged);
    };
    // 23.98 and 24000/1001 are one rate and must count the same frames.
    let frames = if own == rate || exact_rate(own) == exact_rate(rate) {
        value
    } else {
        value / own * rate
    };
    if own > 0.0 && frames.is_finite() && frames.abs() <= 1e9 {
        Ok(frames)
    } else {
        Err(CutError::Damaged)
    }
}

struct Reader {
    rate: f64,
    serial: u32,
    markers: u32,
    fades: u32,
    unread: Vec<Unread>,
}

impl Reader {
    fn span(&self, node: &Value) -> Result<[f64; 2], CutError> {
        let start = frames(&node["start_time"], self.rate)?;
        let length = frames(&node["duration"], self.rate)?;
        if (0.0..=MAX_LENGTH).contains(&length) {
            Ok([start, length])
        } else {
            Err(CutError::Damaged)
        }
    }

    /// How long a gap or a nested edit takes. Deep nests end at the JSON
    /// reader's own limit.
    fn length(&self, node: &Value) -> Result<f64, CutError> {
        if !node["source_range"].is_null() {
            return Ok(self.span(&node["source_range"])?[1]);
        }
        let parts = list(&node["children"])
            .iter()
            .filter(|child| schema(child) != "Transition")
            .map(|child| self.length(child))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(match schema(node) {
            "Track" | "Sequence" => parts.iter().sum(),
            "Timeline" => self.length(&node["tracks"])?,
            "Clip" => self.media(node)?.1.map_or(0.0, |[_, length]| length),
            _ => parts.into_iter().fold(0.0, f64::max),
        })
    }

    /// The clip's file and the part of it there is.
    fn media(&self, clip: &Value) -> Result<(Option<Media>, Option<[f64; 2]>), CutError> {
        let key = clip["active_media_reference_key"]
            .as_str()
            .unwrap_or("DEFAULT_MEDIA");
        let node = match &clip["media_references"][key] {
            Value::Null => &clip["media_reference"],
            node => node,
        };
        let there = match &node["available_range"] {
            Value::Null => None,
            range => Some(self.span(range)?),
        };
        let length = there.map_or(0.0, |[_, length]| length);
        let media = match schema(node) {
            "ImageSequenceReference" => Some(Media::Pictures {
                folder: path(node["target_url_base"].as_str().unwrap_or_default())
                    .trim_end_matches('/')
                    .to_owned(),
                prefix: text(node, "name_prefix"),
                digits: node["frame_zero_padding"].as_u64().unwrap_or(0).min(20) as u8,
                suffix: text(node, "name_suffix"),
                count: length as u32,
            }),
            _ => node["target_url"].as_str().map(|url| Media::File {
                path: path(url),
                length,
            }),
        };
        Ok((media, there))
    }

    fn mark(&mut self, node: &Value) {
        let own = |marker: &&Value| {
            !marker["metadata"]["sue"]["notes"]
                .as_bool()
                .unwrap_or(false)
        };
        self.markers += list(&node["markers"]).iter().filter(own).count() as u32;
    }

    fn effects(&mut self, node: &Value, name: &str) -> f64 {
        let mut speed = 1.0;
        for effect in list(&node["effects"]) {
            match (schema(effect), effect["time_scalar"].as_f64()) {
                ("FreezeFrame", _) => speed = 0.0,
                ("LinearTimeWarp", Some(scalar)) if scalar.abs() <= 1000.0 => speed *= scalar,
                (kind, _) => self.unread.push(Unread::Effect {
                    clip: name.to_owned(),
                    effect: ["effect_name", "name"]
                        .into_iter()
                        .find_map(|key| effect[key].as_str().filter(|name| !name.is_empty()))
                        .unwrap_or(kind)
                        .to_owned(),
                }),
            }
        }
        speed
    }

    fn clip(&mut self, node: &Value) -> Result<(Shot, f64), CutError> {
        let (media, there) = self.media(node)?;
        let mut name = text(node, "name");
        if name.trim().is_empty()
            && let Some(media) = &media
        {
            name = media.name().to_owned();
        }
        // Without a range of its own the whole file plays.
        let [start, length] = match &node["source_range"] {
            Value::Null => there.unwrap_or_default(),
            range => self.span(range)?,
        };
        let sue = &node["metadata"]["sue"];
        let number = |key: &str| sue[key].as_u64().and_then(|n| u32::try_from(n).ok());
        let origin = (|| {
            Some(Origin {
                timeline: sue["timeline"].as_str()?.to_owned(),
                first: number("first")?,
                last: number("last")?,
                frames: number("frames")?,
            })
        })();
        let notes = list(&node["markers"])
            .iter()
            .find(|marker| marker["metadata"]["sue"]["notes"] == true)
            .map_or_else(String::new, |marker| text(marker, "comment"));
        self.mark(node);
        let speed = self.effects(node, &name);
        let shot = Shot {
            id: text(sue, "shot"),
            first: start - there.map_or(0.0, |[start, _]| start),
            name,
            media,
            speed,
            notes,
            origin,
            ..Shot::default()
        };
        Ok((shot, length))
    }

    fn track(&mut self, node: &Value, sound: bool) -> Result<Vec<Piece>, CutError> {
        self.mark(node);
        let name = text(node, "name");
        self.effects(node, &name);
        if !node["source_range"].is_null() {
            self.unread.push(Unread::Nested(name));
        }
        let mut pieces: Vec<Piece> = Vec::new();
        let mut at = 0.0;
        let mut fade: Option<(Fade, String)> = None;
        // The clip that ends here, if one does.
        let mut before_it: Option<u32> = None;
        for child in list(&node["children"]) {
            let kind = schema(child);
            if kind == "Transition" {
                let before = frames(&child["in_offset"], self.rate)?;
                let after = frames(&child["out_offset"], self.rate)?;
                if !(0.0..=MAX_LENGTH).contains(&before) || !(0.0..=MAX_LENGTH).contains(&after) {
                    return Err(CutError::Damaged);
                }
                let named = text(child, "transition_type");
                self.lose(sound, &mut fade);
                let Some(from) = before_it else {
                    fade = Some((Fade::default(), named));
                    self.lose(sound, &mut fade);
                    continue;
                };
                let wipe = named == "SMPTE_Wipe";
                let new = Fade {
                    from,
                    before,
                    after,
                    wipe,
                };
                fade = Some((new, named));
                continue;
            }
            self.serial += 1;
            if self.serial as usize > MAX_CLIPS {
                return Err(CutError::TooLarge);
            }
            let (length, shot) = match kind {
                "Clip" => {
                    let (shot, length) = self.clip(child)?;
                    if on(child) {
                        (length, Some(shot))
                    } else {
                        self.unread.push(Unread::Off(shot.name));
                        (length, None)
                    }
                }
                "Gap" | "Filler" => (self.length(child)?, None),
                _ => {
                    self.unread.push(Unread::Nested(text(child, "name")));
                    (self.length(child)?, None)
                }
            };
            let end = at + length;
            if end > MAX_LENGTH {
                return Err(CutError::TooLarge);
            }
            before_it = shot.is_some().then_some(self.serial);
            match shot {
                Some(shot) => {
                    let own = fade.take().map(|(fade, kind)| {
                        if !sound && !matches!(kind.as_str(), "" | "SMPTE_Dissolve" | "SMPTE_Wipe")
                        {
                            self.unread.push(Unread::Kind {
                                clip: shot.name.clone(),
                                kind,
                            });
                        }
                        fade
                    });
                    self.fades += u32::from(sound && own.is_some());
                    pieces.push(Piece {
                        serial: self.serial,
                        reel: String::new(),
                        start: at,
                        end,
                        shot,
                        fade: own,
                    });
                }
                None => self.lose(sound, &mut fade),
            }
            at = end;
        }
        self.lose(sound, &mut fade);
        Ok(pieces)
    }

    /// A fade to or from nothing.
    fn lose(&mut self, sound: bool, fade: &mut Option<(Fade, String)>) {
        if fade.take().is_some() {
            if sound {
                self.fades += 1;
            } else {
                self.unread.push(Unread::Fade(String::new()));
            }
        }
    }
}

/// The first edit in the file, and the names of the others.
fn edits(root: &Value) -> (Option<&Value>, Vec<Unread>) {
    match schema(root) {
        "Timeline" => (Some(root), Vec::new()),
        "SerializableCollection" => {
            let mut all = list(&root["children"])
                .iter()
                .filter(|child| schema(child) == "Timeline");
            let first = all.next();
            (
                first,
                all.map(|other| Unread::Edit(text(other, "name"))).collect(),
            )
        }
        _ => (None, Vec::new()),
    }
}

/// The edit's rate: what Sue noted, else the clock's, else that of the
/// first clip.
fn rate_of(root: &Value) -> Option<Rate> {
    let noted = &root["metadata"]["sue"]["rate"];
    let part = |i: usize| {
        let n = noted[i].as_u64().and_then(|n| u32::try_from(n).ok())?;
        (n > 0).then_some(n)
    };
    let clip = list(&root["tracks"]["children"])
        .iter()
        .filter(|track| matches!(schema(track), "Track" | "Sequence") && track["kind"] != "Audio")
        .flat_map(|track| list(&track["children"]))
        .find(|child| schema(child) == "Clip" && !child["source_range"].is_null());
    let shown = root["global_start_time"]["rate"]
        .as_f64()
        .filter(|rate| *rate > 1.0)
        .or_else(|| clip?["source_range"]["duration"]["rate"].as_f64());
    let shown = shown.and_then(exact_rate);
    if let (Some(n), Some(d)) = (part(0), part(1)) {
        let noted = Rate::new(n, d);
        // Another program may have written the list again at its own rate.
        if shown.is_none_or(|shown| shown == noted || exact_rate(noted.as_f64()) == Some(shown)) {
            return Some(noted);
        }
    }
    shown
}

/// OpenTimelineIO writes numbers that JSON does not have by their names.
/// Nothing that Sue reads has one: they are left out.
fn without_named_numbers(bytes: &[u8]) -> Vec<u8> {
    const NAMES: [&[u8]; 6] = [b"-Infinity", b"Infinity", b"-Inf", b"Inf", b"-NaN", b"NaN"];
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    let mut quoted = false;
    while let Some(byte) = rest.first() {
        let mut taken = 1;
        if quoted && *byte == b'\\' {
            taken = rest.len().min(2);
        } else if *byte == b'"' {
            quoted = !quoted;
        } else if !quoted && let Some(name) = NAMES.iter().find(|name| rest.starts_with(name)) {
            out.extend(b"null");
            rest = &rest[name.len()..];
            continue;
        }
        out.extend(&rest[..taken]);
        rest = &rest[taken..];
    }
    out
}

/// Reads an `.otio` file: its shots and sounds, and what of it a [`Cut`]
/// cannot hold. `known` says which shots are the caller's own: another one
/// above them on a second track does not hide them.
///
/// # Errors
/// A file that is too large, damaged, not OpenTimelineIO or empty.
pub fn read_otio(
    bytes: &[u8],
    known: &dyn Fn(&Shot) -> bool,
) -> Result<(Cut, Vec<Unread>), CutError> {
    if bytes.len() > MAX_CUT_BYTES {
        return Err(CutError::TooLarge);
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let root: Value = serde_json::from_slice(bytes)
        .or_else(|_| serde_json::from_slice(&without_named_numbers(bytes)))
        .map_err(|_| CutError::NotAList)?;
    let (edit, unread) = edits(&root);
    let edit = edit.ok_or(CutError::NotAList)?;
    let rate = rate_of(edit).ok_or(CutError::Empty)?;
    let mut reader = Reader {
        rate: rate.as_f64(),
        serial: 0,
        markers: 0,
        fades: 0,
        unread,
    };
    let stack = &edit["tracks"];
    reader.mark(stack);
    let mut pictures = Vec::new();
    let mut tracks = Vec::new();
    for track in list(&stack["children"]) {
        let name = text(track, "name");
        if !matches!(schema(track), "Track" | "Sequence") {
            reader.unread.push(Unread::Nested(name));
            continue;
        }
        if !on(track) {
            reader.unread.push(Unread::Off(name));
            continue;
        }
        let sound = track["kind"] == "Audio";
        let pieces = reader.track(track, sound)?;
        if sound {
            let sounds = pieces.into_iter().map(Piece::sound).collect();
            tracks.push(SoundTrack { name, sounds });
        } else {
            pictures.push(pieces);
        }
    }
    let mut unread = reader.unread;
    let shots = shots(pictures, known, &mut unread);
    if shots.is_empty() {
        return Err(CutError::Empty);
    }
    if reader.fades > 0 {
        unread.push(Unread::SoundFades(reader.fades));
    }
    if reader.markers > 0 {
        unread.push(Unread::Markers(reader.markers));
    }
    let cut = Cut {
        name: text(edit, "name"),
        rate,
        start: frames(&edit["global_start_time"], rate.as_f64())?.round() as i64,
        shots,
        tracks,
    };
    Ok((cut, unread))
}

#[cfg(test)]
mod tests {
    use super::{path, url};

    #[test]
    fn paths_become_urls_and_come_back() {
        for (from, to) in [
            (
                r"N:\Shots\my film Media\001 a%b.mp4",
                "file:///N:/Shots/my%20film%20Media/001%20a%25b.mp4",
            ),
            ("/home/ä/x.wav", "file:///home/%C3%A4/x.wav"),
            (r"\\server\share\x.mov", "file://server/share/x.mov"),
        ] {
            assert_eq!(url(from), to);
            assert_eq!(path(to), from.replace('\\', "/"));
        }
        assert_eq!(url("film Media/1.png"), "film%20Media/1.png");
        assert_eq!(path("film%20Media/1.png"), "film Media/1.png");
        assert_eq!(path("file://localhost/N:/a.mp4"), "N:/a.mp4");
        assert_eq!(path("C:/100%.mp4"), "C:/100%.mp4");
        assert_eq!(path("file:///a%2.mp4"), "/a%2.mp4");
    }
}
