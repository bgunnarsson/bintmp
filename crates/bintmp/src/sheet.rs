//! What to know on stage about each song, on paper.

use std::fmt::Write;

use bintmp_core::{
    Error, catalog,
    commands::Area,
    device::{Switch, Unit, is_empty},
    message::{BASE_SCENE, Bank},
    preset::{Block, Preset},
};
use serde_json::{Value, json};

use crate::notes::{Note, Notes};

/// A song, or a preset on its own.
pub struct Entry {
    pub song: Option<Song>,
    pub parts: Vec<Part>,
}

pub struct Song {
    pub name: String,
    pub notes: String,
    /// When the song sets the tempo.
    pub bpm: Option<f64>,
}

/// A preset the song uses.
pub struct Part {
    pub slot: u32,
    /// What the song calls it.
    pub label: String,
    /// The scene the song starts it in.
    pub scene: Option<String>,
    pub note: Note,
    pub preset: Preset,
}

/// What a footswitch does, in a few words.
pub struct Press {
    pub switch: Switch,
    pub label: String,
    /// The scene it loads.
    pub scene: Option<u32>,
    /// Whether that scene plays, or the block it turns on and off is on.
    pub lit: bool,
}

pub fn songs(unit: &mut Unit) -> Result<Vec<Value>, Error> {
    records(unit, Area::Songs, None, "songListResponse")
}

/// The songs of a setlist, by their place in the song list from 1.
pub fn setlist(unit: &mut Unit, setlist: u32) -> Result<Vec<u32>, Error> {
    let songs = records(
        unit,
        Area::Setlist,
        Some(setlist),
        "setlistSongListResponse",
    )?;
    let slots = songs.iter().filter_map(|song| song["songSlot"].as_u64());
    Ok(slots.map(|slot| slot as u32).collect())
}

/// What is on the footswitches of a song that have a preset.
pub fn song_presets(unit: &mut Unit, song: u32) -> Result<Vec<Value>, Error> {
    let mut presets = records(unit, Area::Song, Some(song), "songPresetListResponse")?;
    presets.retain(|preset| preset["isEmpty"] == false);
    Ok(presets)
}

/// A setlist's place from 1 and its name, by its name or place.
pub fn find_setlist(unit: &mut Unit, wanted: &str) -> Result<(u32, String), Error> {
    let lists = records(unit, Area::Setlists, None, "setlistListResponse")?;
    let name = |list: &Value| list["setlistName"].as_str().unwrap_or_default().to_owned();
    let wanted = wanted.trim();
    let at = lists
        .iter()
        .position(|list| name(list).eq_ignore_ascii_case(wanted))
        .or_else(|| wanted.parse::<usize>().ok()?.checked_sub(1))
        .filter(|at| *at < lists.len());
    match at {
        Some(at) => Ok((at as u32 + 1, name(&lists[at]))),
        None => {
            let names: Vec<_> = lists.iter().map(name).collect();
            Err(Error::Invalid(format!(
                "There is no setlist {wanted}. The unit has: {}.",
                names.join(", ")
            )))
        }
    }
}

pub fn song(record: &Value) -> Song {
    let text = |field: &str| record[field].as_str().unwrap_or_default().to_owned();
    Song {
        name: text("songName"),
        notes: text("songNotes"),
        bpm: record["songBpm"]
            .as_f64()
            .filter(|_| record["songBpmActive"] == true),
    }
}

/// Each song of a setlist with the presets on its footswitches.
pub fn of_setlist(unit: &mut Unit, at: u32, notes: &Notes) -> Result<Vec<Entry>, Error> {
    let songs = songs(unit)?;
    let mut entries = Vec::new();
    for slot in setlist(unit, at)? {
        let presets = song_presets(unit, slot)?;
        let mut parts = Vec::new();
        for preset in presets {
            let user = preset["userPresetSlot"].as_u64().unwrap_or_default() as u32;
            let mut part = part(unit, user, notes)?;
            let label = preset["footswitchLabel"].as_str().unwrap_or_default();
            part.label = label.to_owned();
            let scene = preset["presetSceneSlot"].as_u64().unwrap_or_default() as usize;
            part.scene = part.preset.scenes().get(scene).map(|s| (*s).to_owned());
            parts.push(part);
        }
        let record = slot.checked_sub(1).and_then(|at| songs.get(at as usize));
        entries.push(Entry {
            song: Some(song(record.unwrap_or(&Value::Null))),
            parts,
        });
    }
    Ok(entries)
}

/// Every user preset.
pub fn of_presets(unit: &mut Unit, notes: &Notes) -> Result<Vec<Entry>, Error> {
    let names = unit.list(Bank::User)?;
    let mut entries = Vec::new();
    for (slot, _) in (1..).zip(&names).filter(|(_, name)| !is_empty(name)) {
        entries.push(Entry {
            song: None,
            parts: vec![part(unit, slot, notes)?],
        });
    }
    Ok(entries)
}

fn part(unit: &mut Unit, slot: u32, notes: &Notes) -> Result<Part, Error> {
    let preset = unit.stored(slot)?;
    Ok(Part {
        slot,
        label: String::new(),
        scene: None,
        note: notes.get(preset.name()).cloned().unwrap_or_default(),
        preset,
    })
}

fn records(
    unit: &mut Unit,
    area: Area,
    slot: Option<u32>,
    reply: &str,
) -> Result<Vec<Value>, Error> {
    let mut read = unit.read(area, slot)?;
    let records = read[reply]["record"].take();
    Ok(records.as_array().cloned().unwrap_or_default())
}

/// The footswitches that do something, page by page.
pub fn presses(preset: &Preset) -> Vec<Press> {
    let mut presses = Vec::new();
    for switch in Switch::all() {
        let functions = switch.address().map(|at| preset.footswitch(at));
        let functions = functions.unwrap_or_default();
        let Some(first) = functions.first() else {
            continue;
        };
        let label = first["customLabel"].as_str().unwrap_or_default().trim();
        let scene = functions
            .iter()
            .find(|f| f["func"] == "scene")
            .and_then(|f| f["sceneSlot"].as_u64());
        presses.push(Press {
            switch,
            label: if label.is_empty() {
                does(preset, first)
            } else {
                label.to_owned()
            },
            scene: scene.map(|scene| scene as u32),
            lit: lit(preset, first),
        });
    }
    presses
}

fn lit(preset: &Preset, function: &Value) -> bool {
    match function["func"].as_str() {
        Some("scene") => function["sceneSlot"] == preset.scene(),
        Some("on-off") => {
            let node = &function["nodes"][0];
            let blocks = preset.blocks();
            let block = blocks
                .iter()
                .find(|b| node["groupId"] == *b.group && node["nodeId"] == *b.node);
            block.is_some_and(|b| b.parameters.get("bypass") == Some(&json!(false)))
        }
        _ => false,
    }
}

fn does(preset: &Preset, function: &Value) -> String {
    let named = |at: &Value| {
        let blocks = preset.blocks();
        let block = blocks
            .iter()
            .find(|b| at["groupId"] == *b.group && at["nodeId"] == *b.node);
        block.map_or("a missing block".to_owned(), |b| model_name(&b.model))
    };
    match function["func"].as_str().unwrap_or_default() {
        "scene" => {
            let scene = function["sceneSlot"].as_u64().unwrap_or_default() as usize;
            let scenes = preset.scenes();
            scenes.get(scene).unwrap_or(&"Base").to_string()
        }
        "on-off" => {
            let nodes = function["nodes"].as_array().into_iter().flatten();
            nodes.map(named).collect::<Vec<_>>().join(" + ")
        }
        "param" => {
            let parameter = function["parameterId"].as_str().unwrap_or_default();
            format!("{} {parameter}", named(function))
        }
        other => other.to_owned(),
    }
}

fn model_name(id: &str) -> String {
    catalog::model(id).map_or_else(|| id.to_owned(), |model| model.name.clone())
}

/// By how many semitones the preset moves the guitar, where it does.
pub fn shifts(preset: &Preset) -> Vec<(i64, Vec<String>)> {
    let names = preset.scenes();
    let mut shifts: Vec<(i64, Vec<String>)> = Vec::new();
    for scene in [BASE_SCENE].into_iter().chain(0..names.len() as u32) {
        let shift = shift(&preset.blocks_in(scene));
        let name = names.get(scene as usize).unwrap_or(&"base").to_string();
        match shifts.iter_mut().find(|(other, _)| *other == shift) {
            Some((_, scenes)) => scenes.push(name),
            None => shifts.push((shift, vec![name])),
        }
    }
    shifts
}

pub fn shift(blocks: &[Block]) -> i64 {
    let on = blocks
        .iter()
        .filter(|b| b.parameters.get("bypass") != Some(&json!(true)));
    on.filter_map(|b| b.parameters.get("pitchshiftcoarse")?.as_i64())
        .sum()
}

fn semitones(shift: i64) -> String {
    let way = if shift < 0 { "down" } else { "up" };
    let by = shift.abs();
    let s = if by == 1 { "" } else { "s" };
    format!("{by} semitone{s} {way}")
}

fn shifted(preset: &Preset) -> Option<String> {
    let shifts = shifts(preset);
    if let [(shift, _)] = shifts[..] {
        return (shift != 0).then(|| format!("Unit tunes {}", semitones(shift)));
    }
    let moved = shifts.iter().filter(|(shift, _)| *shift != 0);
    let moved: Vec<_> = moved
        .map(|(shift, scenes)| format!("{} in {}", semitones(*shift), scenes.join(", ")))
        .collect();
    Some(format!("Unit tunes {}", moved.join("; ")))
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The sheet as a page that prints from any browser and needs nothing else.
pub fn page(title: &str, entries: &[Entry]) -> String {
    let mut body = String::new();
    for (number, entry) in (1..).zip(entries) {
        let mut parts = String::new();
        for part in &entry.parts {
            draw_part(&mut parts, part, entry.song.is_some());
        }
        let heading = match &entry.song {
            Some(song) => {
                let bpm = song.bpm.map(|bpm| format!("<span>{bpm:.0} bpm</span>"));
                let notes = Some(escape(&song.notes)).filter(|notes| !notes.is_empty());
                format!(
                    "<h2><b>{number}</b>{}{}</h2>{}",
                    escape(&song.name),
                    bpm.unwrap_or_default(),
                    notes.map_or(String::new(), |n| format!("<p class=\"notes\">{n}</p>"))
                )
            }
            None => String::new(),
        };
        let _ = write!(body, "<section>{heading}{parts}</section>");
    }
    include_str!("sheet.html")
        .replace("{{title}}", &escape(title))
        .replace("{{body}}", &body)
}

fn draw_part(page: &mut String, part: &Part, in_song: bool) {
    let preset = &part.preset;
    let name = escape(preset.name());
    let tag = if in_song { "h3" } else { "h2" };
    let label = Some(escape(&part.label)).filter(|l| !l.is_empty());
    let label = label.map_or(String::new(), |l| format!("<i>{l}</i>"));
    let _ = write!(
        page,
        "<article><div class=\"what\"><{tag}>{name}<i>slot {}</i>{label}</{tag}>",
        part.slot
    );
    let note = &part.note;
    let start = part
        .scene
        .as_ref()
        .map(|scene| format!("Starts in {scene}"));
    let gear = [&note.tuning, &note.guitar, &note.pickups];
    let gear: Vec<_> = gear.into_iter().flatten().map(|g| escape(g)).collect();
    if !gear.is_empty() {
        let _ = write!(page, "<p class=\"gear\">{}</p>", gear.join(" · "));
    }
    for line in [shifted(preset), start, note.note.clone()].iter().flatten() {
        let _ = write!(page, "<p>{}</p>", escape(line));
    }
    page.push_str("</div><div class=\"floor\">");
    let presses = presses(preset);
    for number in [1, 2] {
        let on_page: Vec<_> = presses.iter().filter(|p| p.switch.page == number).collect();
        if on_page.is_empty() {
            continue;
        }
        let second = if number == 2 { " data-page=\"2\"" } else { "" };
        let _ = write!(page, "<ol{second}>");
        // A row of footswitches that do nothing takes up paper.
        let rows = [1..=4, 5..=8].into_iter();
        let used = rows.filter(|row| on_page.iter().any(|p| row.contains(&p.switch.number)));
        for switch in used.flatten() {
            match on_page.iter().find(|p| p.switch.number == switch) {
                Some(press) => {
                    let kind = if press.scene.is_some() { "scene" } else { "on" };
                    let label = escape(&press.label);
                    let _ = write!(page, "<li class=\"{kind}\"><b>{switch}</b>{label}</li>");
                }
                None => {
                    let _ = write!(page, "<li><b>{switch}</b></li>");
                }
            }
        }
        page.push_str("</ol>");
    }
    page.push_str("</div></article>");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(change: impl FnOnce(&mut Value)) -> Part {
        let presets = include_str!("../../bintmp-core/data/simulated-presets.json");
        let mut presets: Vec<Value> = serde_json::from_str(presets).unwrap();
        change(&mut presets[0]);
        Part {
            slot: 1,
            label: String::new(),
            scene: None,
            note: Note::default(),
            preset: Preset::new(presets.swap_remove(0)),
        }
    }

    #[test]
    fn names_cannot_break_out_of_the_page() {
        let part = part(|p| p["info"]["displayName"] = json!("<script>&"));
        let page = page(
            "<i>",
            &[Entry {
                song: None,
                parts: vec![part],
            }],
        );
        assert!(page.contains("&lt;script&gt;&amp;") && !page.contains("<script>"));
        assert!(page.contains("&lt;i&gt;"));
    }

    #[test]
    fn footswitches_say_what_they_do() {
        let presses = presses(&part(|_| {}).preset);
        let label = |number| {
            let on = |p: &&Press| (p.switch.number, p.switch.page) == (number, 1);
            presses.iter().find(on).unwrap()
        };
        assert_eq!(label(2).label, "DRIVE");
        assert_eq!(label(3).label, "BOOST");
        assert_eq!(
            (label(6).label.as_str(), label(6).scene),
            ("CEILING", Some(2))
        );
    }

    #[test]
    fn a_shift_is_told_for_the_scenes_that_have_it() {
        let shifted = part(|p| {
            let on = json!({ "bypass": true, "pitchshiftcoarse": -5 });
            let id = "ACD_PolyPitchShifter";
            p["audioGraph"]["guitarNodes"]["G1"][0] =
                json!({ "FenderId": id, "nodeId": id, "dspUnitParameters": on });
            p["scenes"][1]["guitarNodes"]["G1"][id] =
                json!({ "dspUnitParameters": { "bypass": false } });
        });
        assert_eq!(
            super::shifted(&shifted.preset).unwrap(),
            "Unit tunes 5 semitones down in Lead"
        );
        assert_eq!(super::shifted(&part(|_| {}).preset), None);
    }
}
