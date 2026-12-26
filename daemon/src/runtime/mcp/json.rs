//! Reject duplicate keys, including escaped spellings and nested metadata,
//! before dispatch. Bound node count independently of packet size.

use std::{fmt, io};

use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

pub(super) fn decode(input: &[u8]) -> serde_json::Result<Value> {
    decode_with_limit(input, 1_024)
}

pub(in crate::runtime) fn decode_with_limit(
    input: &[u8],
    mut remaining: usize,
) -> serde_json::Result<Value> {
    let mut deserializer = serde_json::Deserializer::from_slice(input);
    let value = Json(&mut remaining, 32).deserialize(&mut deserializer)?;
    deserializer.end()?;
    Ok(value)
}

struct Json<'a>(&'a mut usize, u8);

impl<'de> DeserializeSeed<'de> for Json<'_> {
    type Value = Value;

    fn deserialize<D: de::Deserializer<'de>>(self, input: D) -> Result<Value, D::Error> {
        if *self.0 == 0 || self.1 == 0 {
            return Err(de::Error::custom("too many values"));
        }
        *self.0 -= 1;
        input.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Json<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON with unique keys")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Value, M::Error> {
        let mut values = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if values.contains_key(&key) {
                return Err(de::Error::custom("duplicate key"));
            }
            values.insert(key, map.next_value_seed(Json(self.0, self.1 - 1))?);
        }
        Ok(Value::Object(values))
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut sequence: S) -> Result<Value, S::Error> {
        let mut values = Vec::new();
        while let Some(value) = sequence.next_element_seed(Json(self.0, self.1 - 1))? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E: de::Error>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E: de::Error>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E: de::Error>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_bool<E: de::Error>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
}

// Stop at the wire limit even when JSON escaping expands a tool result.
pub(in crate::runtime) fn encode(value: &Value, limit: usize) -> io::Result<Vec<u8>> {
    struct Packet(Vec<u8>, usize);

    impl io::Write for Packet {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if bytes.len() > self.1 - self.0.len() {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut packet = Packet(Vec::new(), limit);
    serde_json::to_writer(&mut packet, value)?;
    Ok(packet.0)
}
