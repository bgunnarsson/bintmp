//! Control changes over the unit's USB MIDI port, which reach what the editor protocol
//! does not: footswitches, tuner, looper and expression.

use midir::MidiOutput;

use crate::{Error, Result, invalid};

const PORT: &str = "tone master pro";

/// Send one control change on channel 1. The unit listens on every channel by default.
pub fn control(controller: u8, value: u8) -> Result<()> {
    if controller > 127 || value > 127 {
        return invalid("MIDI controllers and values go from 0 to 127.");
    }
    let output = MidiOutput::new("bintmp").map_err(midi)?;
    let port = output
        .ports()
        .into_iter()
        .find(|p| {
            output
                .port_name(p)
                .is_ok_and(|name| name.to_lowercase().contains(PORT))
        })
        .ok_or_else(|| Error::Midi("no Tone Master Pro port found".into()))?;
    let mut connection = output.connect(&port, "bintmp").map_err(midi)?;
    connection.send(&[0xb0, controller, value]).map_err(midi)
}

fn midi(error: impl std::fmt::Display) -> Error {
    Error::Midi(error.to_string())
}
