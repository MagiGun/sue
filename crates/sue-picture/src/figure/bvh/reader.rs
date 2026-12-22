//! Single-pass, bounded text reader. In particular, never split the whole
//! motion into tokens or allocate based solely on a declared frame count.

use super::{Channel, Clip, Error, Joint, MAX_BYTES, Point, retarget::Binding};

const MAX_JOINTS: usize = 256;
const MAX_DEPTH: usize = 48;
const MAX_FRAMES: usize = 100_000;
const MAX_VALUES: usize = 4 * 1024 * 1024;

pub(super) fn read(bytes: &[u8]) -> Result<Clip, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::Limit("16 MiB"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| Error::Encoding)?;
    let mut reader = Reader {
        size: bytes.len(),
        rest: text.strip_prefix('\u{feff}').unwrap_or(text),
        joints: Vec::new(),
        width: 0,
    };
    reader.expect("HIERARCHY")?;
    reader.expect("ROOT")?;
    reader.joint(None, 1)?;
    reader.expect("MOTION")?;
    reader.header("Frames")?;
    let frames = reader.count("a positive frame count")?;
    if frames == 0 {
        return Err(reader.invalid("at least one frame"));
    }
    if frames > MAX_FRAMES {
        return Err(Error::Limit("100,000 frames"));
    }
    reader.expect("Frame")?;
    reader.header("Time")?;
    let time = reader
        .word()?
        .parse::<f64>()
        .ok()
        .filter(|v| (1e-6..=3600.0).contains(v))
        .ok_or_else(|| reader.invalid("a frame time of 0.000001 to 3600 seconds"))?;
    let count = frames
        .checked_mul(reader.width)
        .filter(|n| *n <= MAX_VALUES)
        .ok_or(Error::Limit("4,194,304 channel values"))?;
    let binding = Binding::new(&reader.joints)?;
    // At minimum, each value needs one digit and a separator, except the last.
    if count > reader.rest.len().div_ceil(2) {
        return Err(reader.invalid("complete motion frames"));
    }
    let mut motion = Vec::with_capacity(count);
    for _ in 0..count {
        motion.push(reader.number()?);
    }
    reader.skip_space();
    if !reader.rest.is_empty() {
        return Err(reader.invalid("end of motion"));
    }
    Ok(Clip {
        joints: reader.joints,
        binding,
        width: reader.width,
        time,
        motion,
    })
}

struct Reader<'a> {
    size: usize,
    rest: &'a str,
    joints: Vec<Joint>,
    width: usize,
}

impl<'a> Reader<'a> {
    fn invalid(&self, expected: &'static str) -> Error {
        Error::Syntax {
            byte: self.size - self.rest.len(),
            expected,
        }
    }

    fn skip_space(&mut self) {
        loop {
            self.rest = self.rest.trim_ascii_start();
            if !self.rest.starts_with('#') && !self.rest.starts_with("//") {
                break;
            }
            self.rest = self
                .rest
                .split_once(['\n', '\r'])
                .map_or("", |(_, tail)| tail);
        }
    }

    fn word(&mut self) -> Result<&'a str, Error> {
        self.skip_space();
        let n = match self.rest.as_bytes().first() {
            None => return Err(self.invalid("more BVH data")),
            Some(b'{' | b'}') => 1,
            _ => self
                .rest
                .bytes()
                .position(|b| b.is_ascii_whitespace() || matches!(b, b'{' | b'}'))
                .unwrap_or(self.rest.len()),
        };
        if n > 256 {
            return Err(Error::Limit("256 bytes per token"));
        }
        let (word, tail) = self.rest.split_at(n);
        self.rest = tail;
        Ok(word)
    }

    fn expect(&mut self, expected: &'static str) -> Result<(), Error> {
        if self.word()?.eq_ignore_ascii_case(expected) {
            Ok(())
        } else {
            Err(self.invalid(expected))
        }
    }

    // Colons delimit the two motion headers only. A name such as
    // 'mixamorig:LeftArm' must stay intact when reading the hierarchy.
    fn header(&mut self, key: &'static str) -> Result<(), Error> {
        self.skip_space();
        if !self
            .rest
            .get(..key.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(key))
        {
            return Err(self.invalid(key));
        }
        self.rest = self.rest[key.len()..]
            .trim_ascii_start()
            .strip_prefix(':')
            .ok_or_else(|| self.invalid("a colon"))?;
        Ok(())
    }

    fn number(&mut self) -> Result<f32, Error> {
        self.word()?
            .parse::<f32>()
            .ok()
            .filter(|v| v.abs() <= 1_000_000.0)
            .ok_or_else(|| self.invalid("a finite channel value or offset within ±1,000,000"))
    }

    fn count(&mut self, expected: &'static str) -> Result<usize, Error> {
        self.word()?.parse().map_err(|_| self.invalid(expected))
    }

    fn offset(&mut self) -> Result<Point, Error> {
        self.expect("OFFSET")?;
        Ok([self.number()?, self.number()?, self.number()?])
    }

    fn channels(&mut self) -> Result<Vec<Channel>, Error> {
        self.expect("CHANNELS")?;
        let count = self.count("a channel count")?;
        if count > 6 {
            return Err(self.invalid("at most six channels per joint"));
        }
        let mut channels = Vec::with_capacity(count);
        for _ in 0..count {
            let word = self.word()?;
            let axis = match word.as_bytes()[0].to_ascii_lowercase() {
                b'x' => 0,
                b'y' => 1,
                b'z' => 2,
                _ => return Err(self.invalid("an X, Y or Z channel")),
            };
            let channel = if word[1..].eq_ignore_ascii_case("rotation") {
                Channel::Rotation(axis)
            } else if word[1..].eq_ignore_ascii_case("position") {
                Channel::Position(axis)
            } else {
                return Err(self.invalid("a rotation or position channel"));
            };
            if channels.contains(&channel) {
                return Err(self.invalid("distinct joint channels"));
            }
            channels.push(channel);
        }
        Ok(channels)
    }

    fn joint(&mut self, parent: Option<usize>, depth: usize) -> Result<(), Error> {
        if depth > MAX_DEPTH {
            return Err(Error::Limit("48 hierarchy levels"));
        }
        if self.joints.len() >= MAX_JOINTS {
            return Err(Error::Limit("256 joints"));
        }
        let name = self.word()?;
        if matches!(name, "{" | "}") || name.chars().any(char::is_control) {
            return Err(self.invalid("a joint name"));
        }
        self.expect("{")?;
        let offset = self.offset()?;
        let channels = self.channels()?;
        let index = self.joints.len();
        let first = self.width;
        self.width += channels.len();
        self.joints.push(Joint {
            name: name.to_owned(),
            parent,
            offset,
            end: None,
            first,
            channels,
        });
        loop {
            let token = self.word()?;
            if token == "}" {
                return Ok(());
            } else if token.eq_ignore_ascii_case("JOINT") {
                self.joint(Some(index), depth + 1)?;
            } else if token.eq_ignore_ascii_case("End") && self.joints[index].end.is_none() {
                self.expect("Site")?;
                self.expect("{")?;
                let end = self.offset()?;
                self.joints[index].end = Some(end);
                self.expect("}")?;
            } else {
                return Err(self.invalid("JOINT, End Site or }"));
            }
        }
    }
}
