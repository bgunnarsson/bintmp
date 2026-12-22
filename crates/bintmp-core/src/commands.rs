//! The messages Claude may send by name, and what is read before and after to see what
//! one did.

use serde_json::{Value, json};

/// A part of the unit that can be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    /// The preset being played.
    Preset,
    Favorites,
    BlockPresets,
    Preferences,
    Footswitches,
    Inputs,
    Outputs,
    Expression,
    Usb,
    Midi,
    Wifi,
    Bluetooth,
    Mixer,
    Tuner,
    Looper,
    Songs,
    /// The presets of one song.
    Song,
    Setlists,
    /// The songs of one setlist.
    Setlist,
    UserIrs,
    SdCard,
    System,
    /// Nothing to read: what the unit says right after is all there is.
    Nothing,
}

impl Area {
    /// The requests that read it, with their answers.
    pub fn reads(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Area::Preset | Area::Nothing => &[],
            Area::Favorites => &[("favoriteListRequest", "favoriteListResponse")],
            Area::BlockPresets => &[("requestAllBlockPresets", "allBlockPresetsResponse")],
            Area::Preferences => &[
                ("userPreferencesRequest", "userPreferencesResponse"),
                ("internalSettingsRequest", "internalSettingsResponse"),
            ],
            Area::Footswitches => &[("footswitchSettingsRequest", "footswitchSettingsResponse")],
            Area::Inputs => &[("inputSettingsRequest", "inputSettingsResponse")],
            Area::Outputs => &[("outputSettingsRequest", "outputSettingsResponse")],
            Area::Expression => &[(
                "expressionControlSettingsRequest",
                "expressionControlSettingsResponse",
            )],
            Area::Usb => &[("usbSettingsRequest", "usbSettingsResponse")],
            Area::Midi => &[("midiSettingsRequest", "midiSettingsResponse")],
            Area::Wifi => &[("wifiSettingsRequest", "wifiSettingsResponse")],
            Area::Bluetooth => &[("bluetoothSettingsRequest", "bluetoothSettingsResponse")],
            Area::Mixer => &[
                (
                    "allChannelsDisplayStateRequest",
                    "channelDisplayStateChanged",
                ),
                ("globalEqDisplayInfoRequest", "globalEqDisplayInfoChanged"),
                ("masterLevelInfoRequest", "masterLevelInfoChanged"),
                ("reAmpModeRequest", "reAmpModeChanged"),
            ],
            Area::Tuner => &[("requestTunerNoteStatus", "tunerNoteStatus")],
            Area::Looper => &[("looperDataRequest", "LooperDataChanged")],
            Area::Songs => &[("songListRequest", "songListResponse")],
            Area::Song => &[("songPresetListRequest", "songPresetListResponse")],
            Area::Setlists => &[("setlistListRequest", "setlistListResponse")],
            Area::Setlist => &[("setlistSongListRequest", "setlistSongListResponse")],
            Area::UserIrs => &[("userIRListRequest", "userIRListResponse")],
            Area::SdCard => &[
                ("isSdCardMountedRequest", "isSdCardMountedResponse"),
                ("sdBackupFileListRequest", "sdBackupFileListResponse"),
            ],
            Area::System => &[("systemInfoRequest", "systemInfoResponse")],
        }
    }

    /// The field that says which one, where there are several.
    pub fn slot(self) -> Option<&'static str> {
        match self {
            Area::Song => Some("songSlot"),
            Area::Setlist => Some("setlistSlot"),
            _ => None,
        }
    }
}

/// What has to be named before something is gone for good.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guard {
    None,
    /// It loads another preset, so unsaved edits would go.
    Leaves,
    /// The name found in this list, at the slot in this field.
    Named {
        list: &'static str,
        name: &'static str,
        slot: &'static str,
    },
    /// These very words.
    Words(&'static str),
}

pub struct Command {
    pub name: &'static str,
    pub area: Area,
    pub guard: Guard,
    pub note: &'static str,
}

const fn command(name: &'static str, area: Area, note: &'static str) -> Command {
    Command {
        name,
        area,
        guard: Guard::None,
        note,
    }
}

const fn guarded(name: &'static str, area: Area, guard: Guard, note: &'static str) -> Command {
    Command {
        name,
        area,
        guard,
        note,
    }
}

const COLOR: &str = "0 off, 1 pink, 3 red, 5 orange, 7 yellow, 9 green, 11 cyan, 13 blue, 15 purple, 17 white, 19 dim";
/// Presets can also have none of their own.
const PRESET_COLOR: &str = "0 off, 1 pink, 3 red, 5 orange, 7 yellow, 9 green, 11 cyan, 13 blue, 15 purple, 17 white, 19 dim, 20 default";
const LEVEL: &str = "0 instrument, 1 line";
const WAY: &str = "0 stereo, 1 mono";
const POLARITY: &str = "0 normal, 1 reverse";
const MIDI: &str = "0 off, 1 MIDI, 2 USB, 3 both";
const CHANNEL: &str = "idEnum is the one the mixer area lists";
const EQ: &str = "In dB. It changes every preset on the outputs that use the global EQ";
const PULSE: &str = "A press. It takes nothing";
const POSITION: &str = "Counted in the list, from 1";

pub static COMMANDS: &[Command] = &[
    // The preset being played. Unsaved, like every edit to it.
    command("enableFxLoop1", Area::Preset, ""),
    command("enableFxLoop2", Area::Preset, ""),
    command("setFxLoop1Bypass", Area::Preset, ""),
    command("setFxLoop2Bypass", Area::Preset, ""),
    command(
        "setFxLoop1SceneEdit",
        Area::Preset,
        "Not in the base scene. Gives the scene a loop state of its own",
    ),
    command(
        "setFxLoop2SceneEdit",
        Area::Preset,
        "Not in the base scene. Gives the scene a loop state of its own",
    ),
    command("setAmpControl1", Area::Preset, "The amp control jack's tip"),
    command(
        "setAmpControl2",
        Area::Preset,
        "The amp control jack's ring",
    ),
    command("setSceneAmpControl1", Area::Preset, "For the current scene"),
    command("setSceneAmpControl2", Area::Preset, "For the current scene"),
    command(
        "setPresetSpillover",
        Area::Preset,
        "Whether delays and reverbs ring on after a change",
    ),
    command(
        "setPresetInputImpedanceMode",
        Area::Preset,
        "\"auto\" is what Fender's presets use. Read the other values from a preset that has one",
    ),
    command(
        "enableHeadphoneOutput",
        Area::Preset,
        "The output numbers are in the raw preset, under outputMixerSettings",
    ),
    command(
        "enableOutput1",
        Area::Preset,
        "The output numbers are in the raw preset, under outputMixerSettings",
    ),
    command(
        "enableOutput2",
        Area::Preset,
        "The output numbers are in the raw preset, under outputMixerSettings",
    ),
    command("setPresetFootswitchColorActive", Area::Preset, PRESET_COLOR),
    command(
        "setPresetFootswitchColorInactive",
        Area::Preset,
        PRESET_COLOR,
    ),
    command(
        "setExpAutoOffTime",
        Area::Preset,
        "How long a pedal rests before it turns its block off",
    ),
    command(
        "addOnLoadMidiMsgAssignment",
        Area::Preset,
        "MIDI sent when the preset loads, as JSON text like {\"channel\":1,\"pcValue\":10,\"ccNumber\":4,\"ccValue\":0}",
    ),
    command(
        "changeOnLoadMidiMsgAssignment",
        Area::Preset,
        "The index counts from 0",
    ),
    command(
        "removeOnLoadMidiMsgAssignment",
        Area::Preset,
        "The index counts from 0",
    ),
    // Lists of presets and blocks.
    command("addFavorite", Area::Favorites, "A user slot"),
    command(
        "moveFavorite",
        Area::Favorites,
        "Places in the favorites list",
    ),
    command(
        "removeFavorite",
        Area::Favorites,
        "The preset's user slot. The preset itself stays",
    ),
    command(
        "saveBlockPreset",
        Area::BlockPresets,
        "Keeps a block of the preset playing now, settings and all, under a name",
    ),
    command(
        "updateBlockPreset",
        Area::BlockPresets,
        "Overwrites a saved block with one of the preset playing now",
    ),
    command("renameBlockPreset", Area::BlockPresets, ""),
    command("moveBlockPreset", Area::BlockPresets, ""),
    command("setFavoriteBlockPreset", Area::BlockPresets, ""),
    command(
        "setOnLoadDefault",
        Area::BlockPresets,
        "Which saved block a model starts as when it is added",
    ),
    guarded(
        "removeBlockPreset",
        Area::BlockPresets,
        Guard::Words("remove the saved block"),
        "Gone for good",
    ),
    // Global settings.
    command("retainGlobalEq", Area::Preferences, ""),
    command("displayBrightnessLevel", Area::Preferences, ""),
    command("displayBrightnessAuto", Area::Preferences, ""),
    command("showSavePrompt", Area::Preferences, ""),
    command("wrapAroundSignalChain", Area::Preferences, ""),
    command("swipeToLoadPresetHardware", Area::Preferences, ""),
    command("swipeToLoadPresetMobile", Area::Preferences, ""),
    command("seamlessDelay", Area::Preferences, ""),
    command(
        "setTunerDisplay",
        Area::Preferences,
        "Needle, then strobe in RGB, red, green and blue",
    ),
    command("closeTunerOnPresetLoad", Area::Preferences, ""),
    command("inSignalChainView", Area::Preferences, ""),
    command("showFavoriteBlockPresets", Area::Preferences, ""),
    command(
        "presetFootswitchModeLayout",
        Area::Footswitches,
        "1 six presets, 2 three effects and three presets, 3 three presets and three effects. It can read 0 too, and what that shows is not known",
    ),
    command(
        "effectsFootswitchModeLayout",
        Area::Footswitches,
        "0 six effects, 1 eight effects",
    ),
    command(
        "songsFootswitchModeLayoutAuto",
        Area::Footswitches,
        "1 six presets, 2 and 3 the same loading the lower or upper left, 4 three effects and three presets, 5 the same loading the lower left, 6 three presets and three effects, 7 the same loading the upper left",
    ),
    command(
        "songsLabelDisplay",
        Area::Footswitches,
        "1 label and preset, 2 label only. It can read 0 too, and what that shows is not known",
    ),
    command("footswitchLeds", Area::Footswitches, ""),
    command(
        "tapTempoMode",
        Area::Footswitches,
        "0 one tempo for the unit, 1 one per preset",
    ),
    command("tapLed", Area::Footswitches, "0 on, 1 momentary, 2 off"),
    command(
        "sceneChangeBehavior",
        Area::Footswitches,
        "0 keeps unsaved edits when the scene changes, 1 throws them away",
    ),
    command("defaultFootswitchColorActive", Area::Footswitches, COLOR),
    command("defaultFootswitchColorInactive", Area::Footswitches, COLOR),
    command("defaultPresetFootswitchColor", Area::Footswitches, COLOR),
    command(
        "defaultPresetFootswitchColorInactive",
        Area::Footswitches,
        COLOR,
    ),
    command("instrumentInputPadActive", Area::Inputs, ""),
    command("micInputGain", Area::Inputs, "In dB"),
    command("lineInputGain", Area::Inputs, "In dB"),
    guarded(
        "plus45PhantomPower",
        Area::Inputs,
        Guard::Words("phantom power can harm what is plugged in"),
        "45 volts on the mic input",
    ),
    command("loop3Level", Area::Inputs, LEVEL),
    command("loop4Level", Area::Inputs, LEVEL),
    command("outputs1Level", Area::Outputs, LEVEL),
    command("outputs2Level", Area::Outputs, LEVEL),
    command("outputs1", Area::Outputs, WAY),
    command("outputs2", Area::Outputs, WAY),
    command(
        "expressionGlobalVolume",
        Area::Expression,
        "0 off, 1 pedal 1, 2 pedal 2",
    ),
    command("expression1Polarity", Area::Expression, POLARITY),
    command("expression2Polarity", Area::Expression, POLARITY),
    command(
        "expressionToeSwitch",
        Area::Expression,
        "0 momentary, 1 latching",
    ),
    command("ampControl1Polarity", Area::Expression, ""),
    command("ampControl2Polarity", Area::Expression, ""),
    command(
        "reampModeActive",
        Area::Usb,
        "While it is on, the guitar input is silent. Turn it off again",
    ),
    command(
        "sampleRate",
        Area::Usb,
        "0 44.1, 1 48, 2 88.2, 3 96, 4 176.4, 5 192 kHz",
    ),
    command("midiOutThruMerge", Area::Midi, "0 out, 1 thru, 2 merge"),
    command("midiReceiveChannel", Area::Midi, ""),
    command("midiSendClock", Area::Midi, MIDI),
    command("midiReceiveClock", Area::Midi, "0 off, 1 MIDI, 2 USB"),
    command("midiSendPresetControlChange", Area::Midi, MIDI),
    command("midiReceivePresetChange", Area::Midi, MIDI),
    command("midiReceiveControlChange", Area::Midi, MIDI),
    command("midiMapping", Area::Midi, ""),
    command("setMidiChannelName", Area::Midi, ""),
    command("wifiEnabled", Area::Wifi, ""),
    command("wifiStatusRequest", Area::Nothing, ""),
    command("wifiNetworkListRequest", Area::Nothing, ""),
    command(
        "wifiScanNetworks",
        Area::Nothing,
        "Ask for the list a little later",
    ),
    command("wifiDisconnect", Area::Nothing, ""),
    command(
        "wifiForgetNetwork",
        Area::Nothing,
        "Joining it again takes its password, on the unit",
    ),
    command("bluetoothEnabled", Area::Bluetooth, ""),
    command("bluetoothDeviceName", Area::Bluetooth, ""),
    command(
        "bluetoothUnpairAllRequest",
        Area::Nothing,
        "Every paired device has to be paired again",
    ),
    // Mixer and global EQ.
    command(
        "SetMasterLevel",
        Area::Mixer,
        "The volume of everything. Raise it in small steps",
    ),
    command("setChannelFaderLevel", Area::Mixer, CHANNEL),
    command("setChannelMuteState", Area::Mixer, CHANNEL),
    command("setChannelSoloState", Area::Mixer, CHANNEL),
    command("setChannelGlobalEqState", Area::Mixer, CHANNEL),
    command("setChannelMonoMixdown", Area::Mixer, CHANNEL),
    command("setChannelSourceState", Area::Mixer, CHANNEL),
    command("setChannelMasterLvlLinkState", Area::Mixer, CHANNEL),
    command("setChannelPreEnabled", Area::Mixer, CHANNEL),
    command("resetChannelClipping", Area::Mixer, CHANNEL),
    command("clearMutes", Area::Mixer, ""),
    command("clearSolos", Area::Mixer, ""),
    command("setGlobalEqBandLevel", Area::Mixer, EQ),
    command("setGlobalEqOverallGain", Area::Mixer, EQ),
    command("setUserEq", Area::Mixer, "Loads one of the kept EQs"),
    command("saveUserEq", Area::Mixer, "Overwrites one of the kept EQs"),
    command("setUserEqName", Area::Mixer, ""),
    // Tuner and looper.
    command("activateTuner", Area::Nothing, ""),
    command("setTunerIsMuted", Area::Nothing, ""),
    command("setTunerLineInputEnabled", Area::Nothing, ""),
    command("setTunerMicInputEnabled", Area::Nothing, ""),
    command(
        "setTunerReferenceFrequency",
        Area::Nothing,
        "In Hz. 440 is standard",
    ),
    command(
        "setLooperPosition",
        Area::Looper,
        "Before or after the instrument path, then before or after the mic path",
    ),
    command("setLooperVolumedB", Area::Looper, ""),
    command("incrementLooperVolume", Area::Looper, PULSE),
    command("decrementLooperVolume", Area::Looper, PULSE),
    command("setLooperHighPassFc", Area::Looper, ""),
    command("setLooperLowPassFc", Area::Looper, ""),
    command("looperRecDub", Area::Looper, PULSE),
    command("looperPlayStop", Area::Looper, PULSE),
    command("looperOneShot", Area::Looper, PULSE),
    command("looperUndo", Area::Looper, PULSE),
    command("looperHalfSpeedToggle", Area::Looper, PULSE),
    command("looperFwdRwdToggle", Area::Looper, PULSE),
    // Songs and setlists. Stored at once.
    command(
        "addSong",
        Area::Songs,
        "It goes first in the list and moves every other song down one",
    ),
    command("moveSong", Area::Songs, POSITION),
    command("renameSong", Area::Songs, POSITION),
    command("songNotes", Area::Songs, POSITION),
    command(
        "setSongBpmActive",
        Area::Songs,
        "Whether the song has a tempo of its own. Set that with load_song, then set_tempo",
    ),
    guarded(
        "removeSong",
        Area::Songs,
        Guard::Named {
            list: "songListResponse",
            name: "songName",
            slot: "songSlot",
        },
        "It leaves every setlist too, and later songs move up one",
    ),
    command(
        "assignSongPreset",
        Area::Song,
        "Puts a preset on a song's footswitch. presetSceneSlot counts from 0, and 8 is the whole preset",
    ),
    command("moveSongPreset", Area::Song, POSITION),
    command("swapSongPreset", Area::Song, POSITION),
    command("clearSongPreset", Area::Song, "The preset itself stays"),
    command(
        "setSongPresetFootswitchColorActive",
        Area::Song,
        PRESET_COLOR,
    ),
    command(
        "setSongPresetFootswitchColorInactive",
        Area::Song,
        PRESET_COLOR,
    ),
    guarded("loadNextSong", Area::Nothing, Guard::Leaves, PULSE),
    guarded("loadPrevSong", Area::Nothing, Guard::Leaves, PULSE),
    command("addSetlist", Area::Setlists, "It goes last"),
    command("moveSetlist", Area::Setlists, POSITION),
    command("renameSetlist", Area::Setlists, POSITION),
    guarded(
        "removeSetlist",
        Area::Setlists,
        Guard::Named {
            list: "setlistListResponse",
            name: "setlistName",
            slot: "setlistSlot",
        },
        "Its songs stay, and later setlists move up one",
    ),
    command(
        "addSetlistSong",
        Area::Setlist,
        "songSlot is the song's place in the list of all songs",
    ),
    command(
        "moveSetlistSong",
        Area::Setlist,
        "The song's place in the setlist, not in the list of all songs",
    ),
    command(
        "removeSetlistSong",
        Area::Setlist,
        "The song's place in the setlist, not in the list of all songs. The song itself stays",
    ),
    // Impulse responses.
    command("moveUserIR", Area::UserIrs, POSITION),
    guarded(
        "removeUserIR",
        Area::UserIrs,
        Guard::Named {
            list: "userIRListResponse",
            name: "name",
            slot: "slot",
        },
        "Gone for good, and silent in the presets that use it",
    ),
    // MIDI out.
    command(
        "sendMidiCC",
        Area::Nothing,
        "To what is plugged into the unit, not to the unit",
    ),
    command(
        "sendMidiPC",
        Area::Nothing,
        "To what is plugged into the unit, not to the unit",
    ),
    command(
        "sendMidiNoteOn",
        Area::Nothing,
        "To what is plugged into the unit, not to the unit",
    ),
    // The whole unit.
    command(
        "sdBackupRequest",
        Area::Nothing,
        "Backs the unit up to its SD card. It answers nothing else until that is done, so read the sd_card area a few minutes later",
    ),
    guarded(
        "sdRestoreRequest",
        Area::Nothing,
        Guard::Words("replace everything on the unit"),
        "Replaces every preset, song and setting with a backup from the SD card. Restart the unit when it is done",
    ),
    guarded(
        "factoryResetRequest",
        Area::Nothing,
        Guard::Words("erase everything on the unit"),
        "Erases every preset, song and setting",
    ),
];

/// Messages the unit takes that another tool sends, with the checks they need.
const ELSEWHERE: &[(&[&str], &str)] = &[
    (&["loadPreset"], "load_preset or load_song"),
    (&["changeParameter"], "set_parameters"),
    (&["renameCurrentPreset"], "rename_preset"),
    (&["saveCurrentPreset"], "save_preset"),
    (&["clearUserPreset"], "clear_preset"),
    (&["moveUserPreset"], "move_preset"),
    (&["importPresetRequest"], "import_preset"),
    (
        &["insertNode", "insertNodeAtBlockIndex", "PasteBlock"],
        "add_block",
    ),
    (&["replaceNode", "undoReplaceNode"], "replace_block"),
    (&["replaceNodeWithBlock"], "use_saved_block"),
    (&["removeNode"], "remove_block"),
    (&["moveNode"], "move_block"),
    (&["switchTemplate"], "set_routing"),
    (&["setPresetLevel"], "set_preset_level"),
    (&["tapTempoBpm"], "set_tempo"),
    (&["loadScene"], "load_scene"),
    (&["createScene", "createSceneFrom"], "create_scene"),
    (&["setSceneName"], "rename_scene"),
    (&["moveScene"], "move_scene"),
    (&["deleteScene"], "delete_scene"),
    (&["setNodeSceneEdit"], "edit_block_in_scene"),
    (&["setFootswitchAssignment"], "assign_footswitch"),
    (&["clearFootswitchAssignment"], "clear_footswitch"),
    (
        &["addExpPedalAssignment", "changeExpPedalAssignment"],
        "assign_expression",
    ),
    (&["removeExpPedalAssignment"], "clear_expression"),
    (&["setReAmpMode"], "send_command with reampModeActive"),
];

pub fn find(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.name.eq_ignore_ascii_case(name))
}

/// Why a message is not in [`COMMANDS`].
pub fn missing(name: &str) -> String {
    let tool = ELSEWHERE.iter().find(|(names, _)| names.contains(&name));
    match (tool, name) {
        (Some((_, tool)), _) => format!("Use {tool} for that."),
        (None, "wifiConnect") => {
            "Join a Wi-Fi network on the unit, so that its password does not end up in this conversation.".into()
        }
        (None, "addUserIR") => {
            "How the unit wants an impulse response packed is not known. Load it with Pro Control.".into()
        }
        (None, "requestFirmwareUpdate") => "Update the firmware with Fender's own updater.".into(),
        _ => format!("There is no command {name} to send. Look for one with find_commands."),
    }
}

/// One change per value that differs, by its path.
pub fn changes(before: &Value, after: &Value) -> Vec<Value> {
    fn walk(path: &str, before: &Value, after: &Value, found: &mut Vec<Value>) {
        match (before, after) {
            (Value::Object(old), Value::Object(new)) => {
                let added = new.keys().filter(|k| !old.contains_key(*k));
                for key in old.keys().chain(added) {
                    let path = match path {
                        "" => key.clone(),
                        path => format!("{path}.{key}"),
                    };
                    walk(&path, &before[key], &after[key], found);
                }
            }
            (Value::Array(old), Value::Array(new)) => {
                for i in 0..old.len().max(new.len()) {
                    let at = |list: &[Value]| list.get(i).cloned().unwrap_or_default();
                    // Slots count from 1 everywhere in the lists.
                    walk(&format!("{path}[{}]", i + 1), &at(old), &at(new), found);
                }
            }
            _ if !crate::preset::same(before, after) => {
                found.push(json!({ "what": path, "before": before, "after": after }));
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    walk("", before, after, &mut found);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol;

    #[test]
    fn every_name_is_one_the_unit_knows() {
        let reads = COMMANDS.iter().flat_map(|c| c.area.reads());
        let names = COMMANDS
            .iter()
            .map(|c| c.name)
            .chain(reads.flat_map(|(request, reply)| [*request, *reply]))
            .chain(
                ELSEWHERE
                    .iter()
                    .flat_map(|(names, _)| names.iter().copied()),
            );
        for name in names {
            assert!(protocol::takes(name).is_some(), "{name}");
        }
    }

    #[test]
    fn a_command_is_offered_once() {
        for (i, command) in COMMANDS.iter().enumerate() {
            let again = COMMANDS[i + 1..].iter().any(|c| c.name == command.name);
            let elsewhere = ELSEWHERE.iter().any(|(n, _)| n.contains(&command.name));
            assert!(!again && !elsewhere, "{}", command.name);
        }
    }

    #[test]
    fn a_change_is_told_by_its_path() {
        let before = json!({ "a": [{ "b": 1 }], "same": true });
        let after = json!({ "a": [{ "b": 2 }, { "b": 3 }], "same": true });
        assert_eq!(
            changes(&before, &after),
            [
                json!({ "what": "a[1].b", "before": 1, "after": 2 }),
                json!({ "what": "a[2]", "before": null, "after": { "b": 3 } }),
            ]
        );
    }
}
