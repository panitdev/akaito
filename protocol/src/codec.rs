use std::{fmt, io};

use serde::{
    Deserialize, Serialize,
    de::{self, DeserializeOwned, DeserializeSeed, MapAccess, SeqAccess, Visitor},
};
use serde_json::value::RawValue;

use crate::{Client, ErrorCode, MAX_FRAME_BYTES, Server, VERSION};

/// Never surface an underlying serde error. Its text can contain input data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    InvalidInput,
    UnsupportedVersion,
    TooLarge,
}

impl From<WireError> for ErrorCode {
    fn from(error: WireError) -> Self {
        match error {
            WireError::InvalidInput => Self::InvalidInput,
            WireError::UnsupportedVersion => Self::UnsupportedVersion,
            WireError::TooLarge => Self::TooLarge,
        }
    }
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidInput => "invalid_input",
            Self::UnsupportedVersion => "unsupported_version",
            Self::TooLarge => "too_large",
        })
    }
}

impl std::error::Error for WireError {}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope<T> {
    v: u32,
    message: T,
}

impl Client {
    pub fn encode(&self) -> Result<String, WireError> {
        self.validate()?;
        encode(self)
    }

    pub fn decode(input: &str) -> Result<Self, WireError> {
        let message: Self = decode(input)?;
        message.validate()?;
        Ok(message)
    }
}

impl Server {
    pub fn encode(&self) -> Result<String, WireError> {
        self.validate()?;
        encode(self)
    }

    pub fn decode(input: &str) -> Result<Self, WireError> {
        let message: Self = decode(input)?;
        message.validate()?;
        Ok(message)
    }
}

// Bound the actual bytes on the wire, including JSON string escaping.
struct Frame(Vec<u8>);

impl io::Write for Frame {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_FRAME_BYTES - self.0.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn encode(message: &impl Serialize) -> Result<String, WireError> {
    let mut frame = Frame(Vec::new());
    serde_json::to_writer(
        &mut frame,
        &Envelope {
            v: VERSION,
            message,
        },
    )
    .map_err(|_| WireError::TooLarge)?;
    String::from_utf8(frame.0).map_err(|_| WireError::InvalidInput)
}

fn decode<T: DeserializeOwned>(input: &str) -> Result<T, WireError> {
    if input.len() > MAX_FRAME_BYTES {
        return Err(WireError::TooLarge);
    }
    if !input.trim_start().starts_with('{') {
        return Err(WireError::InvalidInput);
    }
    let envelope: Envelope<&RawValue> =
        serde_json::from_str(input).map_err(|_| WireError::InvalidInput)?;
    if envelope.v != VERSION {
        return Err(WireError::UnsupportedVersion);
    }
    let json = envelope.message.get();
    // The largest valid shape is synced with 128 four-field cursor objects.
    let mut remaining = 1024;
    Check {
        shape: Shape::Object,
        remaining: &mut remaining,
    }
    .deserialize(&mut serde_json::Deserializer::from_str(json))
    .map_err(|_| WireError::InvalidInput)?;
    serde_json::from_str(json).map_err(|_| WireError::InvalidInput)
}

// Internally tagged enums buffer arbitrary input before dispatch. Check the
// value count first, and prevent serde from accepting structs as positional
// arrays or enum strings as single-key maps. Never merge duplicate keys.
enum Shape {
    Tag,
    Object,
    Objects,
    Scalars,
    Scalar,
}

struct Check<'a> {
    shape: Shape,
    remaining: &'a mut usize,
}

impl<'de> DeserializeSeed<'de> for Check<'_> {
    type Value = ();

    fn deserialize<D: de::Deserializer<'de>>(self, input: D) -> Result<(), D::Error> {
        if *self.remaining == 0 {
            return Err(de::Error::custom("too many values"));
        }
        *self.remaining -= 1;
        // Nested tags would otherwise accept numeric variant indices.
        if matches!(self.shape, Shape::Tag) {
            return String::deserialize(input).map(drop);
        }
        if matches!(self.shape, Shape::Scalar) {
            let raw = <&RawValue>::deserialize(input)?;
            if raw.get().starts_with(['[', '{']) {
                return Err(de::Error::custom("expected a scalar"));
            }
            return Ok(());
        }
        input.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Check<'_> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a protocol object or list")
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
        // can_steer is a flag on turn_started and a list on poll.
        Ok(())
    }

    fn visit_unit<E: de::Error>(self) -> Result<(), E> {
        // The typed decoder decides which object fields are nullable.
        Ok(())
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        if !matches!(self.shape, Shape::Object) {
            return Err(de::Error::custom("unexpected object"));
        }
        while let Some(key) = map.next_key::<String>()? {
            let shape = match key.as_str() {
                "type" => Shape::Tag,
                "event" | "job" | "issue" | "checkout" => Shape::Object,
                "local" | "runs" | "recent" | "notices" => Shape::Objects,
                "token" | "secret" | "runtimes" | "can_steer" => Shape::Scalars,
                _ => Shape::Scalar,
            };
            map.next_value_seed(Check {
                shape,
                remaining: self.remaining,
            })?;
        }
        Ok(())
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<(), S::Error> {
        loop {
            let shape = match self.shape {
                Shape::Objects => Shape::Object,
                Shape::Scalars => Shape::Scalar,
                _ => return Err(de::Error::custom("unexpected list")),
            };
            if seq
                .next_element_seed(Check {
                    shape,
                    remaining: self.remaining,
                })?
                .is_none()
            {
                return Ok(());
            }
        }
    }
}
