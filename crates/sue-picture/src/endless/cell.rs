//! Where things are on a plane without an edge: whole numbers of any
//! length and the cells they name.

use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

use super::CELL;

/// A whole number of any length, in two's complement. A number that fits
/// 64 bits is held as one, so the usual cell costs no memory of its own.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Whole(Digits);

#[derive(Clone, PartialEq, Eq, Hash)]
enum Digits {
    Small(i64),
    /// Little-endian words, the last one with the sign, never as few as
    /// would fit [`Digits::Small`] and none that could be left out.
    Big(Arc<[u64]>),
}

impl Whole {
    /// Zero.
    pub const ZERO: Self = Self(Digits::Small(0));

    /// The number of `words`, the shortest way it can be held.
    fn of(mut words: Vec<u64>) -> Self {
        while let [.., before, last] = words[..] {
            let fill = if before >> 63 == 1 { u64::MAX } else { 0 };
            if last != fill {
                break;
            }
            words.pop();
        }
        match words[..] {
            [] => Self::ZERO,
            [one] => Self(Digits::Small(one as i64)),
            _ => Self(Digits::Big(words.into())),
        }
    }

    /// Its words, for the long way round.
    fn words(&self) -> std::borrow::Cow<'_, [u64]> {
        match &self.0 {
            Digits::Small(value) => vec![*value as u64].into(),
            Digits::Big(words) => (&words[..]).into(),
        }
    }

    fn is_negative(&self) -> bool {
        match &self.0 {
            Digits::Small(value) => *value < 0,
            Digits::Big(words) => words.last().is_some_and(|last| last >> 63 == 1),
        }
    }

    /// Halved `by` times, rounded down.
    #[must_use]
    pub fn halved(&self, by: u32) -> Self {
        match &self.0 {
            Digits::Small(value) => Self(Digits::Small(value >> by.min(63))),
            Digits::Big(words) => {
                let fill = if self.is_negative() { u64::MAX } else { 0 };
                let (skip, bits) = ((by / 64) as usize, by % 64);
                if skip >= words.len() {
                    return Self(Digits::Small(fill as i64));
                }
                let word = |at: usize| words.get(at).copied().unwrap_or(fill);
                Self::of(
                    (skip..words.len())
                        .map(|at| match bits {
                            0 => word(at),
                            _ => word(at) >> bits | word(at + 1) << (64 - bits),
                        })
                        .collect(),
                )
            }
        }
    }

    /// Doubled `by` times.
    #[must_use]
    pub fn doubled(&self, by: u32) -> Self {
        if let Digits::Small(value) = &self.0
            && by < 63
            && (value << by) >> by == *value
        {
            return Self(Digits::Small(value << by));
        }
        let words = self.words();
        let fill = if self.is_negative() { u64::MAX } else { 0 };
        let (skip, bits) = ((by / 64) as usize, by % 64);
        let mut out = vec![0; skip];
        let mut under = 0;
        for word in words.iter().copied().chain([fill]) {
            out.push(match bits {
                0 => word,
                _ => word << bits | under >> (64 - bits),
            });
            under = word;
        }
        Self::of(out)
    }

    /// This number and `by` more.
    #[must_use]
    pub fn plus(&self, by: i64) -> Self {
        if let Digits::Small(value) = &self.0
            && let Some(sum) = value.checked_add(by)
        {
            return Self(Digits::Small(sum));
        }
        self.sum(&Self(Digits::Small(by)), false)
    }

    /// This number and the other one.
    #[must_use]
    pub fn plus_all(&self, other: &Self) -> Self {
        self.sum(other, false)
    }

    /// This number less the other one.
    #[must_use]
    pub fn less_all(&self, other: &Self) -> Self {
        self.sum(other, true)
    }

    /// This number `by` times.
    #[must_use]
    pub fn times(&self, by: i64) -> Self {
        if let Digits::Small(value) = &self.0 {
            let all = i128::from(*value) * i128::from(by);
            return match i64::try_from(all) {
                Ok(all) => Self(Digits::Small(all)),
                Err(_) => Self::of(vec![all as u64, (all >> 64) as u64]),
            };
        }
        let size = |of: &Self| {
            if of.is_negative() {
                Self::ZERO.sum(of, true)
            } else {
                of.clone()
            }
        };
        let times = u128::from(by.unsigned_abs());
        let mut over = 0;
        let mut words: Vec<u64> = size(self)
            .words()
            .iter()
            .map(|word| {
                let all = u128::from(*word) * times + over;
                over = all >> 64;
                all as u64
            })
            .collect();
        words.extend([over as u64, 0]);
        let out = Self::of(words);
        if self.is_negative() == (by < 0) {
            out
        } else {
            Self::ZERO.sum(&out, true)
        }
    }

    /// Doubled `by` times, or halved as often when that is negative: the
    /// whole number at or under it, and what is over, 0 to 1.
    #[must_use]
    pub fn doubled_apart(&self, by: i64) -> (Self, f64) {
        /// As many bits as are told exactly.
        const BITS: u32 = 52;
        let far = u32::try_from(by.unsigned_abs()).unwrap_or(u32::MAX);
        if by >= 0 {
            return (self.doubled(far), 0.0);
        }
        let whole = self.halved(far);
        let bits = far.min(BITS);
        let over = self
            .halved(far - bits)
            .less(&whole.doubled(bits))
            .unwrap_or_default();
        (whole, over as f64 / (1_u64 << bits) as f64)
    }

    /// This number plus the other, or less it.
    fn sum(&self, other: &Self, less: bool) -> Self {
        let (a, b) = (self.words(), other.words());
        let fill = |negative| if negative { u64::MAX } else { 0 };
        let (fill_a, fill_b) = (fill(self.is_negative()), fill(other.is_negative()));
        let mut carry = less;
        let words = (0..=a.len().max(b.len()))
            .map(|at| {
                let x = a.get(at).copied().unwrap_or(fill_a);
                let y = b.get(at).copied().unwrap_or(fill_b);
                let y = if less { !y } else { y };
                let (sum, over) = x.overflowing_add(y);
                let (sum, again) = sum.overflowing_add(u64::from(carry));
                carry = over || again;
                sum
            })
            .collect();
        Self::of(words)
    }

    /// How far this number is from `other`, when that fits 64 bits.
    #[must_use]
    pub fn less(&self, other: &Self) -> Option<i64> {
        if let (Digits::Small(a), Digits::Small(b)) = (&self.0, &other.0) {
            return a.checked_sub(*b);
        }
        match self.sum(other, true).0 {
            Digits::Small(value) => Some(value),
            Digits::Big(_) => None,
        }
    }

    /// How far this number is from `other`, rounded, however far.
    #[must_use]
    pub fn about_less(&self, other: &Self) -> f64 {
        let far = self.sum(other, true);
        match &far.0 {
            Digits::Small(value) => *value as f64,
            Digits::Big(words) => {
                // The words from the top, the sign with the first.
                let mut out = 0.0;
                for (at, word) in words.iter().enumerate().rev() {
                    let word = if at + 1 == words.len() {
                        *word as i64 as f64
                    } else {
                        *word as f64
                    };
                    out = out * 18_446_744_073_709_551_616.0 + word;
                }
                out
            }
        }
    }

    /// The number of its lowest bit: 0 or 1.
    #[must_use]
    pub fn odd(&self) -> usize {
        match &self.0 {
            Digits::Small(value) => (value & 1) as usize,
            Digits::Big(words) => (words[0] & 1) as usize,
        }
    }

    /// The bytes it is saved as: little-endian, as few as hold it.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes: Vec<u8> = self.words().iter().flat_map(|w| w.to_le_bytes()).collect();
        while let [.., before, last] = bytes[..] {
            let fill = if before >> 7 == 1 { u8::MAX } else { 0 };
            if last != fill {
                break;
            }
            bytes.pop();
        }
        bytes
    }

    /// The number saved as `bytes`.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let fill = match bytes.last() {
            Some(last) if last >> 7 == 1 => u8::MAX,
            _ => 0,
        };
        Self::of(
            bytes
                .chunks(8)
                .map(|chunk| {
                    let mut word = [fill; 8];
                    word[..chunk.len()].copy_from_slice(chunk);
                    u64::from_le_bytes(word)
                })
                .collect(),
        )
    }
}

impl From<i64> for Whole {
    fn from(value: i64) -> Self {
        Self(Digits::Small(value))
    }
}

impl Ord for Whole {
    fn cmp(&self, other: &Self) -> Ordering {
        if let (Digits::Small(a), Digits::Small(b)) = (&self.0, &other.0) {
            return a.cmp(b);
        }
        let less = self.sum(other, true);
        if less.is_negative() {
            Ordering::Less
        } else if less == Self::ZERO {
            Ordering::Equal
        } else {
            Ordering::Greater
        }
    }
}

impl PartialOrd for Whole {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Debug for Whole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Digits::Small(value) => write!(f, "{value}"),
            Digits::Big(words) => {
                write!(f, "0x")?;
                words
                    .iter()
                    .rev()
                    .try_for_each(|word| write!(f, "{word:016x}"))
            }
        }
    }
}

/// One cell of the plane: a square of [`CELL`] units at `level`. Level 0
/// is where a new canvas starts, each level up is twice as far in.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Cell {
    /// The zoom level.
    pub level: i64,
    /// How many cells of its level it is to the right.
    pub x: Whole,
    /// How many cells of its level it is down.
    pub y: Whole,
}

impl Default for Cell {
    /// Where a new canvas starts.
    fn default() -> Self {
        Self::new(0, 0, 0)
    }
}

/// How the units of one cell read in another: `at * scale + shift`. Exact
/// for whatever [`Cell::map`] answers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Map {
    /// A power of two.
    pub scale: f64,
    /// In units of the cell mapped to.
    pub shift: [f64; 2],
}

impl Map {
    /// Where `at` is in the other cell.
    #[must_use]
    pub fn at(&self, at: [f64; 2]) -> [f64; 2] {
        [
            at[0] * self.scale + self.shift[0],
            at[1] * self.scale + self.shift[1],
        ]
    }
}

impl Cell {
    /// The cell `x`, `y` of `level`.
    #[must_use]
    pub fn new(level: i64, x: impl Into<Whole>, y: impl Into<Whole>) -> Self {
        Self {
            level,
            x: x.into(),
            y: y.into(),
        }
    }

    /// The cell `up` levels further out that holds this one.
    #[must_use]
    pub fn above(&self, up: u32) -> Self {
        Self {
            level: self.level - i64::from(up),
            x: self.x.halved(up),
            y: self.y.halved(up),
        }
    }

    /// Whether `other` is this cell or lies inside of it.
    #[must_use]
    pub fn holds(&self, other: &Self) -> bool {
        let down = other.level.checked_sub(self.level);
        down.and_then(|down| u32::try_from(down).ok())
            .is_some_and(|down| other.above(down) == *self)
    }

    /// Which quarter of the cell above this one is: right, down.
    #[must_use]
    pub fn quarter(&self) -> [usize; 2] {
        [self.x.odd(), self.y.odd()]
    }

    /// The first (left, top) of the cells `down` levels further in.
    #[must_use]
    pub fn below(&self, down: u32) -> Self {
        Self {
            level: self.level + i64::from(down),
            x: self.x.doubled(down),
            y: self.y.doubled(down),
        }
    }

    /// The cell `by` cells to the right and down.
    #[must_use]
    pub fn beside(&self, by: [i64; 2]) -> Self {
        Self {
            level: self.level,
            x: self.x.plus(by[0]),
            y: self.y.plus(by[1]),
        }
    }

    /// The cell of `level` whose units are nearest to those of this one:
    /// the one above, or the first below.
    #[must_use]
    pub fn at_level(&self, level: i64) -> Self {
        let by = |far: i64| u32::try_from(far).unwrap_or(u32::MAX);
        if level < self.level {
            self.above(by(self.level - level))
        } else {
            self.below(by(level - self.level))
        }
    }

    /// How this cell's units read in `other`: exact, or `None` when the
    /// two are too far from each other for one to matter in the other.
    #[must_use]
    pub fn map(&self, other: &Self) -> Option<Map> {
        /// Farther than this a place no longer reads exactly.
        const FAR: i64 = 1 << 40;
        let by = other.level.checked_sub(self.level)?;
        if by.abs() > 60 {
            return None;
        }
        let steps = by.unsigned_abs() as u32;
        let scale = 2.0_f64.powi(by as i32);
        let shift = |mine: &Whole, theirs: &Whole| {
            if by >= 0 {
                let far = mine.doubled(steps).less(theirs)?;
                (far.abs() < FAR).then_some(far as f64 * CELL)
            } else {
                let far = mine.less(&theirs.doubled(steps))?;
                (far.abs() < FAR).then_some(far as f64 * CELL * scale)
            }
        };
        Some(Map {
            scale,
            shift: [shift(&self.x, &other.x)?, shift(&self.y, &other.y)?],
        })
    }

    /// The bytes it is saved as.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = self.level.to_le_bytes().to_vec();
        let x = self.x.to_bytes();
        out.extend((x.len() as u32).to_le_bytes());
        out.extend(x);
        out.extend(self.y.to_bytes());
        out
    }

    /// The cell saved as `bytes`.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (level, rest) = bytes.split_first_chunk::<8>()?;
        let (length, rest) = rest.split_first_chunk::<4>()?;
        let length = usize::try_from(u32::from_le_bytes(*length)).ok()?;
        let (x, y) = (rest.get(..length)?, rest.get(length..)?);
        (!x.is_empty() && !y.is_empty()).then(|| Self {
            level: i64::from_le_bytes(*level),
            x: Whole::from_bytes(x),
            y: Whole::from_bytes(y),
        })
    }
}
