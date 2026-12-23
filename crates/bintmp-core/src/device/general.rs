//! Everything outside a preset: settings, mixer, songs, setlists and the rest.

use std::time::Duration;

use serde_json::{Map, Value, json};

use super::Unit;
use crate::{
    Error, Result,
    commands::{self, Area, Command, Guard},
    invalid,
    message::{self, Bank, Event},
    preset::Preset,
    protocol,
    session::{Location, Session},
};

/// How long the unit is listened to after a command that nothing can be read back for.
const REACTION: Duration = Duration::from_millis(500);

/// What it says all the time, or in answer to bintmp itself.
const CHATTER: [&str; 6] = [
    "channelDisplayDataChanged",
    "lightSensorUpdate",
    "currentPresetDataChanged",
    "currentPresetInfoChanged",
    "connectionResponse",
    "backupRestoreData",
];

impl Unit {
    /// Read a part of the unit. `slot` says which song or setlist.
    pub fn read(&mut self, area: Area, slot: Option<u32>) -> Result<Value> {
        let values = match (area.slot(), slot) {
            (Some(field), Some(slot)) => Map::from_iter([(field.to_owned(), json!(slot))]),
            (Some(_), None) => {
                return invalid("Say which one, by its place in the list from 1.");
            }
            (None, _) => Map::new(),
        };
        let mut read = Map::new();
        for (request, reply) in area.reads() {
            let answer = self.session()?.ask(request, &values, reply)?;
            read.insert((*reply).to_owned(), answer);
        }
        Ok(read.into())
    }

    /// Send a command by name, and say what it changed. `confirm` is what the command
    /// asks to have named before it takes something away.
    pub fn command(
        &mut self,
        name: &str,
        values: &Map<String, Value>,
        confirm: Option<&str>,
    ) -> Result<Value> {
        let Some(command) = commands::find(name) else {
            return invalid(commands::missing(name));
        };
        let sent = protocol::encode(command.name, values)?;
        let slot = command.area.slot().and_then(|field| values.get(field));
        let slot = slot.and_then(Value::as_u64).map(|s| s as u32);

        let before = self.look(command.area, slot)?;
        self.check_guard(command, values, &before, confirm)?;

        let session = self.session()?;
        session.state.preset_error = None;
        session.listen();
        session.send(&sent)?;
        if command.area == Area::Nothing {
            session.pump(REACTION)?;
        }
        let after = self.look(command.area, slot);
        let session = self.session()?;
        let own: Vec<_> = command
            .area
            .reads()
            .iter()
            .map(|(_, reply)| *reply)
            .collect();
        let heard: Vec<_> = session
            .heard()
            .into_iter()
            .filter(|(name, _)| !CHATTER.contains(name) && !own.contains(name))
            .collect();
        if let Some((name, error)) = heard.iter().find(|(name, _)| name.ends_with("Error")) {
            return Err(Error::Refused(format!("{name} {}.", error["error"])));
        }
        let changed = commands::changes(&before, &after?);
        let said: Vec<_> = heard
            .into_iter()
            .map(|(name, value)| json!({ name: value }))
            .collect();
        Ok(json!({ "sent": command.name, "changed": changed, "unit_said": said }))
    }

    /// Load a preset from a song, which makes the song the current one.
    pub fn load_song(&mut self, song: u32, position: u32, discard: bool) -> Result<Preset> {
        let presets = self.read(Area::Song, Some(song))?;
        let presets = &presets["songPresetListResponse"]["record"];
        let at = (position as usize).checked_sub(1);
        let Some(preset) = at
            .and_then(|i| presets.get(i))
            .filter(|p| p["isEmpty"] == false)
            .and_then(|p| p["userPresetSlot"].as_u64())
        else {
            return invalid(format!("Song {song} has no preset at {position}."));
        };
        let preset = preset as u32;
        self.keep_edits(discard)?;
        let target = Location {
            bank: Bank::User,
            slot: preset,
        };
        if self.session()?.state.loaded != Some(target) {
            // The unit can skip a load of the preset it has, and leave a bad edit playing.
            self.spoiled.clear();
        }
        let session = self.session()?;
        session.state.preset_error = None;
        session.send(&message::load_song(song, position, preset))?;
        let (mut playing, mut arrived) = (false, false);
        session.wait("the song to load", |event, _| {
            playing |= matches!(event, Event::WorkingCopy(_));
            arrived |= matches!(event, Event::PresetLoaded { .. });
            (playing && arrived).then_some(())
        })?;
        let playing = self.playing()?;
        self.loaded_whole(preset, playing)
    }

    fn look(&mut self, area: Area, slot: Option<u32>) -> Result<Value> {
        match area {
            Area::Preset => self.session().and_then(Session::working_copy),
            area => self.read(area, slot),
        }
    }

    fn check_guard(
        &mut self,
        command: &Command,
        values: &Map<String, Value>,
        before: &Value,
        confirm: Option<&str>,
    ) -> Result<()> {
        match command.guard {
            Guard::None => Ok(()),
            Guard::Leaves => self.keep_edits(false),
            Guard::Words(words) if confirm == Some(words) => Ok(()),
            Guard::Words(words) => invalid(format!(
                "Ask the user first. Then send it again with confirm set to {words:?}."
            )),
            Guard::Named { list, name, slot } => {
                let at = values[slot].as_u64().unwrap_or_default() as usize;
                let held = at
                    .checked_sub(1)
                    .and_then(|i| before[list]["record"].get(i))
                    .and_then(|record| record[name].as_str());
                match held {
                    Some(held) if confirm == Some(held) => Ok(()),
                    Some(held) => invalid(format!(
                        "Number {at} is {held:?}. Ask the user first. Then send it again with confirm set to that name."
                    )),
                    None => invalid(format!("There is no number {at} in the list.")),
                }
            }
        }
    }
}
