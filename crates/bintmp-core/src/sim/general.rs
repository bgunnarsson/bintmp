//! What the simulated unit keeps outside its presets.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::{
    commands::COMMANDS,
    protocol::{blank, encode},
};

const SONG_PRESETS: usize = 8;

pub struct General {
    /// What each request is answered with, by the name of the answer.
    answers: BTreeMap<&'static str, Value>,
    /// The presets of each song, in the order of the song list.
    songs: Vec<Value>,
    /// The songs of each setlist.
    setlists: Vec<Vec<u64>>,
}

impl Default for General {
    fn default() -> Self {
        let reads = COMMANDS.iter().flat_map(|c| c.area.reads());
        Self {
            answers: reads
                .map(|(_, reply)| {
                    (
                        *reply,
                        blank(reply).expect("commands.rs names real messages"),
                    )
                })
                .collect(),
            songs: Vec::new(),
            setlists: Vec::new(),
        }
    }
}

impl General {
    pub fn setting(&self, name: &str) -> Value {
        let found = self.answers.values().find_map(|a| a.get(name));
        found.cloned().unwrap_or_default()
    }

    /// Whether there is such a setting, which is then set.
    pub fn set(&mut self, name: &str, value: &Value) -> bool {
        let found = self.answers.values_mut().find_map(|a| a.get_mut(name));
        found.is_some_and(|setting| {
            *setting = value.clone();
            true
        })
    }

    pub fn handle(&mut self, name: &str, value: &Value) -> Option<Vec<Vec<u8>>> {
        let reads = COMMANDS.iter().flat_map(|c| c.area.reads());
        if let Some((_, reply)) = reads.into_iter().find(|(request, _)| *request == name) {
            return Some(vec![self.answer(reply, value)?]);
        }
        if name.contains("ong") && !name.starts_with("songs") {
            let error = || said("songError", json!({ "error": 1 }));
            return Some(
                self.songs(name, value)
                    .map_or_else(|| vec![error()], |()| Vec::new()),
            );
        }
        if name.contains("etlist") {
            let error = || said("setlistError", json!({ "error": 1 }));
            return Some(
                self.setlists(name, value)
                    .map_or_else(|| vec![error()], |()| Vec::new()),
            );
        }
        if name == "reampModeActive" {
            self.answers.get_mut("reAmpModeChanged")?["isActive"] = value.clone();
        }
        self.set(name, value).then(Vec::new)
    }

    fn answer(&self, reply: &'static str, asked: &Value) -> Option<Vec<u8>> {
        let mut answer = self.answers[reply].clone();
        match reply {
            "songPresetListResponse" => {
                let song = place(asked, "songSlot")?;
                answer["songSlot"] = asked["songSlot"].clone();
                answer["record"] = self.songs.get(song)?.clone();
            }
            "setlistSongListResponse" => {
                let songs = self.setlists.get(place(asked, "setlistSlot")?)?.iter();
                answer["setlistSlot"] = asked["setlistSlot"].clone();
                answer["record"] = songs.map(|s| json!({ "songSlot": s })).collect();
            }
            _ => {}
        }
        Some(said(reply, answer))
    }

    fn songs(&mut self, name: &str, value: &Value) -> Option<()> {
        match name {
            "addSetlistSong" => {
                self.songs.get(place(value, "songSlot")?)?;
                let songs = self.setlists.get_mut(place(value, "setlistSlot")?)?;
                songs.push(value["songSlot"].as_u64()?);
                return Some(());
            }
            "removeSetlistSong" => {
                let songs = self.setlists.get_mut(place(value, "setlistSlot")?)?;
                let at = place(value, "setlistSongSlot")?;
                (at < songs.len()).then(|| songs.remove(at))?;
                return Some(());
            }
            _ => {}
        }
        let list = self.answers.get_mut("songListResponse")?["record"].as_array_mut()?;
        if name == "addSong" {
            let song = json!({ "songNotes": "", "songBpmActive": false, "songBpm": 120, "songName": text(value, "songName") });
            list.insert(0, song);
            self.songs.insert(0, json!(vec![empty(); SONG_PRESETS]));
            for song in self.setlists.iter_mut().flatten() {
                *song += 1;
            }
            return Some(());
        }
        let at = place(value, "songSlot")?;
        let song = list.get_mut(at)?;
        let presets = &mut self.songs[at];
        match name {
            "renameSong" => song["songName"] = text(value, "songName"),
            "songNotes" => song["songNotes"] = text(value, "songNotes"),
            "setSongBpmActive" => {
                let active = value.as_object()?.values().find(|v| v.is_boolean())?;
                song["songBpmActive"] = active.clone();
            }
            "removeSong" => {
                list.remove(at);
                self.songs.remove(at);
                let gone = at as u64 + 1;
                for songs in &mut self.setlists {
                    songs.retain(|s| *s != gone);
                    for song in songs.iter_mut().filter(|s| **s > gone) {
                        *song -= 1;
                    }
                }
            }
            "assignSongPreset" => {
                let preset = presets.get_mut(place(value, "songPresetSlot")?)?;
                *preset = empty();
                preset["isEmpty"] = json!(false);
                for (key, value) in value.as_object()? {
                    if preset.get(key).is_some() {
                        preset[key] = value.clone();
                    }
                }
            }
            "clearSongPreset" => *presets.get_mut(place(value, "songPresetSlot")?)? = empty(),
            _ => return None,
        }
        Some(())
    }

    fn setlists(&mut self, name: &str, value: &Value) -> Option<()> {
        let list = self.answers.get_mut("setlistListResponse")?["record"].as_array_mut()?;
        if name == "addSetlist" {
            list.push(json!({ "setlistName": text(value, "setlistName") }));
            self.setlists.push(Vec::new());
            return Some(());
        }
        let at = place(value, "setlistSlot")?;
        let setlist = list.get_mut(at)?;
        match name {
            "renameSetlist" => setlist["setlistName"] = text(value, "setlistName"),
            "removeSetlist" => {
                list.remove(at);
                self.setlists.remove(at);
            }
            _ => return None,
        }
        Some(())
    }
}

/// A song's footswitch with no preset on it.
fn empty() -> Value {
    json!({
        "isEmpty": true,
        "userPresetSlot": 0,
        "footswitchLabel": "",
        "footswitchColor": 0,
        "footswitchColorInactive": 0,
        "presetSceneSlot": 0,
        "presetSceneName": "",
    })
}

/// Text on its own reaches here without the field it came in.
fn text(value: &Value, field: &str) -> Value {
    value.get(field).unwrap_or(value).clone()
}

fn place(value: &Value, field: &str) -> Option<usize> {
    (value[field].as_u64()? as usize).checked_sub(1)
}

fn said(name: &str, values: Value) -> Vec<u8> {
    let Value::Object(values) = values else {
        unreachable!("every answer has named fields");
    };
    let values: Map<_, _> = values.into_iter().filter(|(_, v)| !v.is_null()).collect();
    encode(name, &values).expect("the answer is whole")
}
