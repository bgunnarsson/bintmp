//! What the user needs to know about a preset and the unit has no place for.

use std::{collections::BTreeMap, fs, path::Path};

use bintmp_core::{Error, guitars::replace_file};
use rmcp::schemars;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Note {
    /// The guitar to play it on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guitar: Option<String>,
    /// How the guitar is tuned, like "Drop D".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuning: Option<String>,
    /// Which pickup to play it with, like "Bridge, neck for the clean part".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pickups: Option<String>,
    /// Anything else to remember, in a few words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// By the name of the preset, which stays when it moves to another slot.
pub type Notes = BTreeMap<String, Note>;

pub fn read(path: &Path) -> Result<Notes, Error> {
    if !path.exists() {
        return Ok(Notes::new());
    }
    serde_json::from_slice(&fs::read(path)?)
        .map_err(|e| Error::Invalid(format!("{} cannot be read: {e}.", path.display())))
}

/// Add to what is noted. A field that is left out stays, and an empty one is cleared.
pub fn save(path: &Path, new: Vec<(String, Note)>) -> Result<Notes, Error> {
    let mut notes = read(path)?;
    if new.is_empty() {
        return Ok(notes);
    }
    for (preset, new) in new {
        let note = notes.entry(preset).or_default();
        for (field, new) in [
            (&mut note.guitar, new.guitar),
            (&mut note.tuning, new.tuning),
            (&mut note.pickups, new.pickups),
            (&mut note.note, new.note),
        ] {
            if let Some(new) = new {
                *field = Some(new.trim().to_owned()).filter(|new| !new.is_empty());
            }
        }
    }
    notes.retain(|_, note| *note != Note::default());
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut file = serde_json::to_vec_pretty(&notes).map_err(|e| Error::Invalid(e.to_string()))?;
    file.push(b'\n');
    replace_file(path, &file)?;
    Ok(notes)
}
