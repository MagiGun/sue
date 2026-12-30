//! Shared bounded element tree. Large numeric arrays stay packed. Binary
//! files can contain 64-bit IDs even when the node headers use 32 bits.

use std::borrow::Cow;

use super::{MIB, charge, invalid, large};

pub(super) struct Budget {
    pub nodes: usize,
    pub properties: usize,
    arrays: usize,
}

impl Budget {
    pub fn new() -> Self {
        Self {
            nodes: 240_000,
            properties: 960_000,
            arrays: 72 * MIB,
        }
    }

    pub fn array(&mut self, count: usize, width: usize) -> Result<usize, String> {
        let size = count.checked_mul(width).ok_or_else(large)?;
        if size > 32 * MIB {
            return Err(large());
        }
        charge(&mut self.arrays, size)?;
        Ok(size)
    }
}

pub(super) struct Node<'a> {
    pub key: &'a str,
    pub values: Vec<Value<'a>>,
    pub children: Vec<Node<'a>>,
}

pub(super) enum Value<'a> {
    Integer(i64),
    Real(f64),
    Text(&'a [u8]),
    Blob(&'a [u8]),
    Array(Array<'a>),
}

pub(super) struct Array<'a> {
    pub kind: u8,
    pub data: Cow<'a, [u8]>,
}

pub(super) fn real(value: f64) -> Result<f64, String> {
    if !value.is_finite() || value.abs() > 1.0e12 {
        return Err(invalid());
    }
    Ok(value)
}

impl<'a> Value<'a> {
    pub fn text(&self) -> Option<&'a str> {
        let Self::Text(bytes) = self else { return None };
        (bytes.len() <= 4096)
            .then(|| std::str::from_utf8(bytes).ok())
            .flatten()
    }

    pub fn number(&self) -> Result<f64, String> {
        match self {
            Self::Integer(n) => real(*n as f64),
            Self::Real(n) => real(*n),
            _ => Err(invalid()),
        }
    }
}

impl<'a> Node<'a> {
    pub fn child(&self, key: &str) -> Option<&Self> {
        self.children.iter().find(|n| n.key == key)
    }

    pub fn string(&self, index: usize) -> Option<&'a str> {
        self.values.get(index)?.text()
    }

    pub fn label(&self) -> String {
        let name = self
            .string(1)
            .unwrap_or_default()
            .split('\0')
            .next()
            .unwrap_or_default();
        let name = name.split_once("::").map_or(name, |(_, tail)| tail);
        name.chars().filter(|c| !c.is_control()).take(128).collect()
    }

    pub fn integer(&self, index: usize) -> Result<i64, String> {
        match self.values.get(index) {
            Some(Value::Integer(n)) => Ok(*n),
            _ => Err(invalid()),
        }
    }

    pub fn array(&self) -> Result<&Array<'a>, String> {
        match self.values.as_slice() {
            [Value::Array(values)] => Ok(values),
            _ => Err(invalid()),
        }
    }

    pub fn field(&self, key: &str) -> Option<&[Value<'a>]> {
        if let Some(props) = self.child("Properties70")
            && let Some(found) = props
                .children
                .iter()
                .find(|p| p.key == "P" && p.string(0) == Some(key))
        {
            return Some(found.values.get(4..).unwrap_or_default());
        }
        self.child(key).map(|node| node.values.as_slice())
    }

    pub fn scalar(&self, key: &str, fallback: f64) -> Result<f64, String> {
        match self.field(key) {
            Some(values) => values.first().ok_or_else(invalid)?.number(),
            None => Ok(fallback),
        }
    }

    pub fn vector(&self, key: &str, fallback: [f64; 3]) -> Result<[f64; 3], String> {
        match self.field(key) {
            Some([x, y, z, ..]) => Ok([x.number()?, y.number()?, z.number()?]),
            Some(_) => Err(invalid()),
            None => Ok(fallback),
        }
    }
}

pub(super) fn width(kind: u8) -> Result<usize, String> {
    match kind {
        b'f' | b'i' => Ok(4),
        b'l' | b'd' => Ok(8),
        b'b' | b'c' => Ok(1),
        _ => Err(invalid()),
    }
}

impl Array<'_> {
    pub fn len(&self) -> usize {
        self.data.len() / width(self.kind).unwrap_or(1)
    }

    fn bytes<const N: usize>(&self, index: usize) -> Result<[u8; N], String> {
        let start = index.checked_mul(N).ok_or_else(invalid)?;
        self.data
            .get(start..)
            .and_then(|d| d.get(..N))
            .and_then(|b| b.try_into().ok())
            .ok_or_else(invalid)
    }

    fn raw(&self, i: usize) -> Result<f64, String> {
        Ok(match self.kind {
            b'd' => f64::from_le_bytes(self.bytes(i)?),
            b'f' => f32::from_le_bytes(self.bytes(i)?) as f64,
            b'i' => i32::from_le_bytes(self.bytes(i)?) as f64,
            b'l' => i64::from_le_bytes(self.bytes(i)?) as f64,
            _ => return Err(invalid()),
        })
    }

    fn number(&self, i: usize) -> Result<f64, String> {
        real(self.raw(i)?)
    }

    /// The time of a key, far beyond the size of any other number.
    pub fn ticks(&self, i: usize) -> Result<f64, String> {
        self.raw(i)
            .and_then(|n| (n.abs() < 1.0e18).then_some(n).ok_or_else(invalid))
    }

    pub fn index(&self, at: usize) -> Result<i32, String> {
        let n = self.number(at)?;
        let index = n as i32;
        if index as f64 != n {
            return Err(invalid());
        }
        Ok(index)
    }

    pub fn vector<const N: usize>(&self, at: usize) -> Result<[f64; N], String> {
        let offset = at.checked_mul(N).ok_or_else(invalid)?;
        let mut values = [0.; N];
        for (k, value) in values.iter_mut().enumerate() {
            *value = self.number(offset.checked_add(k).ok_or_else(invalid)?)?;
        }
        Ok(values)
    }
}
