//! The messages bintmp sends and the ones it understands.
//!
//! Top level: 2 preset, 3 settings, 4 connection, and 10 the batch status. A batch
//! status of 1 or 2 queues a request until a 3 arrives, and none answers it at once.
//! Writes never carry one.

use serde_json::Value;

use crate::wire::{Fields, Message, inflate};

pub(crate) const PRESET: u32 = 2;
pub(crate) const SETTINGS: u32 = 3;
pub(crate) const CONNECTION: u32 = 4;
const USER_IR: u32 = 13;

/// Answers the whole queue, this request included.
pub const DRAIN: u64 = 3;

/// The scene slot that means the preset itself, whether or not it has scenes.
pub const BASE_SCENE: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bank {
    User,
    Factory,
}

impl Bank {
    /// The list a preset is read from, and the tab it is loaded on: the same number.
    fn wire(self) -> u64 {
        match self {
            Bank::User => 1,
            Bank::Factory => 4,
        }
    }

    fn from_wire(value: u64) -> Option<Self> {
        match value {
            0 | 1 => Some(Bank::User),
            4 => Some(Bank::Factory),
            _ => None,
        }
    }
}

/// The song a preset was loaded from. Everything counts from 1, and 0 is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SongPlace {
    pub song: u32,
    pub setlist: u32,
    /// The song's place in the setlist.
    pub place: u32,
}

/// The tab a preset is loaded on when a song plays it.
const SONGS: u64 = 5;

pub(crate) fn message(top: u32, inner: u32, fields: Message) -> Vec<u8> {
    Message::new()
        .message(top, Message::new().message(inner, fields))
        .into_bytes()
}

fn request(top: u32, inner: u32, value: u64, batch: Option<u64>) -> Vec<u8> {
    let sent = Message::new().message(
        top,
        Message::new().message(inner, Message::new().uint(1, value)),
    );
    match batch {
        Some(batch) => sent.uint(10, batch),
        None => sent,
    }
    .into_bytes()
}

pub fn connect() -> Vec<u8> {
    request(CONNECTION, 1, 1, None)
}

pub fn heartbeat() -> Vec<u8> {
    request(CONNECTION, 4, 1, None)
}

pub fn firmware() -> Vec<u8> {
    request(SETTINGS, 1, 1, None)
}

pub fn footswitch_settings() -> Vec<u8> {
    request(SETTINGS, 47, 1, None)
}

pub fn preset_list(bank: Bank, batch: u64) -> Vec<u8> {
    request(PRESET, 4, bank.wire(), Some(batch))
}

pub fn current_preset() -> Vec<u8> {
    request(PRESET, 1, 1, Some(DRAIN))
}

pub fn working_copy() -> Vec<u8> {
    request(PRESET, 2, 1, Some(DRAIN))
}

/// What Pro Control asks for between its connection request and the working copy. The
/// unit is only known to behave after the whole of it.
pub fn opening_requests() -> [Vec<u8>; 9] {
    [
        preset_list(Bank::User, 1),
        request(PRESET, 6, 1, Some(2)),
        preset_list(Bank::Factory, 2),
        request(PRESET, 4, 3, Some(2)),
        request(PRESET, 41, 1, Some(2)),
        request(PRESET, 1, 1, Some(2)),
        request(SETTINGS, 66, 1, Some(2)),
        request(USER_IR, 2, 1, Some(2)),
        firmware(),
    ]
}

/// A preset as it is stored, by its 1-based slot.
pub fn stored_preset(slot: u32) -> Vec<u8> {
    let fields = Message::new()
        .uint(1, Bank::User.wire())
        .uint(2, slot.into());
    message(PRESET, 8, fields)
}

pub fn load_preset(bank: Bank, slot: u32) -> Vec<u8> {
    let fields = Message::new().uint(1, bank.wire()).uint(6, slot.into());
    message(PRESET, 10, fields)
}

pub fn save_preset(slot: u32) -> Vec<u8> {
    message(PRESET, 14, Message::new().uint(1, slot.into()))
}

pub fn clear_preset(slot: u32) -> Vec<u8> {
    message(PRESET, 15, Message::new().uint(1, slot.into()))
}

pub fn rename_preset(name: &str) -> Vec<u8> {
    message(PRESET, 13, Message::new().string(1, name))
}

/// Takes a whole `.preset` file. The unit puts it in its lowest empty slot.
pub fn import_preset(file: &[u8]) -> Vec<u8> {
    let fields = Message::new().bytes(1, &crate::wire::deflate(file));
    message(PRESET, 117, fields)
}

pub fn preset_level(level: f32) -> Vec<u8> {
    message(PRESET, 76, Message::new().float(1, level))
}

pub fn tempo(bpm: f32) -> Vec<u8> {
    message(SETTINGS, 12, Message::new().float(1, bpm).uint(2, 1))
}

/// The slot is written even when it is zero: the unit ignores an empty message.
pub fn load_scene(slot: u32) -> Vec<u8> {
    message(PRESET, 101, Message::new().uint(1, slot.into()))
}

pub fn create_scene(name: &str) -> Vec<u8> {
    message(PRESET, 103, Message::new().string(1, name))
}

/// Make a scene that starts as another one is.
pub fn copy_scene(name: &str, slot: u32) -> Vec<u8> {
    message(
        PRESET,
        131,
        Message::new().string(1, name).uint(2, slot.into()),
    )
}

pub fn delete_scene(slot: u32) -> Vec<u8> {
    message(PRESET, 105, Message::new().uint(1, slot.into()))
}

pub fn rename_scene(slot: u32, name: &str) -> Vec<u8> {
    let fields = Message::new().uint(1, slot.into()).string(2, name);
    message(PRESET, 109, fields)
}

pub fn move_scene(from: u32, to: u32) -> Vec<u8> {
    let fields = Message::new().uint(1, from.into()).uint(2, to.into());
    message(PRESET, 128, fields)
}

pub fn set_scene_edit(group: &str, node: &str, on: bool) -> Vec<u8> {
    let fields = Message::new()
        .string(1, node)
        .string(2, group)
        .uint(3, on.into());
    message(PRESET, 107, fields)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Setting {
    Number(f32),
    /// A setting the unit keeps as a whole number. It ignores a float sent for one.
    Whole(i32),
    Switch(bool),
    Text(String),
}

pub fn set_parameter(group: &str, node: &str, parameter: &str, value: &Setting) -> Vec<u8> {
    let fields = Message::new()
        .string(1, group)
        .string(2, node)
        .string(3, parameter);
    let fields = match value {
        Setting::Number(v) => fields.float(5, *v),
        Setting::Whole(v) => fields.uint(4, i64::from(*v) as u64),
        Setting::Text(v) => fields.string(6, v),
        Setting::Switch(v) => fields.uint(7, (*v).into()),
    };
    message(PRESET, 12, fields)
}

/// `before` is the id of a node already in the group. Any other id aborts the unit's
/// audio server, so it has to come from a fresh working copy.
pub fn insert_node(group: &str, before: Option<&str>, model: &str) -> Vec<u8> {
    let fields = Message::new().string(1, group);
    let fields = match before {
        Some(node) => fields.string(2, node),
        None => fields,
    };
    message(PRESET, 34, fields.string(3, model))
}

pub fn replace_node(group: &str, node: &str, model: &str) -> Vec<u8> {
    let fields = Message::new()
        .string(1, group)
        .string(2, node)
        .string(3, model);
    message(PRESET, 39, fields)
}

pub fn remove_node(group: &str, node: &str) -> Vec<u8> {
    message(PRESET, 35, Message::new().string(1, group).string(2, node))
}

/// `before` is left out to put the block last.
pub fn move_node(from: &str, to: &str, node: &str, before: Option<&str>) -> Vec<u8> {
    let fields = Message::new().string(1, from).string(2, to).string(3, node);
    let fields = match before {
        Some(before) => fields.string(4, before),
        None => fields,
    };
    message(PRESET, 37, fields)
}

/// Swap a block for one the user has saved. `index` is its place under its model.
pub fn replace_with_saved(group: &str, node: &str, model: &str, index: u32) -> Vec<u8> {
    let fields = Message::new()
        .string(1, group)
        .string(2, node)
        .string(3, model)
        .uint(4, index.into());
    message(PRESET, 100, fields)
}

pub fn switch_template(template: &str) -> Vec<u8> {
    message(PRESET, 43, Message::new().string(1, template))
}

pub fn move_preset(from: u32, to: u32) -> Vec<u8> {
    let fields = Message::new().uint(1, from.into()).uint(2, to.into());
    message(PRESET, 16, fields)
}

/// `address` and `index` count from 0. An index past the last function adds one.
pub fn set_footswitch(address: u32, index: u32, function: &Value) -> Vec<u8> {
    let fields = Message::new()
        .uint(1, address.into())
        .uint(2, index.into())
        .string(3, &function.to_string())
        .uint(4, 0);
    message(PRESET, 54, fields)
}

pub fn clear_footswitch(address: u32, index: u32) -> Vec<u8> {
    let fields = Message::new().uint(1, address.into()).uint(2, index.into());
    message(PRESET, 55, fields)
}

pub fn add_expression(pedal: u32, function: &Value) -> Vec<u8> {
    let fields = Message::new()
        .uint(1, pedal.into())
        .string(2, &function.to_string());
    message(PRESET, 56, fields)
}

pub fn remove_expression(pedal: u32, index: u32) -> Vec<u8> {
    let fields = Message::new().uint(1, pedal.into()).uint(2, index.into());
    message(PRESET, 57, fields)
}

/// Load the preset on one of a song's footswitches, so that the song is current too.
pub fn load_song(song: u32, position: u32, preset: u32) -> Vec<u8> {
    let fields = Message::new()
        .uint(1, SONGS)
        .uint(4, song.into())
        .uint(5, position.into())
        .uint(6, preset.into());
    message(PRESET, 10, fields)
}

/// Something the unit said, in answer or on its own.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Connected,
    /// 0 means the session is closed, 1 that one was already open.
    ConnectionError(u64),
    Firmware(String),
    /// Whether a scene change throws unsaved edits away.
    ScenesDiscardEdits(bool),
    PresetList(Bank, Vec<String>),
    /// What the unit is playing, unsaved edits included.
    WorkingCopy(Value),
    /// A stored preset, as the exact JSON it is stored as.
    StoredPreset {
        slot: u32,
        json: Vec<u8>,
    },
    PresetLoaded {
        bank: Option<Bank>,
        slot: u32,
        song: Option<SongPlace>,
    },
    PresetInfo {
        name: String,
        dirty: bool,
    },
    PresetSaved,
    SceneLoaded(u32),
    SceneCreated,
    SceneEditSet,
    NodeInserted,
    NodeReplaced,
    NodeRemoved,
    PresetError(u64),
}

impl Event {
    pub fn decode(body: &[u8]) -> Option<Self> {
        let top = Fields::parse(body)?;
        if let Some(preset) = top.message(PRESET) {
            return Self::preset(&preset);
        }
        if let Some(settings) = top.message(SETTINGS) {
            if let Some(firmware) = settings.message(2) {
                return firmware.string(1).map(Event::Firmware);
            }
            let behaviour = settings.message(48)?.message(12);
            return Some(Event::ScenesDiscardEdits(
                behaviour.is_some_and(|b| b.uint(1) == 1),
            ));
        }
        let connection = top.message(CONNECTION)?;
        if connection.message(2).is_some() {
            return Some(Event::Connected);
        }
        let error = connection.message(3)?;
        Some(Event::ConnectionError(error.uint(1)))
    }

    fn preset(preset: &Fields) -> Option<Self> {
        let (field, body) = preset.iter().find_map(|(field, value)| match value {
            crate::wire::Value::Bytes(body) => Some((field, body)),
            _ => None,
        })?;
        let fields = Fields::parse(body)?;
        Some(match field {
            3 => {
                let json = inflate(fields.bytes(1)?)?;
                Event::WorkingCopy(serde_json::from_slice(&json).ok()?)
            }
            5 => {
                let names = fields
                    .all(2)
                    .map(|row| Some(Fields::parse(row)?.string(1).unwrap_or_default()))
                    .collect::<Option<_>>()?;
                Event::PresetList(Bank::from_wire(fields.uint(1))?, names)
            }
            9 => Event::StoredPreset {
                slot: fields.uint(2) as u32,
                json: fields.bytes(3)?.to_vec(),
            },
            11 => Event::PresetLoaded {
                bank: match fields.uint(1) {
                    // A song plays a user preset.
                    SONGS => Some(Bank::User),
                    tab => Bank::from_wire(tab),
                },
                slot: fields.uint(6) as u32,
                song: (fields.uint(4) != 0).then(|| SongPlace {
                    song: fields.uint(4) as u32,
                    setlist: fields.uint(2) as u32,
                    place: fields.uint(3) as u32,
                }),
            },
            22 => Event::PresetInfo {
                name: fields.string(1).unwrap_or_default(),
                dirty: fields.uint(2) != 0,
            },
            25 => Event::PresetSaved,
            33 => Event::NodeInserted,
            36 => Event::NodeRemoved,
            40 => Event::NodeReplaced,
            53 => Event::PresetError(fields.uint(1)),
            102 => Event::SceneLoaded(fields.uint(1) as u32),
            104 => Event::SceneCreated,
            108 => Event::SceneEditSet,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::frame;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Bytes TMP Companion pins against captures of Pro Control.
    #[test]
    fn requests_match_the_captured_bytes() {
        assert_eq!(hex(&connect()), "22040a020801");
        assert_eq!(hex(&heartbeat()), "220422020801");
        assert_eq!(hex(&preset_list(Bank::User, 1)), "1204220208015001");
        assert_eq!(hex(&load_preset(Bank::User, 7)), "1206520408013007");
        assert_eq!(hex(&preset_level(0.5)), "1208e204050d0000003f");
        assert_eq!(hex(&frame(&heartbeat())[0][..9]), "350006220422020801");
        assert_eq!(hex(&tempo(120.0)), "1a0962070d0000f0421001");
    }

    #[test]
    fn inserts_match_the_captured_bytes() {
        let appended = insert_node("G1", None, "ACD_TM59BassmanCabIR");
        assert_eq!(
            hex(&frame(&appended)[0][..34]),
            "35001f121d92021a0a0247311a144143445f544d3539426173736d616e4361624952"
        );
        let before = insert_node("G1", Some("ACD_TM59BassmanCabIR"), "ACD_TCIntegratedPre");
        assert_eq!(
            hex(&frame(&before)[0][..55]),
            "350034123292022f0a02473112144143445f544d3539426173736d616e43616249521a134143445f5443496e7465677261746564507265"
        );
    }

    #[test]
    fn base_scene_and_scene_zero_are_both_spelled_out() {
        assert_eq!(hex(&load_scene(0)), "1205aa06020800");
        assert_eq!(hex(&load_scene(BASE_SCENE)), "1205aa06020808");
    }

    #[test]
    fn a_song_plays_a_user_preset() {
        let loaded = Message::new()
            .uint(1, SONGS)
            .uint(4, 2)
            .uint(5, 1)
            .uint(6, 20);
        assert_eq!(
            Event::decode(&message(PRESET, 11, loaded)),
            Some(Event::PresetLoaded {
                bank: Some(Bank::User),
                slot: 20,
                song: Some(SongPlace {
                    song: 2,
                    setlist: 0,
                    place: 0
                }),
            })
        );
    }

    #[test]
    fn the_firmware_reply_decodes() {
        let body = b"\x1a\x0a\x12\x08\x0a\x061.7.75";
        assert_eq!(Event::decode(body), Some(Event::Firmware("1.7.75".into())));
    }

    #[test]
    fn a_closed_session_decodes_from_its_empty_error() {
        let body = [0x22, 0x02, 0x1a, 0x00];
        assert_eq!(Event::decode(&body), Some(Event::ConnectionError(0)));
    }
}
