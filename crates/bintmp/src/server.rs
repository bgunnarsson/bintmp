//! The unit as MCP tools.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    check::check,
    notes::{self, Note},
    sheet,
};
use bintmp_core::{
    Device, Error,
    audio::RATE,
    catalog,
    commands::{self, Area, Guard},
    compare::compare,
    device::{Copy, Function, Guitar, Limit, Look, Loudness, Pedal, Range, Switch, Unit, is_empty},
    guitars::Guitars,
    message::{BASE_SCENE, Bank},
    midi,
    preset::{Block, Preset, same},
    protocol,
    session::Location,
};
use rmcp::{
    ServerHandler,
    handler::server::wrapper::Parameters,
    model::{Implementation, ServerCapabilities, ServerConfig},
    schemars, tool, tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const INSTRUCTIONS: &str = "Controls a Fender Tone Master Pro over USB. \
Edits are live: they are heard at once and stay unsaved until save_preset. \
Call get_preset before editing, to learn the block addresses and what their settings are now. \
An edit answers with what it changed, and not with the rest of the preset. \
Work in small steps and say what changed, so the user can listen. \
Before a round of changes the user may want undone, take_snapshot keeps the preset as it is. \
Raise levels gently, because the unit may be driving loud speakers. \
Songs, setlists, the order of presets and the unit's settings are the exception: those are stored at once. \
Ask the user before save_preset, clear_preset, import_preset or move_preset, before send_command removes or restores anything, and before discarding unsaved edits, unless they just asked for exactly that. \
Fender's Pro Control cannot use the unit at the same time. This lets go of it after a minute without a call, or at once with release.";

const SIMULATED: &str =
    " THIS IS A SIMULATION: no unit is connected and nothing done here is real or heard.";

type Reply = Result<String, String>;

/// Where bintmp keeps what it writes for itself.
#[derive(Clone)]
pub struct Folders {
    pub backups: PathBuf,
    pub guitars: PathBuf,
    pub snapshots: PathBuf,
    pub notes: PathBuf,
}

impl Folders {
    /// A simulated unit has folders of its own, so that nothing of it is taken for real.
    pub fn new(data: &Path, simulated: bool) -> Self {
        let prefix = if simulated { "simulated-" } else { "" };
        let folder = |name: &str| data.join(format!("{prefix}{name}"));
        Self {
            backups: folder("backups"),
            guitars: folder("guitars"),
            snapshots: folder("snapshots"),
            notes: folder("notes.json"),
        }
    }
}

#[derive(Clone)]
pub struct Server {
    device: Arc<Device>,
    folders: Folders,
    simulated: bool,
}

#[derive(Clone, Copy, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum PresetBank {
    #[default]
    User,
    Factory,
}

impl From<PresetBank> for Bank {
    fn from(bank: PresetBank) -> Self {
        match bank {
            PresetBank::User => Bank::User,
            PresetBank::Factory => Bank::Factory,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ListPresets {
    #[serde(default)]
    bank: PresetBank,
    /// Only names that contain this, whatever the case.
    query: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct LoadPreset {
    #[serde(default)]
    bank: PresetBank,
    /// The slot number from list_presets. The first is 1.
    slot: u32,
    /// Throw away unsaved edits to the preset playing now.
    #[serde(default)]
    discard_edits: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct GetPreset {
    /// A user slot to read as it is stored. Leave out for the preset playing now, unsaved edits included.
    slot: Option<u32>,
    /// Give the whole preset as the unit's own JSON: footswitches, expression, routing and all.
    #[serde(default)]
    raw: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CheckPresets {
    /// User slots to check. Leave out for every preset in the user bank.
    slots: Option<Vec<u32>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SavePresetNotes {
    /// Leave empty to only read what is noted.
    notes: Vec<PresetNote>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct PresetNote {
    /// The preset's name, as the unit has it.
    preset: String,
    #[serde(flatten)]
    note: Note,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct GigSheet {
    /// The full path of the file to write, ending in .html. A file that is there already is not written over.
    path: PathBuf,
    /// The setlist's name or its number from 1. Leave out for a sheet of every user preset.
    setlist: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ListModels {
    /// Words to look for in the name, the gear it is modelled on, the category or the type, like "twin reverb" or "analog delay".
    query: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct LoadScene {
    /// The scene's name or its number from 1, or "base" for the preset without a scene.
    scene: String,
    /// Throw away unsaved edits, when the unit is set to do that on a scene change.
    #[serde(default)]
    discard_edits: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CreateScene {
    /// What to call the scene, like "Lead".
    name: String,
    /// A scene to copy, by name or number. Leave out to start from how the preset sounds now.
    copy: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct RenameScene {
    /// The scene's name, or its number from 1.
    scene: String,
    name: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SceneName {
    /// The scene's name, or its number from 1.
    scene: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct MoveScene {
    /// The scene's name, or its number from 1.
    scene: String,
    /// The number it should have, from 1.
    to: u32,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct EditInScene {
    /// The block's address from get_preset, like "G1/ACD_TubeScreamer".
    block: String,
    /// False to drop the settings it has of its own in this scene, and follow the preset again.
    #[serde(default = "yes")]
    own: bool,
}

fn yes() -> bool {
    true
}

#[derive(Deserialize, schemars::JsonSchema)]
struct BlockAddress {
    /// The block's address from get_preset, like "G1/ACD_TubeScreamer".
    block: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SetParameters {
    /// Checked together before any is sent.
    changes: Vec<ParameterChange>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ParameterChange {
    /// The block's address from get_preset, like "G1/ACD_TubeScreamer".
    block: String,
    /// The setting's name from get_preset. "bypass" turns the block off (true) or on (false).
    parameter: String,
    value: ParameterValue,
}

#[derive(Deserialize, Serialize, schemars::JsonSchema)]
#[serde(untagged)]
enum ParameterValue {
    Switch(bool),
    Number(f64),
    Text(String),
}

#[derive(Deserialize, schemars::JsonSchema)]
struct AddBlock {
    /// The model's id from list_models.
    model: String,
    /// The signal path to add it to, as get_preset names them, like "G1".
    group: String,
    /// The address of the block to put it in front of. Leave out to put it last in the group.
    before: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CopyBlocks {
    from: Source,
    /// Their addresses in the other preset, in signal order, like "G1/ACD_TubeScreamer". compare_presets and an export show what it has.
    blocks: Vec<String>,
    /// Take the settings from this scene of the other preset. Leave out for those of its base scene, and for those of a scene where both presets have one of the same name.
    scene: Option<String>,
    /// The signal path to put them in. Leave out for the one they come from.
    group: Option<String>,
    /// The address of the block to put them in front of. Leave out to put them last.
    before: Option<String>,
    /// The scenes of the preset playing now that have them on, like ["Lead"], or "base". Leave out to have them on where they were.
    only_in_scenes: Option<Vec<String>>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ReplaceBlock {
    /// The address of the block to replace, from get_preset.
    block: String,
    /// The new model's id from list_models.
    model: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct MoveBlock {
    /// The address of the block to move, from get_preset.
    block: String,
    /// The signal path to put it in, like "G1".
    group: String,
    /// The address of the block to put it in front of. Leave out to put it last in the group.
    before: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SetRouting {
    /// gtrSeries, gtrParallel1, gtrParallel2 or gtrSplit for the instrument input, micSeries, micParallel1 or micSplit for the mic/line input, and gtrMicSeries, gtrMicParallel, gtrMicMix, gtrMicMix2 or gtrMicMix3 for both.
    routing: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct UseSavedBlock {
    /// The address of the block to replace, from get_preset.
    block: String,
    /// The model the block was saved under, from the block_presets area of read_unit.
    model: String,
    /// Its place in that model's list there, counted from 0.
    index: u32,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct AssignFootswitch {
    /// From 1 to 8, as use_control numbers them.
    #[schemars(range(min = 1, max = 8))]
    footswitch: u32,
    /// 1, or 2 for the second page of effects.
    #[serde(default = "first")]
    #[schemars(range(min = 1, max = 2))]
    page: u32,
    /// Which of its functions to replace, from 1. One more than it has adds another. Leave out for a footswitch that is free.
    position: Option<u32>,
    function: FootswitchFunction,
    /// The text on its display. Leave out for the unit's own.
    #[serde(default)]
    label: String,
    #[serde(default = "red")]
    color: Color,
    /// The color while it is off.
    #[serde(default = "off")]
    color_off: Color,
    /// On only while it is held down.
    #[serde(default)]
    momentary: bool,
}

/// Fender's own choice for a new footswitch, and [`off`] too.
fn red() -> Color {
    Color::Red
}

fn off() -> Color {
    Color::Off
}

fn first() -> u32 {
    1
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(tag = "does", rename_all = "snake_case")]
enum FootswitchFunction {
    /// Load a scene.
    Scene {
        /// The scene's name, its number from 1, or "base".
        scene: String,
    },
    /// Turn blocks on and off together.
    Bypass {
        /// Their addresses from get_preset.
        blocks: Vec<String>,
    },
    /// Change a setting between two values.
    Parameter {
        block: String,
        parameter: String,
        on: ParameterValue,
        off: ParameterValue,
    },
    Looper {
        action: LooperAction,
    },
    /// Send a MIDI control change to other gear.
    MidiControl {
        channel: u32,
        controller: u32,
        on: u32,
        off: u32,
    },
    /// Switch the amp control jack: 1 is the tip and 2 the ring.
    AmpControl {
        output: u32,
    },
    /// The unit's own JSON for a function, as get_preset shows it under footswitches.
    Raw {
        json: Map<String, Value>,
    },
}

/// In the unit's own order.
#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum LooperAction {
    /// Runs the looper from one footswitch.
    Single,
    PlayStop,
    RecordOverdub,
    OneShot,
    Undo,
    HalfSpeed,
    Reverse,
}

#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Color {
    Off = 0,
    Pink = 1,
    Red = 3,
    Orange = 5,
    Yellow = 7,
    Green = 9,
    Cyan = 11,
    Blue = 13,
    Purple = 15,
    White = 17,
    Dim = 19,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ClearFootswitch {
    /// From 1 to 8.
    #[schemars(range(min = 1, max = 8))]
    footswitch: u32,
    #[serde(default = "first")]
    #[schemars(range(min = 1, max = 2))]
    page: u32,
    /// Which of its functions to take off, from 1. Leave out for all of them.
    position: Option<u32>,
}

#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ExpressionPedal {
    #[serde(rename = "expression_1")]
    One,
    #[serde(rename = "expression_2")]
    Two,
    /// Moved by MIDI only.
    #[serde(rename = "midi_expression_1")]
    MidiOne,
    #[serde(rename = "midi_expression_2")]
    MidiTwo,
    ToeSwitch,
}

impl From<ExpressionPedal> for Pedal {
    fn from(pedal: ExpressionPedal) -> Self {
        match pedal {
            ExpressionPedal::One => Pedal::One,
            ExpressionPedal::Two => Pedal::Two,
            ExpressionPedal::MidiOne => Pedal::MidiOne,
            ExpressionPedal::MidiTwo => Pedal::MidiTwo,
            ExpressionPedal::ToeSwitch => Pedal::ToeSwitch,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct AssignExpression {
    pedal: ExpressionPedal,
    /// The block's address from get_preset. The toe switch turns it on and off, and takes nothing more.
    block: String,
    /// The setting that a pedal moves.
    parameter: Option<String>,
    /// The setting's value with the heel down.
    heel: Option<f64>,
    /// The setting's value with the toe down.
    toe: Option<f64>,
    /// Turn the block off when the pedal rests at this end, as for a wah.
    #[serde(default)]
    off_at: Rest,
}

#[derive(Clone, Copy, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Rest {
    #[default]
    Never,
    Heel,
    Toe,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ClearExpression {
    pedal: ExpressionPedal,
    /// Which of the things it moves to let go of, from 1. Leave out for all of them.
    position: Option<u32>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct MovePreset {
    /// The user slot it is in.
    slot: u32,
    /// The name of the preset in it.
    name: String,
    /// The user slot to put it in.
    to: u32,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct LoadSong {
    /// The song's place in the songs area of read_unit, from 1.
    song: u32,
    /// Which of the song's presets, from 1.
    #[serde(default = "first")]
    position: u32,
    /// Throw away unsaved edits to the preset playing now.
    #[serde(default)]
    discard_edits: bool,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ReadUnit {
    area: UnitArea,
    /// Which song or setlist, from 1. Only for the song and setlist areas.
    slot: Option<u32>,
    /// Only for block_presets, which is long without it: part of a model's id or of a block's name.
    query: Option<String>,
}

#[derive(Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum UnitArea {
    /// Display, tuner display, save prompt and the like.
    Preferences,
    /// Layouts, LEDs, tap tempo, colors, and what a scene change does to unsaved edits.
    Footswitches,
    Inputs,
    Outputs,
    /// Pedals, toe switch and the amp control jack.
    Expression,
    Usb,
    Midi,
    Wifi,
    Bluetooth,
    /// Every channel, the global EQ and the master level.
    Mixer,
    /// The note it hears.
    Tuner,
    Looper,
    /// The list of songs.
    Songs,
    /// The presets of one song.
    Song,
    /// The list of setlists.
    Setlists,
    /// The songs of one setlist.
    Setlist,
    Favorites,
    /// Blocks saved with their settings.
    BlockPresets,
    /// Impulse responses.
    UserIrs,
    /// Whether there is a card, and the backups on it.
    SdCard,
    /// Versions, uptime and restarts.
    System,
}

impl From<UnitArea> for Area {
    fn from(area: UnitArea) -> Self {
        match area {
            UnitArea::Preferences => Area::Preferences,
            UnitArea::Footswitches => Area::Footswitches,
            UnitArea::Inputs => Area::Inputs,
            UnitArea::Outputs => Area::Outputs,
            UnitArea::Expression => Area::Expression,
            UnitArea::Usb => Area::Usb,
            UnitArea::Midi => Area::Midi,
            UnitArea::Wifi => Area::Wifi,
            UnitArea::Bluetooth => Area::Bluetooth,
            UnitArea::Mixer => Area::Mixer,
            UnitArea::Tuner => Area::Tuner,
            UnitArea::Looper => Area::Looper,
            UnitArea::Songs => Area::Songs,
            UnitArea::Song => Area::Song,
            UnitArea::Setlists => Area::Setlists,
            UnitArea::Setlist => Area::Setlist,
            UnitArea::Favorites => Area::Favorites,
            UnitArea::BlockPresets => Area::BlockPresets,
            UnitArea::UserIrs => Area::UserIrs,
            UnitArea::SdCard => Area::SdCard,
            UnitArea::System => Area::System,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct FindCommands {
    /// Words to look for in the name, the area and the notes, like "tuner" or "song color". Leave out for all of them.
    #[serde(default)]
    query: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SendCommand {
    /// The command's name from find_commands.
    command: String,
    /// Every field find_commands lists for it, by name.
    #[serde(default)]
    fields: Map<String, Value>,
    /// Only for a command that takes something away: the name or words it asks for, once the user has agreed.
    confirm: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct MeasureLoudness {
    /// Their names, their numbers from 1, or "base". Leave out for the base scene and every other.
    scenes: Option<Vec<String>>,
    /// Measure these stored user presets instead of the one playing, each in all its scenes. Loads them one after another, and then the first one again.
    slots: Option<Vec<u32>>,
    #[serde(flatten)]
    player: Player,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct MatchLoudness {
    targets: Vec<Target>,
    #[serde(flatten)]
    player: Player,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Target {
    /// The scene's name, its number from 1, or "base".
    scene: String,
    /// How loud it should be, like -17.5. 3 more is clearly louder, as for a lead.
    lufs: f64,
}

/// What plays through the preset.
#[derive(Deserialize, schemars::JsonSchema)]
struct Player {
    /// One of the user's own guitars from list_guitars, which says more than the pickups do.
    guitar: Option<String>,
    /// Without a guitar, the kind that plays. Pick the one nearest to the user's.
    #[serde(default)]
    pickups: Pickups,
    /// How much to turn the guitar down, in dB. 10 or 20 shows whether an amp loses its level with a weaker guitar.
    #[serde(default)]
    #[schemars(range(min = 0, max = 40))]
    quieter_db: f64,
}

impl Player {
    fn guitar(self, guitars: &Guitars) -> Result<Guitar, Error> {
        if !(0.0..=40.0).contains(&self.quieter_db) {
            return Err(Error::Invalid(
                "The guitar can be turned down by 0 to 40 dB.".into(),
            ));
        }
        let guitar = match self.guitar {
            Some(name) => Guitar::Own(guitars.read(&name)?),
            None => self.pickups.into(),
        };
        Ok(if self.quieter_db > 0.0 {
            guitar.quieter(self.quieter_db)
        } else {
            guitar
        })
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct RecordGuitar {
    /// What to call it, like "KKV bridge drop D".
    name: String,
    /// From 4 to 30. Every scene that is measured with it takes that long.
    #[serde(default = "ten")]
    #[schemars(range(min = 4, max = 30))]
    seconds: u32,
    /// Write over the recording that has this name.
    #[serde(default)]
    replace: bool,
}

fn ten() -> u32 {
    10
}

#[derive(Clone, Copy, Default, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Pickups {
    #[default]
    SingleCoil,
    Humbucker,
}

impl From<Pickups> for Guitar {
    fn from(pickups: Pickups) -> Self {
        match pickups {
            Pickups::SingleCoil => Guitar::SingleCoil,
            Pickups::Humbucker => Guitar::Humbucker,
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Level {
    /// From 0 to 1.
    level: f64,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Tempo {
    /// From 20 to 300.
    bpm: f64,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Name {
    name: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct SavePreset {
    /// The user slot to store it in.
    slot: u32,
    /// The name of the preset in that slot now, which this overwrites. Leave out only for an empty slot.
    replaces: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ClearPreset {
    /// The user slot to empty.
    slot: u32,
    /// The name of the preset in it.
    name: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ExportPreset {
    /// The user slot to export.
    slot: u32,
    /// The full path of a new file, ending in .preset.
    path: PathBuf,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ImportPreset {
    /// The full path of a .preset file, a backup from list_backups, or a preset's JSON.
    path: PathBuf,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct TakeSnapshot {
    /// A word or two to know it by, like "before more gain".
    #[serde(default)]
    label: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct PresetFile {
    /// The full path of a snapshot, backup or export.
    path: PathBuf,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ComparePresets {
    first: Source,
    second: Source,
}

/// Where a preset is read from.
#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Source {
    /// The one playing now, unsaved edits included.
    Playing,
    /// A user slot, as it is stored.
    Slot(u32),
    /// The full path of a snapshot, backup or export.
    File(PathBuf),
}

impl Source {
    fn read(self, unit: &mut Unit) -> Result<Preset, Error> {
        match self {
            Source::Playing => unit.whole(),
            Source::Slot(slot) => unit.stored(slot),
            Source::File(path) => {
                Preset::read_file(&fs::read(absolute(path).map_err(Error::Invalid)?)?)
            }
        }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Midi {
    control: Control,
    /// For a switch, 127 is on or pressed and 0 is off. For volume and expression, the position from 0 to 127.
    #[schemars(range(min = 0, max = 127))]
    value: u8,
}

#[derive(Debug, Clone, Copy, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Control {
    #[serde(rename = "footswitch_1")]
    Footswitch1,
    #[serde(rename = "footswitch_2")]
    Footswitch2,
    #[serde(rename = "footswitch_3")]
    Footswitch3,
    #[serde(rename = "footswitch_4")]
    Footswitch4,
    #[serde(rename = "footswitch_5")]
    Footswitch5,
    #[serde(rename = "footswitch_6")]
    Footswitch6,
    #[serde(rename = "footswitch_7")]
    Footswitch7,
    #[serde(rename = "footswitch_8")]
    Footswitch8,
    #[serde(rename = "expression_1")]
    Expression1,
    #[serde(rename = "expression_2")]
    Expression2,
    MasterVolume,
    TapTempo,
    Tuner,
    NextSong,
    PreviousSong,
    LooperRecordOverdub,
    LooperPlayStop,
    LooperOneShot,
    LooperUndo,
    LooperHalfSpeed,
    LooperReverse,
}

impl Control {
    fn controller(self) -> u8 {
        match self {
            Control::Expression1 => 1,
            Control::Expression2 => 2,
            Control::MasterVolume => 7,
            Control::Footswitch1 => 21,
            Control::Footswitch2 => 22,
            Control::Footswitch3 => 23,
            Control::Footswitch4 => 24,
            // The unit's chart skips 25.
            Control::Footswitch5 => 26,
            Control::Footswitch6 => 27,
            Control::Footswitch7 => 28,
            Control::Footswitch8 => 29,
            Control::TapTempo => 64,
            Control::Tuner => 68,
            Control::NextSong => 69,
            Control::PreviousSong => 70,
            Control::LooperRecordOverdub => 103,
            Control::LooperPlayStop => 104,
            Control::LooperOneShot => 105,
            Control::LooperUndo => 106,
            Control::LooperHalfSpeed => 107,
            Control::LooperReverse => 108,
        }
    }
}

#[tool_router]
impl Server {
    pub fn new(device: Device, folders: Folders, simulated: bool) -> Self {
        Self {
            device: Arc::new(device),
            folders,
            simulated,
        }
    }

    #[tool(
        description = "Whether the Tone Master Pro is connected, its firmware, and which preset is playing.",
        annotations(
            title = "Status",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn status(&self) -> Reply {
        let simulated = self.simulated;
        let status = self.ask(move |unit| {
            let state = unit.state()?;
            let mut status = json!({
                "connected": true,
                "firmware": state.firmware,
                "preset": state.name,
                "bank": state.loaded.map(|l| bank_name(l.bank)),
                "slot": state.loaded.map(|l| l.slot),
                "unsaved_edits": state.dirty,
            });
            let known = catalog::firmware();
            if !state.firmware.as_ref().is_some_and(|f| known.contains(f)) {
                status["warning"] = json!(format!(
                    "bintmp knows firmware {}. On another one, model ids, limits and messages can differ.",
                    known.join(" and ")
                ));
            }
            if simulated {
                status["simulated"] = json!(true);
            }
            Ok(status.to_string())
        });
        match status.await? {
            Err(why @ (Error::NotFound | Error::Busy | Error::NoPermission | Error::NotReady)) => {
                Ok(json!({ "connected": false, "why": why.to_string() }).to_string())
            }
            status => status.map_err(|e| e.to_string()),
        }
    }

    #[tool(
        description = "The presets in the user bank (My Presets) or the factory bank, with their slot numbers.",
        annotations(
            title = "List presets",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_presets(
        &self,
        Parameters(ListPresets { bank, query }): Parameters<ListPresets>,
    ) -> Reply {
        self.run(move |unit| {
            let names = unit.list(bank.into())?;
            let query = query.unwrap_or_default().to_lowercase();
            let presets: Vec<_> = names
                .iter()
                .zip(1..)
                .filter(|(name, _)| !is_empty(name) && name.to_lowercase().contains(&query))
                .map(|(name, slot)| json!({ "slot": slot, "name": name }))
                .collect();
            let empty = names.iter().zip(1..).find(|(name, _)| is_empty(name));
            Ok(json!({
                "presets": presets,
                "slots": names.len(),
                "first_empty_slot": empty.map(|(_, slot)| slot),
            })
            .to_string())
        })
        .await
    }

    #[tool(
        description = "Load a preset, which plays at once. Refuses when the current one has unsaved edits, unless told to discard them.",
        annotations(
            title = "Load a preset",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn load_preset(
        &self,
        Parameters(LoadPreset {
            bank,
            slot,
            discard_edits,
        }): Parameters<LoadPreset>,
    ) -> Reply {
        let target = Location {
            bank: bank.into(),
            slot,
        };
        self.run(move |unit| unit.load(target, discard_edits).map(|p| describe(&p)))
            .await
    }

    #[tool(
        description = "A preset's blocks in signal order with all their settings, its scenes, level and tempo. Without a slot, the one playing now.",
        annotations(
            title = "Read a preset",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_preset(
        &self,
        Parameters(GetPreset { slot, raw }): Parameters<GetPreset>,
    ) -> Reply {
        self.run(move |unit| {
            let preset = match slot {
                Some(slot) => unit.stored(slot)?,
                None => unit.playing()?,
            };
            Ok(if raw {
                preset.json().to_string()
            } else {
                describe(&preset)
            })
        })
        .await
    }

    #[tool(
        description = "Look for mistakes in stored user presets, from their settings alone: noise gates that cut off chords, sound going through two cabinets, amp heads without one, footswitches for blocks or scenes that are gone, scenes no footswitch loads or that sound like the base scene. Loads and changes nothing. What is worth a look can be meant that way, so ask before fixing it.",
        annotations(
            title = "Check presets",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn check_presets(
        &self,
        Parameters(CheckPresets { slots }): Parameters<CheckPresets>,
    ) -> Reply {
        self.run(move |unit| {
            let slots = match slots {
                Some(slots) => slots,
                None => (1..)
                    .zip(unit.list(Bank::User)?)
                    .filter(|(_, name)| !is_empty(name))
                    .map(|(slot, _)| slot)
                    .collect(),
            };
            let (mut found, mut fine) = (Vec::new(), Vec::new());
            for slot in slots {
                let preset = unit.stored(slot)?;
                let findings = check(&preset);
                let mut listed = json!({ "slot": slot, "name": preset.name() });
                if findings.is_empty() {
                    fine.push(listed);
                } else {
                    listed["findings"] = json!(findings);
                    found.push(listed);
                }
            }
            Ok(json!({ "presets": found, "nothing_found": fine }).to_string())
        })
        .await
    }

    #[tool(
        description = "Note which guitar, tuning and pickup a preset is for, and anything else to remember on stage, for gig_sheet. Kept on this computer by the preset's name, and not on the unit. A field that is left out stays as it was, and an empty one is cleared. Answers with all notes.",
        annotations(
            title = "Save preset notes",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn save_preset_notes(
        &self,
        Parameters(SavePresetNotes { notes }): Parameters<SavePresetNotes>,
    ) -> Reply {
        let new = notes.into_iter().map(|n| (n.preset, n.note)).collect();
        let notes = notes::save(&self.folders.notes, new).map_err(|e| e.to_string())?;
        Ok(json!({ "notes": notes }).to_string())
    }

    #[tool(
        description = "Write a page to print for a gig: each song of a setlist with its presets, what every footswitch does, how far the unit shifts the pitch, and the guitar, tuning and pickup from save_preset_notes. Presets without notes are listed in the answer, so ask about those. Loads nothing.",
        annotations(
            title = "Write a gig sheet",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn gig_sheet(
        &self,
        Parameters(GigSheet { path, setlist }): Parameters<GigSheet>,
    ) -> Reply {
        let path = absolute(path)?;
        if path.extension().is_none_or(|e| e != "html") {
            return Err("The file's name has to end in .html.".into());
        }
        let notes = notes::read(&self.folders.notes).map_err(|e| e.to_string())?;
        self.run(move |unit| {
            let (title, entries) = match setlist {
                Some(wanted) => {
                    let (at, name) = sheet::find_setlist(unit, &wanted)?;
                    (name, sheet::of_setlist(unit, at, &notes)?)
                }
                None => ("Presets".into(), sheet::of_presets(unit, &notes)?),
            };
            if entries.is_empty() {
                return Err(Error::Invalid(format!("{title} has nothing in it.")));
            }
            let mut file = fs::File::create_new(&path)?;
            file.write_all(sheet::page(&title, &entries).as_bytes())?;
            let parts = entries.iter().flat_map(|entry| &entry.parts);
            let mut bare: Vec<_> = parts
                .filter(|part| part.note == Note::default())
                .map(|part| part.preset.name())
                .collect();
            bare.sort_unstable();
            bare.dedup();
            let count = entries.len();
            Ok(json!({ "file": path, "entries": count, "without_notes": bare }).to_string())
        })
        .await
    }

    #[tool(
        description = "Find amps, cabinets, pedals and effects to use in a preset. A combo or half stack brings its own cabinet, and an amp head needs a cabinet block after it.",
        annotations(
            title = "Find models",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_models(&self, Parameters(ListModels { query }): Parameters<ListModels>) -> Reply {
        const MOST: usize = 60;
        let query = query.to_lowercase();
        let found: Vec<_> = catalog::models()
            .filter(|m| {
                let kind = m.kind.as_deref().unwrap_or_default();
                let models = m.models.as_deref().unwrap_or_default();
                let text = format!("{} {} {models} {} {kind}", m.id, m.name, m.category);
                let text = text.to_lowercase();
                query.split_whitespace().all(|word| text.contains(word))
            })
            .collect();
        let shown: Vec<_> = found
            .iter()
            .take(MOST)
            .map(|m| {
                let mut model = json!(m);
                model["processing"] = json!(catalog::cost(&m.id));
                model
            })
            .collect();
        Ok(json!({
            "found": found.len(),
            "models": shown,
            "processing_budget": catalog::budget(),
        })
        .to_string())
    }

    #[tool(
        description = "Change to one of the preset's scenes, or back to the base scene.",
        annotations(
            title = "Load a scene",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn load_scene(
        &self,
        Parameters(LoadScene {
            scene,
            discard_edits,
        }): Parameters<LoadScene>,
    ) -> Reply {
        self.run(move |unit| {
            let slot = find_scene(&unit.playing()?, &scene)?;
            answer(unit, |unit| unit.load_scene(slot, discard_edits))
        })
        .await
    }

    #[tool(
        description = "Add a scene to the preset playing now, made from how it sounds. Not saved. It gets its own copy of every block's settings, so changes made in the base scene afterwards do not reach it. Load it to change it. Put it on a footswitch with assign_footswitch.",
        annotations(
            title = "Create a scene",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn create_scene(
        &self,
        Parameters(CreateScene { name, copy }): Parameters<CreateScene>,
    ) -> Reply {
        self.run(move |unit| {
            let copy = match copy {
                Some(scene) => Some(find_scene(&unit.playing()?, &scene)?),
                None => None,
            };
            answer(unit, |unit| unit.create_scene(&name, copy))
        })
        .await
    }

    #[tool(
        description = "Rename a scene of the preset playing now. Not saved.",
        annotations(
            title = "Rename a scene",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn rename_scene(
        &self,
        Parameters(RenameScene { scene, name }): Parameters<RenameScene>,
    ) -> Reply {
        self.run(move |unit| {
            let slot = find_scene(&unit.playing()?, &scene)?;
            answer(unit, |unit| unit.rename_scene(slot, &name))
        })
        .await
    }

    #[tool(
        description = "Delete a scene from the preset playing now. Only in the base scene. Not saved. It is taken off its footswitches, and those of later scenes follow them.",
        annotations(
            title = "Delete a scene",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn delete_scene(&self, Parameters(SceneName { scene }): Parameters<SceneName>) -> Reply {
        self.run(move |unit| {
            let slot = find_scene(&unit.playing()?, &scene)?;
            answer(unit, |unit| unit.delete_scene(slot))
        })
        .await
    }

    #[tool(
        description = "Change the order of the scenes in the preset playing now. Only in the base scene. Not saved. Footswitches stay on the scenes they were on.",
        annotations(
            title = "Move a scene",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn move_scene(
        &self,
        Parameters(MoveScene { scene, to }): Parameters<MoveScene>,
    ) -> Reply {
        self.run(move |unit| {
            let from = find_scene(&unit.playing()?, &scene)?;
            answer(unit, |unit| unit.move_scene(from, to.wrapping_sub(1)))
        })
        .await
    }

    #[tool(
        description = "Give a block settings of its own in the current scene, so changes to it stay in that scene, or take them away again. Blocks without them follow the base scene. A scene made with create_scene has them for every block already.",
        annotations(
            title = "Edit a block per scene",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn edit_block_in_scene(
        &self,
        Parameters(EditInScene { block, own }): Parameters<EditInScene>,
    ) -> Reply {
        self.run(move |unit| {
            if !own {
                unit.share_in_scene(&block)?;
                return Ok(format!("{block} follows the preset in this scene."));
            }
            unit.edit_in_scene(&block)?;
            Ok(format!(
                "{block} now has settings of its own in this scene."
            ))
        })
        .await
    }

    #[tool(
        description = "Change settings on the blocks of the preset playing now, heard at once and not saved. Give a value of the same kind and scale as the one get_preset shows. Most knobs go from 0 to 1, and some are in dB, Hz or ms. The unit does not limit what it is given.",
        annotations(
            title = "Change settings",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn set_parameters(
        &self,
        Parameters(SetParameters { changes }): Parameters<SetParameters>,
    ) -> Reply {
        let wanted = changes
            .into_iter()
            .map(|c| (c.block, c.parameter, json!(c.value)))
            .collect();
        self.run(move |unit| Ok(json!({ "changed": unit.set(wanted)? }).to_string()))
            .await
    }

    #[tool(
        description = "Add a block to the preset playing now, with its default settings. Only in the base scene. Not saved. It is turned on in every scene, so turn it off in those that should not have it.",
        annotations(
            title = "Add a block",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn add_block(
        &self,
        Parameters(AddBlock {
            model,
            group,
            before,
        }): Parameters<AddBlock>,
    ) -> Reply {
        self.run(move |unit| answer(unit, |unit| unit.insert(&group, before.as_deref(), &model)))
            .await
    }

    #[tool(
        description = "Copy blocks into the preset playing now from another preset, stored or in a file, with their settings, scene by scene, and the footswitches and pedals that use only them. Only in the base scene. Not saved. A footswitch that is taken here is left alone, and left_out says so.",
        annotations(
            title = "Copy blocks",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn copy_blocks(
        &self,
        Parameters(CopyBlocks {
            from,
            blocks,
            scene,
            group,
            before,
            only_in_scenes,
        }): Parameters<CopyBlocks>,
    ) -> Reply {
        self.run(move |unit| {
            let from = from.read(unit)?;
            let playing = unit.playing()?;
            let only_in = only_in_scenes.map(|scenes| {
                let found = scenes.iter().map(|scene| find_scene(&playing, scene));
                found.collect::<Result<Vec<_>, _>>()
            });
            let copy = Copy {
                blocks,
                scene: scene.map(|scene| find_scene(&from, &scene)).transpose()?,
                group,
                before,
                only_in: only_in.transpose()?,
            };
            let copied = unit.copy_blocks(&from, &copy)?;
            let mut answer = changes(&playing, &copied.preset);
            answer["copied"] = copied
                .blocks
                .iter()
                .map(|(from, to)| json!({ "from": from, "to": to }))
                .collect();
            if !copied.assigned.is_empty() {
                answer["assigned"] = json!(copied.assigned);
            }
            if !copied.left.is_empty() {
                answer["left_out"] = copied
                    .left
                    .iter()
                    .map(|(what, why)| json!({ "what": what, "why": why }))
                    .collect();
            }
            Ok(answer.to_string())
        })
        .await
    }

    #[tool(
        description = "Swap a block for another model, with its default settings. Only in the base scene. Not saved. The new one is turned on in every scene, and footswitches and pedals that used the old block may lose track of it: assignments_without_a_block lists those that did.",
        annotations(
            title = "Replace a block",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn replace_block(
        &self,
        Parameters(ReplaceBlock { block, model }): Parameters<ReplaceBlock>,
    ) -> Reply {
        self.run(move |unit| answer(unit, |unit| unit.replace(&block, &model)))
            .await
    }

    #[tool(
        description = "Take a block out of the preset playing now. Only in the base scene. Not saved. assignments_without_a_block lists the footswitches and pedals that still use it. To turn one off instead, set its bypass.",
        annotations(
            title = "Remove a block",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn remove_block(
        &self,
        Parameters(BlockAddress { block }): Parameters<BlockAddress>,
    ) -> Reply {
        self.run(move |unit| answer(unit, |unit| unit.remove(&block)))
            .await
    }

    #[tool(
        description = "Move a block along the signal path, or to another one, with its settings. Only in the base scene. Not saved.",
        annotations(
            title = "Move a block",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn move_block(
        &self,
        Parameters(MoveBlock {
            block,
            group,
            before,
        }): Parameters<MoveBlock>,
    ) -> Reply {
        self.run(move |unit| {
            answer(unit, |unit| {
                unit.move_block(&block, &group, before.as_deref())
            })
        })
        .await
    }

    #[tool(
        description = "Change how the signal paths of the preset playing now run: in series, in parallel, split, or with the mic/line input. Only in the base scene. Not saved. Blocks can move to another group, and it says which did not survive.",
        annotations(
            title = "Set the routing",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn set_routing(
        &self,
        Parameters(SetRouting { routing }): Parameters<SetRouting>,
    ) -> Reply {
        self.run(move |unit| {
            let before = unit.playing()?;
            let (after, lost) = unit.set_routing(&routing)?;
            let mut changed = changes(&before, &after);
            changed["blocks_lost"] = json!(lost);
            Ok(changed.to_string())
        })
        .await
    }

    #[tool(
        description = "Swap a block for one saved on the unit, settings and all. Only in the base scene. Not saved.",
        annotations(
            title = "Use a saved block",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn use_saved_block(
        &self,
        Parameters(UseSavedBlock {
            block,
            model,
            index,
        }): Parameters<UseSavedBlock>,
    ) -> Reply {
        self.run(move |unit| answer(unit, |unit| unit.use_saved_block(&block, &model, index)))
            .await
    }

    #[tool(
        description = "Put a scene, blocks, a setting, the looper or MIDI on a footswitch of the preset playing now. Not saved. One footswitch can do five things at once.",
        annotations(
            title = "Assign a footswitch",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn assign_footswitch(
        &self,
        Parameters(assignment): Parameters<AssignFootswitch>,
    ) -> Reply {
        self.run(move |unit| {
            let switch = Switch {
                number: assignment.footswitch,
                page: assignment.page,
            };
            let look = Look {
                label: assignment.label,
                color: assignment.color as u32,
                color_off: assignment.color_off as u32,
                momentary: assignment.momentary,
            };
            let function = match assignment.function {
                FootswitchFunction::Scene { scene } => {
                    Function::Scene(find_scene(&unit.playing()?, &scene)?)
                }
                FootswitchFunction::Bypass { blocks } => Function::Bypass(blocks),
                FootswitchFunction::Parameter {
                    block,
                    parameter,
                    on,
                    off,
                } => Function::Parameter {
                    block,
                    parameter,
                    on: json!(on),
                    off: json!(off),
                },
                FootswitchFunction::Looper { action } => Function::Looper(action as u32),
                FootswitchFunction::MidiControl {
                    channel,
                    controller,
                    on,
                    off,
                } => Function::MidiControl {
                    channel,
                    controller,
                    on,
                    off,
                },
                FootswitchFunction::AmpControl { output } => Function::AmpControl(output),
                FootswitchFunction::Raw { json } => Function::Raw(json.into()),
            };
            answer(unit, |unit| {
                unit.assign_footswitch(switch, assignment.position, &function, &look)
            })
        })
        .await
    }

    #[tool(
        description = "Take what a footswitch does off it, in the preset playing now. Not saved.",
        annotations(
            title = "Clear a footswitch",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn clear_footswitch(
        &self,
        Parameters(ClearFootswitch {
            footswitch,
            page,
            position,
        }): Parameters<ClearFootswitch>,
    ) -> Reply {
        self.run(move |unit| {
            let switch = Switch {
                number: footswitch,
                page,
            };
            answer(unit, |unit| unit.clear_footswitch(switch, position))
        })
        .await
    }

    #[tool(
        description = "Let an expression pedal move a setting between two values, or the toe switch turn a block on and off, in the preset playing now. Not saved.",
        annotations(
            title = "Assign an expression pedal",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn assign_expression(
        &self,
        Parameters(assignment): Parameters<AssignExpression>,
    ) -> Reply {
        let range = match (assignment.parameter, assignment.heel, assignment.toe) {
            (Some(parameter), Some(heel), Some(toe)) => Some(Range {
                parameter,
                heel,
                toe,
                rest: assignment.off_at as u32,
            }),
            (None, None, None) => None,
            _ => return Err("Give the parameter, heel and toe together.".into()),
        };
        self.run(move |unit| {
            let pedal = assignment.pedal.into();
            answer(unit, |unit| {
                unit.assign_expression(pedal, &assignment.block, range.as_ref())
            })
        })
        .await
    }

    #[tool(
        description = "Take what an expression pedal or the toe switch does off it, in the preset playing now. Not saved.",
        annotations(
            title = "Clear an expression pedal",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn clear_expression(
        &self,
        Parameters(ClearExpression { pedal, position }): Parameters<ClearExpression>,
    ) -> Reply {
        self.run(move |unit| answer(unit, |unit| unit.clear_expression(pedal.into(), position)))
            .await
    }

    #[tool(
        description = "Set the output level of the preset playing now. Not saved.",
        annotations(
            title = "Set the preset level",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn set_preset_level(&self, Parameters(Level { level }): Parameters<Level>) -> Reply {
        self.run(move |unit| Ok(json!(unit.set_level(level)?).to_string()))
            .await
    }

    #[tool(
        description = "Measure how loud scenes of the preset playing now are, by playing a recorded guitar through them over USB. Use it to match scenes: each has its LUFS, its peak, and how much louder it is than the first one. It takes 8 seconds a scene, or 2 more than the user's own recording, and meanwhile the unit plays the recording quietly and the user's guitar is silent, so tell the user first. It changes no setting, but the unit counts the preset as edited afterwards.",
        annotations(
            title = "Measure loudness",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn measure_loudness(
        &self,
        Parameters(MeasureLoudness {
            scenes,
            slots,
            player,
        }): Parameters<MeasureLoudness>,
    ) -> Reply {
        let guitars = self.guitars();
        self.run(move |unit| {
            let guitar = player.guitar(&guitars)?;
            if let Some(slots) = slots {
                if scenes.is_some() || slots.is_empty() {
                    return Err(Error::Invalid(
                        "Give the slots to measure in all their scenes, or scenes of the preset playing now.".into(),
                    ));
                }
                let presets: Vec<_> = unit
                    .measure_slots(&slots, &guitar)?
                    .into_iter()
                    .map(|preset| {
                        let mut listed = json!({ "slot": preset.slot, "name": preset.name });
                        match preset.loudness {
                            Ok(measured) => {
                                listed["loudness"] = compared(&preset.scenes, &measured);
                            }
                            Err(why) => listed["not_measured"] = json!(why),
                        }
                        listed
                    })
                    .collect();
                return Ok(json!({ "presets": presets }).to_string());
            }
            let preset = unit.playing()?;
            let slots = match scenes {
                Some(scenes) if scenes.is_empty() => {
                    return Err(Error::Invalid("Say which scenes to measure.".into()));
                }
                Some(scenes) => scenes
                    .iter()
                    .map(|scene| find_scene(&preset, scene))
                    .collect::<Result<Vec<_>, _>>()?,
                None => [BASE_SCENE]
                    .into_iter()
                    .chain(0..preset.scenes().len() as u32)
                    .collect(),
            };
            let measured = unit.measure(&slots, &guitar)?;
            let names: Vec<_> = slots.iter().map(|slot| named(&preset, *slot)).collect();
            Ok(json!({ "loudness": compared(&names, &measured) }).to_string())
        })
        .await
    }

    #[tool(
        description = "Bring scenes of the preset playing now to a loudness, with the output level of the amps that play in them, which leaves the tone alone. It measures, turns up or down and measures again, with the guitar silent meanwhile, so tell the user first. Not saved. It stops short of clipping, and says what held a scene back.",
        annotations(
            title = "Match loudness",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn match_loudness(
        &self,
        Parameters(MatchLoudness { targets, player }): Parameters<MatchLoudness>,
    ) -> Reply {
        let guitars = self.guitars();
        self.run(move |unit| {
            let guitar = player.guitar(&guitars)?;
            let preset = unit.playing()?;
            let mut wanted: Vec<(u32, f64)> = Vec::new();
            for target in targets {
                let scene = find_scene(&preset, &target.scene)?;
                if wanted.iter().any(|(other, _)| *other == scene) {
                    return Err(Error::Invalid(format!("{} is there twice.", target.scene)));
                }
                wanted.push((scene, target.lufs));
            }
            if wanted.is_empty() {
                return Err(Error::Invalid("Say which scenes to match.".into()));
            }
            let matched: Vec<_> = unit
                .match_loudness(wanted, &guitar)?
                .into_iter()
                .map(|scene| {
                    let mut listed = json!({
                        "scene": named(&preset, scene.scene),
                        "wanted_lufs": scene.wanted,
                        "lufs_before": tenths(scene.before.lufs),
                        "lufs": tenths(scene.after.lufs),
                        "peak_dbfs": tenths(scene.after.peak_dbfs),
                        "changed": scene.changes,
                    });
                    if scene.after.peak_dbfs > -1.0 {
                        listed["warning"] = json!("The peaks are close to clipping.");
                    }
                    match scene.held_back {
                        Some(Limit::Amp) => {
                            listed["held_back"] = json!("The amp's output level is all the way up. Raise the preset level, or bring the other scenes down to this one.");
                        }
                        Some(Limit::Peak) => {
                            listed["held_back"] = json!("Any louder, and the peaks would clip. Bring the other scenes down to this one.");
                        }
                        None => {}
                    }
                    listed
                })
                .collect();
            Ok(json!({ "matched": matched }).to_string())
        })
        .await
    }

    #[tool(
        description = "Record the user's guitar through the unit, before the preset, to measure with it later. It starts at once, so have them ready to play first, and ask them to play as they do in the preset. Silence before and after is cut.",
        annotations(
            title = "Record a guitar",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn record_guitar(
        &self,
        Parameters(RecordGuitar {
            name,
            seconds,
            replace,
        }): Parameters<RecordGuitar>,
    ) -> Reply {
        let guitars = self.guitars();
        self.run(move |unit| {
            // Before anyone plays for nothing.
            guitars.path(&name)?;
            if !replace {
                guitars.refuse_taken(&name)?;
            }
            let recorded = unit.record_guitar(seconds)?;
            let path = guitars.write(&name, &recorded, replace)?;
            let peak = recorded.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
            let mut answer = json!({
                "guitar": name.trim(),
                "seconds": tenths(recorded.len() as f64 / f64::from(RATE)),
                "peak_dbfs": tenths(20.0 * f64::from(peak).log10()),
                "file": path,
            });
            if peak >= 0.99 {
                answer["warning"] =
                    json!("It clips. Turn the guitar down a little and record again.");
            }
            Ok(answer.to_string())
        })
        .await
    }

    #[tool(
        description = "The user's own guitars that record_guitar has recorded, to measure loudness with.",
        annotations(
            title = "List guitars",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_guitars(&self) -> Reply {
        let guitars = self.guitars().list().map_err(|e| e.to_string())?;
        Ok(json!({ "guitars": guitars }).to_string())
    }

    #[tool(
        description = "Set the tempo that delays and modulation follow. Not saved.",
        annotations(
            title = "Set the tempo",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn set_tempo(&self, Parameters(Tempo { bpm }): Parameters<Tempo>) -> Reply {
        self.run(move |unit| Ok(json!(unit.set_tempo(bpm)?).to_string()))
            .await
    }

    #[tool(
        description = "Rename the preset playing now. The new name is stored with the next save_preset.",
        annotations(
            title = "Rename the preset",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn rename_preset(&self, Parameters(Name { name }): Parameters<Name>) -> Reply {
        self.run(move |unit| {
            unit.rename(&name)?;
            Ok("Renamed, and not saved yet.".into())
        })
        .await
    }

    #[tool(
        description = "Store the preset playing now in a user slot, overwriting what is there. Ask the user first, naming the slot and the preset it replaces. A backup of the old one is kept.",
        annotations(
            title = "Save the preset",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn save_preset(
        &self,
        Parameters(SavePreset { slot, replaces }): Parameters<SavePreset>,
    ) -> Reply {
        self.run(move |unit| {
            let saved = unit.save(slot, replaces.as_deref())?;
            Ok(json!({ "slot": slot, "saved": saved.name, "backup": saved.backup }).to_string())
        })
        .await
    }

    #[tool(
        description = "Empty a user slot. Ask the user first, naming the slot and the preset. A backup is kept.",
        annotations(
            title = "Clear a preset",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn clear_preset(
        &self,
        Parameters(ClearPreset { slot, name }): Parameters<ClearPreset>,
    ) -> Reply {
        self.run(move |unit| {
            let cleared = unit.clear(slot, &name)?;
            Ok(
                json!({ "slot": slot, "cleared": cleared.name, "backup": cleared.backup })
                    .to_string(),
            )
        })
        .await
    }

    #[tool(
        description = "Write a stored user preset to a new .preset file, which Pro Control can import too.",
        annotations(
            title = "Export a preset",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn export_preset(
        &self,
        Parameters(ExportPreset { slot, path }): Parameters<ExportPreset>,
    ) -> Reply {
        let path = absolute(path)?;
        self.run(move |unit| {
            let preset = unit.export(slot, &path)?;
            Ok(format!("{} is in {}.", preset.name(), path.display()))
        })
        .await
    }

    #[tool(
        description = "Store a .preset file in the first empty user slot. To put a backup back where it was, import it, load it, and save it over that slot.",
        annotations(
            title = "Import a preset",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn import_preset(
        &self,
        Parameters(ImportPreset { path }): Parameters<ImportPreset>,
    ) -> Reply {
        let path = absolute(path)?;
        self.run(move |unit| {
            let preset = Preset::from_file(&fs::read(&path)?)?;
            let slot = unit.import(&preset)?;
            Ok(json!({ "slot": slot, "imported": preset.name() }).to_string())
        })
        .await
    }

    #[tool(
        description = "Move a user preset to another slot, at once and for good. Ask the user first. The presets between the two slots shift by one, so their numbers change.",
        annotations(
            title = "Move a preset",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn move_preset(
        &self,
        Parameters(MovePreset { slot, name, to }): Parameters<MovePreset>,
    ) -> Reply {
        self.run(move |unit| {
            let names = unit.move_preset(slot, &name, to)?;
            let between = slot.min(to)..=slot.max(to);
            let moved: Vec<_> = (1..)
                .zip(names)
                .filter(|(slot, _)| between.contains(slot))
                .map(|(slot, name)| json!({ "slot": slot, "name": name }))
                .collect();
            Ok(json!({ "slots_now": moved }).to_string())
        })
        .await
    }

    #[tool(
        description = "Load a preset from a song, which makes the song the current one. set_tempo then sets the song's own tempo, when it has one.",
        annotations(
            title = "Load a song",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn load_song(
        &self,
        Parameters(LoadSong {
            song,
            position,
            discard_edits,
        }): Parameters<LoadSong>,
    ) -> Reply {
        self.run(move |unit| {
            unit.load_song(song, position, discard_edits)
                .map(|p| describe(&p))
        })
        .await
    }

    #[tool(
        description = "Read a part of the unit outside its presets: settings, mixer, songs, setlists, saved blocks, impulse responses, the SD card and more. Settings carry the names of the commands that change them.",
        annotations(
            title = "Read the unit",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn read_unit(
        &self,
        Parameters(ReadUnit { area, slot, query }): Parameters<ReadUnit>,
    ) -> Reply {
        self.run(move |unit| {
            let mut read = unit.read(area.into(), slot)?;
            let blocks = read.pointer_mut("/allBlockPresetsResponse/blockPresetsMap");
            if let (Some(Value::Object(blocks)), Some(query)) = (blocks, query) {
                let query = query.to_lowercase();
                let has = |text: &str| text.to_lowercase().contains(&query);
                blocks.retain(|model, saved| {
                    let mut saved = saved.as_array().into_iter().flatten();
                    has(model) || saved.any(|block| block["name"].as_str().is_some_and(has))
                });
            }
            Ok(read.to_string())
        })
        .await
    }

    #[tool(
        description = "Find the unit's other commands, for all that has no tool of its own: settings, mixer, global EQ, tuner, looper, songs, setlists, favorites, saved blocks, FX loops, amp control, MIDI, backups to the SD card. Send one with send_command.",
        annotations(
            title = "Find commands",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn find_commands(
        &self,
        Parameters(FindCommands { query }): Parameters<FindCommands>,
    ) -> Reply {
        let query = query.to_lowercase();
        let found: Vec<_> = commands::COMMANDS
            .iter()
            .filter(|c| {
                let text = format!("{} {:?} {}", c.name, c.area, c.note).to_lowercase();
                query.split_whitespace().all(|word| text.contains(word))
            })
            .map(command)
            .collect();
        Ok(json!({ "commands": found }).to_string())
    }

    #[tool(
        description = "Send one of the commands from find_commands, and see what it changed. An empty list of changes means that the unit kept things as they were. What it changes outside the preset playing now is stored at once. Ask the user before removing, restoring or resetting anything.",
        annotations(
            title = "Send a command",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn send_command(
        &self,
        Parameters(SendCommand {
            command,
            fields,
            confirm,
        }): Parameters<SendCommand>,
    ) -> Reply {
        self.run(move |unit| {
            unit.command(&command, &fields, confirm.as_deref())
                .map(|sent| sent.to_string())
        })
        .await
    }

    #[tool(
        description = "The backups kept when a preset was overwritten or cleared, and the snapshots taken with take_snapshot, newest first.",
        annotations(
            title = "List backups",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_backups(&self) -> Reply {
        let backups = newest_first(&self.folders.backups).map_err(|e| e.to_string())?;
        let snapshots = newest_first(&self.folders.snapshots).map_err(|e| e.to_string())?;
        Ok(json!({ "backups": backups, "snapshots": snapshots }).to_string())
    }

    #[tool(
        description = "Keep the preset playing now, unsaved edits and all, in a file on this computer, to go back to with restore_snapshot. Do it before a round of changes that the user may want undone. The unit's slots stay as they are. In a scene, the base scene is heard for a moment.",
        annotations(
            title = "Take a snapshot",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn take_snapshot(
        &self,
        Parameters(TakeSnapshot { label }): Parameters<TakeSnapshot>,
    ) -> Reply {
        let folder = self.folders.snapshots.clone();
        self.run(move |unit| {
            let (preset, path) = unit.snapshot(&folder, &label)?;
            Ok(json!({ "preset": preset.name(), "snapshot": path }).to_string())
        })
        .await
    }

    #[tool(
        description = "Turn the preset playing now back into a snapshot of it, or into a backup or export: settings, scenes, footswitches, pedals, level, tempo and name. Undoes the unsaved edits made since. Not saved. Ends in the base scene. It takes out blocks and scenes added since. When some were removed, replaced or moved, it changes nothing and says to import the file instead.",
        annotations(
            title = "Restore a snapshot",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn restore_snapshot(
        &self,
        Parameters(PresetFile { path }): Parameters<PresetFile>,
    ) -> Reply {
        let path = absolute(path)?;
        self.run(move |unit| {
            let wanted = Preset::read_file(&fs::read(&path)?)?;
            let before = unit.whole()?;
            let after = unit.restore_preset(&wanted)?;
            let mut answer = json!({ "changed": compare(&before, &after) });
            let left = compare(&wanted, &after);
            if !left.is_empty() {
                answer["still_different_from_the_file"] = json!(left);
            }
            Ok(answer.to_string())
        })
        .await
    }

    #[tool(
        description = "What differs between two presets, scene by scene: the one playing now, a stored one, or a file such as a snapshot, a backup or an export. An empty answer means that they are alike.",
        annotations(
            title = "Compare presets",
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn compare_presets(
        &self,
        Parameters(ComparePresets { first, second }): Parameters<ComparePresets>,
    ) -> Reply {
        self.run(move |unit| {
            let (first, second) = (first.read(unit)?, second.read(unit)?);
            Ok(json!({ "different": compare(&first, &second) }).to_string())
        })
        .await
    }

    #[tool(
        description = "Press a footswitch, open the tuner, run the looper, or move the master volume or an expression pedal, over MIDI. The unit does not confirm it.",
        annotations(
            title = "Use a control",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn use_control(&self, Parameters(Midi { control, value }): Parameters<Midi>) -> Reply {
        if self.simulated {
            return Err("The simulation has no MIDI.".into());
        }
        midi::control(control.controller(), value).map_err(|e| e.to_string())?;
        Ok("Sent. The unit does not say whether it did anything.".into())
    }

    #[tool(
        description = "Let go of the unit so that Pro Control can use it. The next call takes it again.",
        annotations(
            title = "Release the unit",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn release(&self) -> Reply {
        self.run(|unit| {
            unit.release();
            Ok("Released.".into())
        })
        .await
    }

    fn guitars(&self) -> Guitars {
        Guitars::new(self.folders.guitars.clone())
    }

    async fn run(
        &self,
        operation: impl FnOnce(&mut Unit) -> Result<String, Error> + Send + 'static,
    ) -> Reply {
        self.ask(operation).await?.map_err(|e| e.to_string())
    }

    /// The outer error is bintmp's own, and the inner one is about the unit.
    async fn ask(
        &self,
        operation: impl FnOnce(&mut Unit) -> Result<String, Error> + Send + 'static,
    ) -> Result<Result<String, Error>, String> {
        let device = self.device.clone();
        tokio::task::spawn_blocking(move || device.run(operation))
            .await
            .map_err(|e| e.to_string())
    }
}

#[tool_handler]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let mut instructions = INSTRUCTIONS.to_owned();
        if self.simulated {
            instructions.push_str(SIMULATED);
        }
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("bintmp", env!("CARGO_PKG_VERSION")))
            .with_instructions(instructions)
    }
}

fn named(preset: &Preset, scene: u32) -> String {
    let scenes = preset.scenes();
    scenes.get(scene as usize).unwrap_or(&"base").to_string()
}

fn compared(scenes: &[String], measured: &[Loudness]) -> Value {
    let listed = scenes.iter().zip(measured).map(|(scene, loudness)| {
        json!({
            "scene": scene,
            "lufs": tenths(loudness.lufs),
            "peak_dbfs": tenths(loudness.peak_dbfs),
            "louder_than_first_db": tenths(loudness.lufs - measured[0].lufs),
        })
    });
    listed.collect()
}

fn tenths(number: f64) -> f64 {
    (number * 10.0).round() / 10.0
}

pub fn bank_name(bank: Bank) -> &'static str {
    match bank {
        Bank::User => "user",
        Bank::Factory => "factory",
    }
}

/// A preset as Claude reads it, with the addresses the other tools take.
pub fn describe(preset: &Preset) -> String {
    description(preset).to_string()
}

fn description(preset: &Preset) -> Value {
    let blocks = preset.blocks();
    let in_scene = preset.scene() != BASE_SCENE;
    let listed: Vec<Value> = blocks
        .iter()
        .map(|block| {
            let mut listed = listing(block);
            if in_scene {
                listed["own_settings_in_scene"] = json!(has_own(preset, block));
            }
            listed
        })
        .collect();
    let scenes = preset.scenes();
    let mut described = json!({
        "name": preset.name(),
        "level": preset.level(),
        "bpm": preset.bpm(),
        "routing": preset.template(),
        "scene": preset.scene_name(),
        "scenes": scenes,
        "processing": processing(&blocks),
        "blocks": listed,
        "footswitches": footswitches(preset),
        "expression": expression(preset),
    });
    let lost = without_block(preset);
    if !lost.is_empty() {
        described["assignments_without_a_block"] = json!(lost);
    }
    described
}

fn listing(block: &Block) -> Value {
    json!({
        "block": address(block),
        "model": block.model,
        "name": catalog::model(&block.model).map(|m| &m.name),
        "parameters": block.parameters,
    })
}

pub fn address(block: &Block) -> String {
    format!("{}/{}", block.group, block.node)
}

fn processing(blocks: &[Block]) -> String {
    format!("{:.1} of {}", catalog::load(blocks), catalog::budget())
}

/// Whether the scene being played keeps settings of its own for a block.
fn has_own(preset: &Preset, block: &Block) -> bool {
    preset.scene_entry(block).is_some_and(|e| e.len() > 1)
}

/// Make an edit, and say what it changed rather than all that the preset holds.
fn answer(
    unit: &mut Unit,
    edit: impl FnOnce(&mut Unit) -> Result<Preset, Error>,
) -> Result<String, Error> {
    let before = unit.playing()?;
    let after = edit(unit)?;
    Ok(changes(&before, &after).to_string())
}

/// The scene being played, and what is not as it was.
fn changes(before: &Preset, after: &Preset) -> Value {
    let mut changed = json!({ "scene": after.scene_name() });
    if after.scenes() != before.scenes() {
        changed["scenes"] = json!(after.scenes());
    }
    if after.template() != before.template() {
        changed["routing"] = json!(after.template());
    }

    let (old, new) = (before.blocks(), after.blocks());
    if after.roster() != before.roster() {
        changed["blocks"] = new.iter().map(address).collect();
        changed["processing"] = json!(processing(&new));
    }
    let mut added = Vec::new();
    let mut settings = Vec::new();
    for block in &new {
        let same_block =
            |b: &&Block| (&b.group, &b.node, &b.model) == (&block.group, &block.node, &block.model);
        let Some(was) = old.iter().find(same_block) else {
            added.push(listing(block));
            continue;
        };
        for (parameter, now) in &block.parameters {
            let was = was.parameters.get(parameter).unwrap_or(&Value::Null);
            if !same(was, now) {
                settings.push(json!({
                    "block": address(block),
                    "parameter": parameter,
                    "before": was,
                    "after": now,
                }));
            }
        }
    }
    if !added.is_empty() {
        changed["new_blocks"] = json!(added);
    }
    if !settings.is_empty() {
        changed["settings"] = json!(settings);
    }
    if after.scene() != before.scene() && after.scene() != BASE_SCENE {
        let shared: Vec<_> = new.iter().filter(|b| !has_own(after, b)).collect();
        if !shared.is_empty() {
            changed["without_own_settings_in_scene"] = shared.into_iter().map(address).collect();
        }
    }

    let switches: Vec<_> = Switch::all()
        .filter_map(|switch| {
            let at = switch.address().ok()?;
            let now = after.footswitch(at);
            (now != before.footswitch(at)).then(|| on_footswitch(switch, &now))
        })
        .collect();
    if !switches.is_empty() {
        changed["footswitches"] = json!(switches);
    }
    let pedals: Map<_, _> = Pedal::ALL
        .into_iter()
        .filter(|pedal| after.pedal(pedal.key()) != before.pedal(pedal.key()))
        .map(|pedal| (pedal.name().to_owned(), json!(after.pedal(pedal.key()))))
        .collect();
    if !pedals.is_empty() {
        changed["expression"] = json!(pedals);
    }
    let lost = without_block(after);
    if !lost.is_empty() {
        changed["assignments_without_a_block"] = json!(lost);
    }
    changed
}

/// What footswitches and pedals still do to blocks that are not in the preset anymore.
pub fn without_block(preset: &Preset) -> Vec<Value> {
    let blocks = preset.blocks();
    let missing = |functions: Vec<&Value>, at: Value| -> Vec<Value> {
        let numbered = functions.into_iter().zip(1..);
        numbered
            .flat_map(|(function, position)| {
                let nodes = function["nodes"].as_array().into_iter().flatten();
                nodes
                    .chain([function])
                    .filter_map(|n| Some((n["groupId"].as_str()?, n["nodeId"].as_str()?)))
                    .filter(|(_, node)| !node.is_empty())
                    .filter(|at| blocks.iter().all(|b| (&*b.group, &*b.node) != *at))
                    .map(|(group, node)| {
                        let mut lost = at.clone();
                        lost["position"] = json!(position);
                        lost["block"] = json!(format!("{group}/{node}"));
                        lost
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    let switches = Switch::all().filter_map(|switch| {
        let at = json!({ "footswitch": switch.number, "page": switch.page });
        Some(missing(preset.footswitch(switch.address().ok()?), at))
    });
    let pedals = Pedal::ALL
        .into_iter()
        .map(|pedal| missing(preset.pedal(pedal.key()), json!({ "pedal": pedal.name() })));
    switches.chain(pedals).flatten().collect()
}

fn on_footswitch(switch: Switch, functions: &[&Value]) -> Value {
    json!({
        "footswitch": switch.number,
        "page": switch.page,
        "functions": functions,
    })
}

/// What the footswitches do, as the unit stores it. Those that do nothing are left out.
fn footswitches(preset: &Preset) -> Vec<Value> {
    Switch::all()
        .filter_map(|switch| {
            let functions = preset.footswitch(switch.address().ok()?);
            (!functions.is_empty()).then(|| on_footswitch(switch, &functions))
        })
        .collect()
}

fn expression(preset: &Preset) -> Map<String, Value> {
    Pedal::ALL
        .into_iter()
        .map(|pedal| (pedal, preset.pedal(pedal.key())))
        .filter(|(_, moves)| !moves.is_empty())
        .map(|(pedal, moves)| (pedal.name().to_owned(), json!(moves)))
        .collect()
}

fn command(command: &commands::Command) -> Value {
    let fields: Map<_, _> = protocol::takes(command.name)
        .into_iter()
        .flatten()
        .map(|field| (field.name.clone(), json!(field.kind)))
        .collect();
    let mut listed = json!({
        "command": command.name,
        "area": format!("{:?}", command.area),
        "fields": fields,
    });
    if !command.note.is_empty() {
        listed["note"] = json!(command.note);
    }
    if matches!(command.guard, Guard::Named { .. } | Guard::Words(_)) {
        listed["needs_confirm"] = json!(true);
    }
    listed
}

fn find_scene(preset: &Preset, wanted: &str) -> Result<u32, Error> {
    let wanted = wanted.trim();
    let scenes = preset.scenes();
    let mut named = (0..)
        .zip(&scenes)
        .filter(|(_, name)| name.eq_ignore_ascii_case(wanted));
    if let Some((index, _)) = named.next() {
        if named.next().is_some() {
            return Err(Error::Invalid(format!(
                "More than one scene is called {wanted}. Give its number."
            )));
        }
        return Ok(index);
    }
    if wanted.eq_ignore_ascii_case("base") {
        return Ok(BASE_SCENE);
    }
    match wanted.parse::<u32>() {
        Ok(number) if (1..=scenes.len() as u32).contains(&number) => Ok(number - 1),
        _ => Err(Error::Invalid(format!(
            "There is no scene {wanted}. This preset has: {}.",
            [&["base"], scenes.as_slice()].concat().join(", ")
        ))),
    }
}

/// The files in a folder that may not be there yet.
fn newest_first(folder: &Path) -> Result<Vec<PathBuf>, Error> {
    let mut files = Vec::new();
    if folder.exists() {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            files.push((entry.metadata()?.modified()?, entry.path()));
        }
    }
    files.sort();
    Ok(files.into_iter().rev().map(|(_, path)| path).collect())
}

fn absolute(path: PathBuf) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("Give the full path of the file.".into());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use bintmp_core::audio::UsbAudio;

    use super::*;

    #[tokio::test]
    async fn status_answers_without_a_unit() {
        let device = Device::new(|| Err(Error::NotFound), UsbAudio, PathBuf::new());
        let server = Server::new(device, Folders::new(Path::new(""), false), false);
        let status: Value = serde_json::from_str(&server.status().await.unwrap()).unwrap();
        assert_eq!(status["connected"], false);
        assert!(status["why"].as_str().unwrap().contains("plugged in"));
        assert!(server.release().await.is_ok());
    }
}
