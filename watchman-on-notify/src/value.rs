//! Values, and the two ways to send them: JSON lines, and BSER. File names aren't always UTF-8, so
//! strings are bytes.

use std::io::{self, BufRead, Read};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Real(f64),
    /// Known to be UTF-8, which BSER 2 tells apart.
    Text(String),
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}
impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}
impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}
impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}
impl<T: Into<Self>> From<Vec<T>> for Value {
    fn from(values: Vec<T>) -> Self {
        Self::Array(values.into_iter().map(Into::into).collect())
    }
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn set(&mut self, key: &str, value: impl Into<Self>) {
        let Self::Object(entries) = self else {
            panic!("not an object")
        };
        entries.retain(|(k, _)| k != key);
        entries.push((key.into(), value.into()));
    }

    pub fn bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Text(text) => Some(text.as_bytes()),
            Self::Bytes(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub fn text(&self) -> Option<String> {
        self.bytes()
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
    }

    pub fn int(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            _ => None,
        }
    }

    pub fn array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }

    pub fn is_true(&self) -> bool {
        matches!(self, Self::Bool(true)) || matches!(self, Self::Int(n) if *n != 0)
    }

    pub fn from_json(json: serde_json::Value) -> Self {
        match json {
            serde_json::Value::Null => Self::Null,
            serde_json::Value::Bool(value) => Self::Bool(value),
            serde_json::Value::Number(number) => number
                .as_i64()
                .map_or_else(|| Self::Real(number.as_f64().unwrap_or(0.0)), Self::Int),
            serde_json::Value::String(text) => Self::Text(text),
            serde_json::Value::Array(values) => {
                Self::Array(values.into_iter().map(Self::from_json).collect())
            }
            serde_json::Value::Object(entries) => Self::Object(
                entries
                    .into_iter()
                    .map(|(k, v)| (k, Self::from_json(v)))
                    .collect(),
            ),
        }
    }

    pub fn write_json(&self, out: &mut Vec<u8>) {
        match self {
            Self::Null => out.extend(b"null"),
            Self::Bool(value) => out.extend(value.to_string().bytes()),
            Self::Int(value) => out.extend(value.to_string().bytes()),
            Self::Real(value) => out.extend(format!("{value:?}").bytes()),
            Self::Text(text) => write_string(text.as_bytes(), out),
            Self::Bytes(bytes) => write_string(bytes, out),
            Self::Array(values) => {
                out.push(b'[');
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    value.write_json(out);
                }
                out.push(b']');
            }
            Self::Object(entries) => {
                out.push(b'{');
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    write_string(key.as_bytes(), out);
                    out.push(b':');
                    value.write_json(out);
                }
                out.push(b'}');
            }
        }
    }

    fn write_bser(&self, version: u8, out: &mut Vec<u8>) {
        match self {
            Self::Null => out.push(0x0a),
            Self::Bool(value) => out.push(if *value { 0x08 } else { 0x09 }),
            Self::Int(value) => write_int(*value, out),
            Self::Real(value) => {
                out.push(0x07);
                out.extend(value.to_ne_bytes());
            }
            Self::Text(text) => {
                out.push(if version == 2 { 0x0d } else { 0x02 });
                write_int(text.len() as i64, out);
                out.extend(text.bytes());
            }
            Self::Bytes(bytes) => {
                out.push(0x02);
                write_int(bytes.len() as i64, out);
                out.extend(bytes);
            }
            Self::Array(values) => {
                out.push(0x00);
                write_int(values.len() as i64, out);
                values
                    .iter()
                    .for_each(|value| value.write_bser(version, out));
            }
            Self::Object(entries) => {
                out.push(0x01);
                write_int(entries.len() as i64, out);
                for (key, value) in entries {
                    out.push(0x02);
                    write_int(key.len() as i64, out);
                    out.extend(key.bytes());
                    value.write_bser(version, out);
                }
            }
        }
    }
}

fn write_string(bytes: &[u8], out: &mut Vec<u8>) {
    out.push(b'"');
    for byte in bytes {
        match byte {
            b'"' => out.extend(b"\\\""),
            b'\\' => out.extend(b"\\\\"),
            b'\n' => out.extend(b"\\n"),
            b'\t' => out.extend(b"\\t"),
            b'\r' => out.extend(b"\\r"),
            0..0x20 => out.extend(format!("\\u{byte:04x}").bytes()),
            _ => out.push(*byte),
        }
    }
    out.push(b'"');
}

fn write_int(value: i64, out: &mut Vec<u8>) {
    if let Ok(value) = i8::try_from(value) {
        out.push(0x03);
        out.extend(value.to_ne_bytes());
    } else if let Ok(value) = i16::try_from(value) {
        out.push(0x04);
        out.extend(value.to_ne_bytes());
    } else if let Ok(value) = i32::try_from(value) {
        out.push(0x05);
        out.extend(value.to_ne_bytes());
    } else {
        out.push(0x06);
        out.extend(value.to_ne_bytes());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Json,
    Bser1,
    Bser2 { capabilities: u32 },
}

impl Encoding {
    pub fn encode(self, value: &Value) -> Vec<u8> {
        let mut body = vec![];
        match self {
            Self::Json => {
                value.write_json(&mut body);
                body.push(b'\n');
                body
            }
            Self::Bser1 => {
                value.write_bser(1, &mut body);
                let mut out = vec![0, 1];
                write_int(body.len() as i64, &mut out);
                out.extend(body);
                out
            }
            Self::Bser2 { capabilities } => {
                value.write_bser(2, &mut body);
                let mut out = vec![0, 2];
                out.extend(capabilities.to_ne_bytes());
                write_int(body.len() as i64, &mut out);
                out.extend(body);
                out
            }
        }
    }
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

/// Reads one message, or `None` at the end.
pub fn read(input: &mut impl BufRead) -> io::Result<Option<(Encoding, Value)>> {
    let first = loop {
        match input.fill_buf()?.first() {
            None => return Ok(None),
            Some(b'\n' | b'\r' | b' ') => input.consume(1),
            Some(byte) => break *byte,
        }
    };
    if first != 0 {
        let mut stream = serde_json::Deserializer::from_reader(&mut *input).into_iter();
        return match stream.next() {
            Some(Ok(json)) => Ok(Some((Encoding::Json, Value::from_json(json)))),
            Some(Err(error)) if error.is_io() => Err(error.into()),
            Some(Err(error)) => Err(invalid(&error.to_string())),
            None => Ok(None),
        };
    }
    let mut magic = [0; 2];
    input.read_exact(&mut magic)?;
    let encoding = match magic[1] {
        1 => Encoding::Bser1,
        2 => {
            let mut capabilities = [0; 4];
            input.read_exact(&mut capabilities)?;
            Encoding::Bser2 {
                capabilities: u32::from_ne_bytes(capabilities) & 1,
            }
        }
        _ => return Err(invalid("unknown encoding")),
    };
    let mut marker = [0];
    input.read_exact(&mut marker)?;
    let size = match marker[0] {
        3 => 1,
        4 => 2,
        5 => 4,
        6 => 8,
        _ => return Err(invalid("expected a length")),
    };
    let mut bytes = vec![marker[0]];
    input.take(size).read_to_end(&mut bytes)?;
    let length = Reader(&bytes).int()?;
    let mut body = vec![];
    input.take(length as u64).read_to_end(&mut body)?;
    Ok(Some((encoding, Reader(&body).value()?)))
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take(&mut self, count: usize) -> io::Result<&[u8]> {
        if self.0.len() < count {
            return Err(invalid("the message is too short"));
        }
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        Ok(taken)
    }

    fn int(&mut self) -> io::Result<i64> {
        Ok(match self.take(1)?[0] {
            3 => i8::from_ne_bytes(self.take(1)?.try_into().unwrap()).into(),
            4 => i16::from_ne_bytes(self.take(2)?.try_into().unwrap()).into(),
            5 => i32::from_ne_bytes(self.take(4)?.try_into().unwrap()).into(),
            6 => i64::from_ne_bytes(self.take(8)?.try_into().unwrap()),
            _ => return Err(invalid("expected an integer")),
        })
    }

    fn length(&mut self) -> io::Result<usize> {
        self.int()?
            .try_into()
            .map_err(|_| invalid("a negative length"))
    }

    fn string(&mut self) -> io::Result<Vec<u8>> {
        let length = self.length()?;
        Ok(self.take(length)?.to_vec())
    }

    fn value(&mut self) -> io::Result<Value> {
        Ok(
            match self
                .0
                .first()
                .ok_or_else(|| invalid("the message is too short"))?
            {
                0x00 => {
                    self.take(1)?;
                    Value::Array(
                        (0..self.length()?)
                            .map(|_| self.value())
                            .collect::<Result<_, _>>()?,
                    )
                }
                0x01 => {
                    self.take(1)?;
                    let mut entries = vec![];
                    for _ in 0..self.length()? {
                        let key = self
                            .value()?
                            .text()
                            .ok_or_else(|| invalid("a key isn't a string"))?;
                        entries.push((key, self.value()?));
                    }
                    Value::Object(entries)
                }
                0x02 => {
                    self.take(1)?;
                    Value::Bytes(self.string()?)
                }
                0x03..=0x06 => Value::Int(self.int()?),
                0x07 => {
                    self.take(1)?;
                    Value::Real(f64::from_ne_bytes(self.take(8)?.try_into().unwrap()))
                }
                0x08 => self.take(1).map(|_| Value::Bool(true))?,
                0x09 => self.take(1).map(|_| Value::Bool(false))?,
                0x0a => self.take(1).map(|_| Value::Null)?,
                0x0d => {
                    self.take(1)?;
                    Value::Text(String::from_utf8_lossy(&self.string()?).into_owned())
                }
                _ => return Err(invalid("an unknown type")),
            },
        )
    }
}
