//! ASCII FBX has the same element hierarchy as binary. Stream the comma
//! lists into packed data so a large mesh never needs a token per number.

use std::borrow::Cow;

use super::read::{Array, Budget, Node, Value};
use super::{MAX_DEPTH, charge, invalid, large};

pub(super) fn read<'a>(bytes: &'a [u8], budget: &mut Budget) -> Result<Node<'a>, String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut input = Reader { bytes, at: 0 };
    let children = input.nodes(0, budget)?;
    let root = Node {
        key: "",
        values: Vec::new(),
        children,
    };
    if let Some(header) = root
        .child("FBXHeaderExtension")
        .and_then(|h| h.child("FBXVersion"))
    {
        if !(7000..8000).contains(&header.integer(0)?) {
            return Err(tr!("model-fbx-version"));
        }
    } else if !bytes.starts_with(b"; FBX 7.") {
        return Err(tr!("model-fbx-version"));
    }
    Ok(root)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn space(&mut self) {
        loop {
            while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
                self.at += 1;
            }
            if !self.eat(b';') {
                break;
            }
            while !matches!(self.peek(), None | Some(b'\n' | b'\r')) {
                self.at += 1;
            }
        }
    }

    fn word(&mut self) -> Result<&'a str, String> {
        let start = self.at;
        while self.peek().is_some_and(|b| {
            !b.is_ascii_whitespace()
                && !matches!(b, b'{' | b'}' | b':' | b',' | b';' | b'"' | b'*' | 0)
        }) {
            self.at += 1;
        }
        if self.at == start || self.at - start > 255 {
            return Err(invalid());
        }
        std::str::from_utf8(&self.bytes[start..self.at]).map_err(|_| invalid())
    }

    fn nodes(&mut self, depth: usize, budget: &mut Budget) -> Result<Vec<Node<'a>>, String> {
        if depth > MAX_DEPTH {
            return Err(large());
        }
        let mut nodes = Vec::new();
        loop {
            self.space();
            if (depth == 0 && self.peek().is_none()) || (depth > 0 && self.eat(b'}')) {
                return Ok(nodes);
            }
            charge(&mut budget.nodes, 1)?;
            let key = self.word()?;
            self.space();
            if !self.eat(b':') {
                return Err(invalid());
            }
            self.space();
            // Embedded content is sometimes written Content: , "base64".
            if self.eat(b',') {
                self.space();
            }
            let mut values = Vec::new();
            while !matches!(self.peek(), None | Some(b'{' | b'}')) {
                charge(&mut budget.properties, 1)?;
                let value = if self.eat(b'"') {
                    let start = self.at;
                    while !matches!(self.peek(), None | Some(b'"')) {
                        self.at += 1;
                    }
                    let text = &self.bytes[start..self.at];
                    if !self.eat(b'"') {
                        return Err(invalid());
                    }
                    Value::Text(text)
                } else if self.eat(b'*') {
                    Value::Array(self.array(budget)?)
                } else {
                    let start = self.at;
                    let word = self.word()?;
                    self.space();
                    if self.peek() == Some(b':') && values.is_empty() {
                        // An empty value immediately followed by another node.
                        self.at = start;
                        break;
                    }
                    match word {
                        "T" | "Y" | "true" => Value::Integer(1),
                        "F" | "N" | "false" => Value::Integer(0),
                        _ => {
                            if let Ok(n) = word.parse::<i64>() {
                                Value::Integer(n)
                            } else if let Ok(n) = word.parse::<f64>() {
                                Value::Real(n)
                            } else {
                                Value::Text(word.as_bytes())
                            }
                        }
                    }
                };
                values.push(value);
                self.space();
                if !self.eat(b',') {
                    break;
                }
                self.space();
            }
            let children = if self.eat(b'{') {
                self.nodes(depth + 1, budget)?
            } else {
                Vec::new()
            };
            nodes.push(Node {
                key,
                values,
                children,
            });
        }
    }

    fn array(&mut self, budget: &mut Budget) -> Result<Array<'a>, String> {
        self.space();
        let count = self.word()?.parse::<usize>().map_err(|_| invalid())?;
        let length = budget.array(count, 8)?;
        // Even a list of zeros needs at least one byte per number.
        if count > self.bytes.len() - self.at {
            return Err(invalid());
        }
        self.space();
        if !self.eat(b'{') {
            return Err(invalid());
        }
        self.space();
        if self.word()? != "a" {
            return Err(invalid());
        }
        self.space();
        if !self.eat(b':') {
            return Err(invalid());
        }
        let mut bytes = Vec::with_capacity(length);
        for i in 0..count {
            self.space();
            if i > 0 && !self.eat(b',') {
                return Err(invalid());
            }
            self.space();
            // Times of keys are larger than any size: checked when used.
            let x: f64 = self.word()?.parse().map_err(|_| invalid())?;
            if !x.is_finite() {
                return Err(invalid());
            }
            bytes.extend_from_slice(&x.to_le_bytes());
        }
        self.space();
        self.eat(b',');
        self.space();
        if !self.eat(b'}') {
            return Err(invalid());
        }
        Ok(Array {
            kind: b'd',
            data: Cow::Owned(bytes),
        })
    }
}
