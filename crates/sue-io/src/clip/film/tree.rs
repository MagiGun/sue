//! Read the two CMT binary trees found in native action mixers. Both
//! carry a checksum and string table. 0110 also records the offsets of
//! each node's type, attributes and children relative to the node.

use super::MAX_KEYS;

pub(super) enum Data<'a> {
    Empty,
    Text,
    Number(f64),
    // Decoded numbers and the offset of the first value in the raw CMT.
    Numbers(Vec<f64>, usize),
    Strings(Vec<&'a str>),
    Bytes(&'a [u8]),
}

pub(super) struct Node<'a> {
    pub name: &'a str,
    pub value: Data<'a>,
    attrs: Vec<(&'a str, &'a str)>,
    pub children: Vec<Node<'a>>,
}

impl<'a> Node<'a> {
    pub fn child(&self, name: &str) -> Option<&Self> {
        let mut found = self.children.iter().filter(|node| node.name == name);
        let node = found.next()?;
        found.next().is_none().then_some(node)
    }

    pub fn attr(&self, name: &str) -> Option<&'a str> {
        self.attrs.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        match self.child(name)?.value {
            Data::Number(n) => Some(n),
            _ => None,
        }
    }
}

struct Reader<'a> {
    len: usize,
    rest: &'a [u8],
    strings: Vec<&'a str>,
    wide: bool,
    remaining: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (bytes, rest) = self.rest.split_at_checked(n)?;
        self.rest = rest;
        Some(bytes)
    }

    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn word(&mut self) -> Option<usize> {
        usize::try_from(u32::from_le_bytes(self.bytes()?)).ok()
    }

    fn count(&mut self, max: usize) -> Option<usize> {
        let n = self.word()?;
        (n <= max).then_some(n)
    }

    fn string(&mut self) -> Option<&'a str> {
        let index = self.word()?;
        self.strings.get(index).copied()
    }

    fn number(&mut self, wide: bool) -> Option<f64> {
        let n = if wide {
            f64::from_le_bytes(self.bytes()?)
        } else {
            f64::from(f32::from_le_bytes(self.bytes()?))
        };
        n.is_finite().then_some(n)
    }

    fn value(&mut self) -> Option<Data<'a>> {
        let ty = self.string()?;
        Some(match ty {
            "null" => Data::Empty,
            "String" => {
                self.string()?;
                Data::Text
            }
            "Double" => Data::Number(self.number(true)?),
            "Byte" => Data::Number(self.bytes::<1>()?[0].into()),
            "Int32" => Data::Number(i32::from_le_bytes(self.bytes()?).into()),
            "Single[]" | "Double[]" => {
                let wide = ty == "Double[]";
                if wide != self.wide {
                    return None;
                }
                let n = self.count(MAX_KEYS)?;
                let offset = self.len - self.rest.len();
                Data::Numbers(
                    (0..n).map(|_| self.number(wide)).collect::<Option<_>>()?,
                    offset,
                )
            }
            "String[]" => {
                let n = self.count(MAX_KEYS)?;
                Data::Strings((0..n).map(|_| self.string()).collect::<Option<_>>()?)
            }
            "Byte[]" => {
                let n = self.count(MAX_KEYS)?;
                Data::Bytes(self.take(n)?)
            }
            _ => return None,
        })
    }

    fn node(&mut self, depth: usize) -> Option<Node<'a>> {
        if depth > 10 {
            return None;
        }
        self.remaining = self.remaining.checked_sub(1)?;
        let start = self.rest.len();
        let offsets = if self.wide {
            if self.word()? != 16 {
                return None;
            }
            Some((self.word()?, self.word()?))
        } else {
            None
        };
        let name = self.string()?;
        let value = self.value()?;
        if offsets.is_some_and(|(at, _)| at != start - self.rest.len()) {
            return None;
        }
        let mut attrs = Vec::new();
        for _ in 0..self.count(16)? {
            let key = self.string()?;
            if attrs.iter().any(|&(k, _)| k == key) {
                return None;
            }
            attrs.push((key, self.string()?));
        }
        if offsets.is_some_and(|(_, at)| at != start - self.rest.len()) {
            return None;
        }
        let count = self.count(32)?;
        if count > 0 && !matches!(value, Data::Empty) {
            return None;
        }
        let children = (0..count)
            .map(|_| self.node(depth + 1))
            .collect::<Option<_>>()?;
        Some(Node {
            name,
            value,
            attrs,
            children,
        })
    }
}

pub(super) fn parse(bytes: &[u8], wide: bool) -> Option<Node<'_>> {
    let header = if wide {
        b"cmt 0110binc"
    } else {
        b"cmt 0100binc"
    };
    let mut r = Reader {
        len: bytes.len(),
        rest: bytes.strip_prefix(header)?,
        strings: Vec::new(),
        wide,
        remaining: 128,
    };
    let checksum = u32::from_le_bytes(r.bytes()?);
    if checksum != sue_core::codec::crc32(r.rest) {
        return None;
    }
    for _ in 0..r.count(8192)? {
        let len = usize::from(r.bytes::<1>()?[0]);
        let string = std::str::from_utf8(r.take(len)?).ok()?;
        r.strings.push(string);
    }
    let root = r.node(0)?;
    // Accept format prefixes up to the six lowercase ASCII letters seen
    // in native files. The single General branch identifies the mixer.
    let prefix = root.name.strip_suffix("document")?;
    if prefix.len() > 6 || !prefix.bytes().all(|b| b.is_ascii_lowercase()) || !r.rest.is_empty() {
        return None;
    }
    root.child("General")?;
    Some(root)
}
