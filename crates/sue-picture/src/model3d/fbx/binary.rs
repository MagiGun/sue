//! Binary FBX 7.5 widened record offsets, property counts and lengths.
//! Array lengths remain 32-bit. Validate each enclosing span before
//! looking inside it or expanding its compressed properties.

use std::borrow::Cow;

use super::read::{Array, Budget, Node, Value, width};
use super::{MAX_DEPTH, charge, invalid, large};

pub(super) const MAGIC: &[u8] = b"Kaydara FBX Binary  \0\x1a\0";

pub(super) fn read<'a>(bytes: &'a [u8], budget: &mut Budget) -> Result<Node<'a>, String> {
    let mut input = Reader {
        bytes,
        at: MAGIC.len(),
        wide: false,
    };
    let version = u32::from_le_bytes(input.take()?);
    if !(7000..8000).contains(&version) {
        return Err(tr!("model-fbx-version"));
    }
    input.wide = version >= 7500;
    let children = input.nodes(0, budget)?;
    // The root terminator is followed by application-specific footer data.
    Ok(Node {
        key: "",
        values: Vec::new(),
        children,
    })
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    wide: bool,
}

impl<'a> Reader<'a> {
    fn block(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self.at.checked_add(len).ok_or_else(invalid)?;
        let bytes = self.bytes.get(self.at..end).ok_or_else(invalid)?;
        self.at = end;
        Ok(bytes)
    }

    fn take<const N: usize>(&mut self) -> Result<[u8; N], String> {
        self.block(N)?.try_into().map_err(|_| invalid())
    }

    fn count(&mut self) -> Result<usize, String> {
        Ok(u32::from_le_bytes(self.take()?) as usize)
    }

    fn size(&mut self) -> Result<usize, String> {
        if self.wide {
            usize::try_from(u64::from_le_bytes(self.take()?)).map_err(|_| large())
        } else {
            self.count()
        }
    }

    fn nodes(&mut self, depth: usize, budget: &mut Budget) -> Result<Vec<Node<'a>>, String> {
        if depth > MAX_DEPTH {
            return Err(large());
        }
        let mut children = Vec::new();
        loop {
            let end = self.size()?;
            let count = self.size()?;
            let span = self.size()?;
            let [length] = self.take()?;
            if end == 0 && count == 0 && span == 0 && length == 0 {
                return Ok(children);
            }
            charge(&mut budget.nodes, 1)?;
            charge(&mut budget.properties, count)?;
            if length == 0 || count > span {
                return Err(invalid());
            }
            let name = self.block(usize::from(length))?;
            let key = std::str::from_utf8(name).map_err(|_| invalid())?;
            let properties_end = self.at.checked_add(span).ok_or_else(invalid)?;
            if properties_end > end || end > self.bytes.len() {
                return Err(invalid());
            }
            let enclosing = self.bytes;
            self.bytes = &enclosing[..properties_end];
            let mut values = Vec::with_capacity(count);
            for _ in 0..count {
                values.push(self.property(budget)?);
            }
            if self.at != properties_end {
                return Err(invalid());
            }
            self.bytes = &enclosing[..end];
            let nested = if self.at == end {
                Vec::new()
            } else {
                self.nodes(depth + 1, budget)?
            };
            if self.at != end {
                return Err(invalid());
            }
            self.bytes = enclosing;
            children.push(Node {
                key,
                values,
                children: nested,
            });
        }
    }

    fn property(&mut self, budget: &mut Budget) -> Result<Value<'a>, String> {
        let [kind] = self.take()?;
        Ok(match kind {
            b'Y' => Value::Integer(i16::from_le_bytes(self.take()?) as i64),
            b'C' => Value::Integer(i64::from(self.take::<1>()?[0] & 1)),
            b'B' | b'Z' => Value::Integer(self.take::<1>()?[0] as i64),
            b'I' => Value::Integer(i32::from_le_bytes(self.take()?) as i64),
            b'L' => Value::Integer(i64::from_le_bytes(self.take()?)),
            b'F' => Value::Real(f32::from_le_bytes(self.take()?) as f64),
            b'D' => Value::Real(f64::from_le_bytes(self.take()?)),
            b'S' | b'R' => {
                let length = self.count()?;
                let raw = self.block(length)?;
                if kind == b'S' {
                    Value::Text(raw)
                } else {
                    Value::Blob(raw)
                }
            }
            _ => {
                let count = self.count()?;
                let encoding = self.count()?;
                let length = self.count()?;
                let expected = budget.array(count, width(kind)?)?;
                let bytes = self.block(length)?;
                let data = match encoding {
                    0 if length == expected => Cow::Borrowed(bytes),
                    1 => {
                        let decoded = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(
                            bytes,
                            expected.max(1),
                        )
                        .map_err(|_| invalid())?;
                        if decoded.len() != expected {
                            return Err(invalid());
                        }
                        Cow::Owned(decoded)
                    }
                    _ => return Err(invalid()),
                };
                Value::Array(Array { kind, data })
            }
        })
    }
}
