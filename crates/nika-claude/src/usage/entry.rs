//! One line as the numbers of an assistant entry. Only the fields below are built: the parser
//! passes over every other one, so no other text of the line is kept.

use std::fmt;
use std::marker::PhantomData;

use nika_kernel::ids::ModelId;
use serde::de::value::MapAccessDeserializer;
use serde::de::{IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use super::{Tokens, UsageEntry};
use crate::dates::iso_ms;

/// The most one token number can be: more is no count.
const NUMBER_MAX: u64 = 1_000_000_000_000;
/// The most bytes of a message id that is compared.
const ID_MAX: usize = 128;
const HOUR_MS: u64 = 3_600_000;

/// A `T` read from an object only: the derived reader of a struct would also take an array of
/// its values in their order.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        from.deserialize_map(Keys(PhantomData))
    }
}

struct Keys<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for Keys<T> {
    type Value = Object<T>;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        T::deserialize(MapAccessDeserializer::new(map)).map(Object)
    }
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    timestamp: String,
    message: Object<Message>,
}

/// A message id that can be compared: a text of 1 to 128 bytes. An id in any other form is
/// passed over without being built, so that it does not lose the numbers.
#[derive(Default)]
struct Id(Option<String>);

impl<'de> Deserialize<'de> for Id {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        from.deserialize_any(AnyId)
    }
}

struct AnyId;

impl<'de> Visitor<'de> for AnyId {
    type Value = Id;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("any value")
    }

    fn visit_str<E>(self, id: &str) -> Result<Id, E> {
        let fits = !id.is_empty() && id.len() <= ID_MAX;
        Ok(Id(fits.then(|| id.to_owned())))
    }

    fn visit_bool<E>(self, _: bool) -> Result<Id, E> {
        Ok(Id::default())
    }

    fn visit_i64<E>(self, _: i64) -> Result<Id, E> {
        Ok(Id::default())
    }

    fn visit_u64<E>(self, _: u64) -> Result<Id, E> {
        Ok(Id::default())
    }

    fn visit_f64<E>(self, _: f64) -> Result<Id, E> {
        Ok(Id::default())
    }

    /// `null`.
    fn visit_unit<E>(self) -> Result<Id, E> {
        Ok(Id::default())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, values: A) -> Result<Id, A::Error> {
        IgnoredAny.visit_seq(values).map(|_| Id::default())
    }

    fn visit_map<A: MapAccess<'de>>(self, values: A) -> Result<Id, A::Error> {
        IgnoredAny.visit_map(values).map(|_| Id::default())
    }
}

#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    id: Id,
    model: String,
    usage: Object<Counts>,
}

/// The four numbers. An absent or null one counts as 0; one that is no whole number from 0 on
/// fails the line.
#[derive(Deserialize)]
struct Counts {
    #[serde(rename = "input_tokens")]
    input: Option<u64>,
    #[serde(rename = "output_tokens")]
    output: Option<u64>,
    #[serde(rename = "cache_read_input_tokens")]
    cache_read: Option<u64>,
    #[serde(rename = "cache_creation_input_tokens")]
    cache_write: Option<u64>,
}

impl Counts {
    /// The numbers, when each is in its range and one is above 0.
    fn tokens(&self) -> Option<Tokens> {
        let count = |number: Option<u64>| {
            let number = number.unwrap_or(0);
            (number <= NUMBER_MAX).then_some(number)
        };
        let tokens = Tokens {
            input: count(self.input)?,
            output: count(self.output)?,
            cache_read: count(self.cache_read)?,
            cache_write: count(self.cache_write)?,
        };
        (tokens != Tokens::default()).then_some(tokens)
    }
}

/// The message id and the numbers of `line`, when it is an assistant entry that has them all.
pub(super) fn parse(line: &[u8]) -> Option<(Option<String>, UsageEntry)> {
    let Object(line): Object<Line> = serde_json::from_slice(line).ok()?;
    if line.kind != "assistant" {
        return None;
    }
    let message = line.message.0;
    let entry = UsageEntry {
        hour: iso_ms(&line.timestamp)? / HOUR_MS,
        model: ModelId::parse(&message.model).ok()?,
        tokens: message.usage.0.tokens()?,
    };
    Some((message.id.0, entry))
}
