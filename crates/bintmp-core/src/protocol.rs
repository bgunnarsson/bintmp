//! Every message the unit knows, by the names its firmware gives them.
//!
//! `message.rs` spells out the ones bintmp leans on. The rest go through here: JSON in,
//! JSON out, checked against `protocol.json`, which check-firmware.py takes from
//! Fender's firmware image.

use std::{collections::BTreeMap, sync::LazyLock};

use serde_json::{Map, Value, json};

use crate::{
    Result, invalid,
    wire::{self, Fields, Message, inflate},
};

const ROOT: &str = "FenderMessageTMS";

/// Fields that say nothing. The firmware spells the last one both ways.
const FILLERS: [&str; 5] = [
    "dummy",
    "placeHolder",
    "placeholder",
    "originatorId",
    "request",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub number: u32,
    pub name: String,
    pub kind: String,
    pub repeated: bool,
}

impl Field {
    fn is_filler(&self) -> bool {
        FILLERS.contains(&self.name.as_str())
    }
}

static MESSAGES: LazyLock<BTreeMap<String, Vec<Field>>> = LazyLock::new(|| {
    let table: BTreeMap<String, BTreeMap<u32, String>> =
        serde_json::from_str(include_str!("../data/protocol.json"))
            .expect("protocol.json is valid");
    table
        .into_iter()
        .map(|(message, fields)| {
            let fields = fields
                .into_iter()
                .map(|(number, field)| {
                    let (name, kind) = field.split_once(' ').expect("a field has a name and type");
                    Field {
                        number,
                        name: name.to_owned(),
                        kind: kind.trim_end_matches("[]").to_owned(),
                        repeated: kind.ends_with("[]"),
                    }
                })
                .collect();
            (message, fields)
        })
        .collect()
});

fn fields_of(message: &str) -> &'static [Field] {
    MESSAGES.get(message).map_or(&[], Vec::as_slice)
}

/// Where a named message sits: its category's number, and its own field there.
fn find(name: &str) -> Option<(u32, &'static Field)> {
    fields_of(ROOT).iter().find_map(|category| {
        let field = fields_of(&category.kind).iter().find(|f| f.name == name)?;
        Some((category.number, field))
    })
}

/// What has to be given with a message, or `None` when there is no such message.
pub fn takes(name: &str) -> Option<Vec<&'static Field>> {
    let (_, field) = find(name)?;
    let fields = fields_of(&field.kind).iter();
    Some(fields.filter(|f| !f.is_filler()).collect())
}

/// A whole message, ready to send. Every field has to be given: the unit reads one that
/// is left out as zero, and ignores a message that is empty.
pub fn encode(name: &str, values: &Map<String, Value>) -> Result<Vec<u8>> {
    let Some((category, field)) = find(name) else {
        return invalid(format!("The unit has no message {name}."));
    };
    let body = Message::new().message(field.number, encode_fields(name, &field.kind, values)?);
    Ok(Message::new().message(category, body).into_bytes())
}

fn encode_fields(at: &str, message: &str, values: &Map<String, Value>) -> Result<Message> {
    let fields = fields_of(message);
    if let Some(unknown) = values.keys().find(|k| fields.iter().all(|f| f.name != **k)) {
        let names: Vec<_> = fields.iter().filter(|f| !f.is_filler()).collect();
        let names: Vec<_> = names.iter().map(|f| f.name.as_str()).collect();
        return invalid(format!(
            "{at} has no {unknown}. It takes: {}.",
            names.join(", ")
        ));
    }
    let mut body = Message::new();
    for field in fields {
        let at = format!("{at} {}", field.name);
        match values.get(&field.name) {
            Some(Value::Array(items)) if field.repeated => {
                for item in items {
                    body = encode_field(body, &at, field, item)?;
                }
            }
            Some(value) => body = encode_field(body, &at, field, value)?,
            None if field.is_filler() => body = body.uint(field.number, 1),
            None => return invalid(format!("{at} is missing.")),
        }
    }
    Ok(body)
}

fn encode_field(body: Message, at: &str, field: &Field, value: &Value) -> Result<Message> {
    let wrong = || invalid(format!("{at} takes a {}, not {value}.", field.kind));
    let number = field.number;
    Ok(match (field.kind.as_str(), value) {
        ("bool", Value::Bool(on)) => body.uint(number, (*on).into()),
        ("string", Value::String(text)) => body.string(number, text),
        ("float", Value::Number(n)) => match n.as_f64().map(|n| n as f32) {
            Some(n) if n.is_finite() => body.float(number, n),
            _ => return wrong(),
        },
        ("uint32", Value::Number(n)) => match n.as_u64().and_then(|n| u32::try_from(n).ok()) {
            Some(n) => body.uint(number, n.into()),
            None => return wrong(),
        },
        (kind @ ("int32" | "sint32"), Value::Number(n)) => {
            let Some(n) = n.as_i64().and_then(|n| i32::try_from(n).ok()) else {
                return wrong();
            };
            let zigzag = (n << 1) ^ (n >> 31);
            match kind {
                "sint32" => body.uint(number, (zigzag as u32).into()),
                _ => body.uint(number, i64::from(n) as u64),
            }
        }
        (kind, value) if MESSAGES.contains_key(kind) => {
            let inner = match value {
                Value::Object(values) => encode_fields(at, kind, values)?,
                value => {
                    encode_fields(at, kind, &Map::from_iter([("value".into(), value.clone())]))?
                }
            };
            body.message(number, inner)
        }
        _ => return wrong(),
    })
}

/// The name and content of anything the unit says.
pub fn decode(body: &[u8]) -> Option<(&'static str, Value)> {
    let top = Fields::parse(body)?;
    let (category, inner) = top.iter().find_map(|(number, value)| {
        let category = fields_of(ROOT).iter().find(|f| f.number == number)?;
        match value {
            wire::Value::Bytes(inner) => Some((category, inner)),
            _ => None,
        }
    })?;
    let inner = Fields::parse(inner)?;
    let (number, value) = inner.iter().next()?;
    let field = fields_of(&category.kind)
        .iter()
        .find(|f| f.number == number)?;
    let wire::Value::Bytes(value) = value else {
        return None;
    };
    Some((&field.name, decode_fields(&field.kind, value)?))
}

fn decode_fields(message: &str, body: &[u8]) -> Option<Value> {
    let parsed = Fields::parse(body)?;
    let fields: Vec<_> = fields_of(message)
        .iter()
        .filter(|f| !f.is_filler())
        .collect();
    let mut values = Map::new();
    for field in &fields {
        let mut found = parsed
            .iter()
            .filter(|(number, _)| *number == field.number)
            .map(|(_, value)| decode_field(&field.kind, value));
        let value = if field.repeated {
            Value::Array(found.collect::<Option<_>>()?)
        } else {
            match found.next() {
                Some(value) => value?,
                None => absent(&field.kind),
            }
        };
        values.insert(field.name.clone(), value);
    }
    // Most settings are a message of their own around one value.
    match &fields[..] {
        [only] if only.name == "value" => values.remove("value"),
        _ => Some(Value::Object(values)),
    }
}

fn decode_field(kind: &str, value: wire::Value) -> Option<Value> {
    Some(match (kind, value) {
        ("bool", wire::Value::Uint(v)) => json!(v != 0),
        ("int32", wire::Value::Uint(v)) => json!(v as i32),
        ("sint32", wire::Value::Uint(v)) => json!((v as u32 >> 1) as i32 ^ -(v as i32 & 1)),
        (_, wire::Value::Uint(v)) => json!(v),
        (_, wire::Value::Double(v)) => json!(v),
        // Through text, so that 0.3 does not read as 0.30000001192092896.
        (_, wire::Value::Float(v)) => json!(v.to_string().parse::<f64>().ok()?),
        ("string", wire::Value::Bytes(v)) => json!(String::from_utf8_lossy(v)),
        ("bytes", wire::Value::Bytes(v)) => inflate(v)
            .and_then(|json| serde_json::from_slice(&json).ok())
            .unwrap_or_else(|| json!(format!("{} bytes", v.len()))),
        (message, wire::Value::Bytes(v)) => decode_fields(message, v)?,
    })
}

/// Protobuf leaves out a zero, and a message that was not set.
fn absent(kind: &str) -> Value {
    match kind {
        "bool" => json!(false),
        "string" => json!(""),
        "bytes" => Value::Null,
        "float" => json!(0.0),
        message if MESSAGES.contains_key(message) => Value::Null,
        _ => json!(0),
    }
}

/// A message with nothing set in it, down to the messages it holds.
pub(crate) fn blank(name: &str) -> Option<Value> {
    fn fill(message: &str) -> Value {
        let filled = fields_of(message).iter().filter(|f| !f.is_filler());
        filled
            .map(|field| {
                let value = match field.kind.as_str() {
                    _ if field.repeated => json!([]),
                    message if MESSAGES.contains_key(message) => fill(message),
                    kind => absent(kind),
                };
                (field.name.clone(), value)
            })
            .collect::<Map<_, _>>()
            .into()
    }
    find(name).map(|(_, field)| fill(&field.kind))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message;

    fn values(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn it_writes_what_message_rs_does() {
        let sent = [
            (
                encode("loadScene", &values(json!({ "sceneSlot": 0 }))),
                message::load_scene(0),
            ),
            (
                encode("tapTempoBpm", &values(json!({ "value": 120 }))),
                message::tempo(120.0),
            ),
            (encode("connectionRequest", &Map::new()), message::connect()),
        ];
        for (ours, theirs) in sent {
            assert_eq!(ours.unwrap(), theirs);
        }
    }

    #[test]
    fn a_wrong_field_is_refused_by_name() {
        for (given, complaint) in [
            (json!({}), "songSlot is missing"),
            (json!({ "songSlot": -1, "songName": "x" }), "takes a uint32"),
            (json!({ "songSlot": 1, "name": "x" }), "has no name"),
        ] {
            let error = encode("renameSong", &values(given)).unwrap_err();
            assert!(error.to_string().contains(complaint), "{error}");
        }
    }

    #[test]
    fn negative_numbers_survive() {
        for value in [-12, 0, 7, i32::MIN, i32::MAX] {
            let sent = encode("micInputGain", &values(json!({ "value": value }))).unwrap();
            assert_eq!(decode(&sent), Some(("micInputGain", json!(value))));
            let sent = encode(
                "requestNextEmptyPresetSlot",
                &values(json!({ "afterSlot": value })),
            );
            let read = decode(&sent.unwrap()).unwrap().1;
            assert_eq!(read, json!({ "afterSlot": value }));
        }
    }

    #[test]
    fn a_list_and_a_nested_setting_read_back() {
        let list = json!({ "record": [
            { "songName": "One", "songNotes": "", "songBpmActive": true, "songBpm": 98 },
            { "songName": "Two", "songNotes": "Capo 2", "songBpmActive": false, "songBpm": 0 },
        ] });
        let sent = encode("songListResponse", &values(list.clone())).unwrap();
        assert_eq!(decode(&sent), Some(("songListResponse", list)));

        let mut settings = blank("usbSettingsResponse").unwrap();
        settings["sampleRate"] = json!(3);
        let sent = encode("usbSettingsResponse", &values(settings)).unwrap();
        let read = decode(&sent).unwrap().1;
        assert_eq!(read, json!({ "reampModeActive": false, "sampleRate": 3 }));
    }
}
