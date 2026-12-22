//! The unit as MCP tools.

use std::{fs, path::PathBuf, sync::Arc};

use bintmp_core::{
    Device, Error, catalog,
    device::{Unit, is_empty},
    message::{BASE_SCENE, Bank},
    midi,
    preset::Preset,
    session::Location,
};
use rmcp::{
    ServerHandler,
    handler::server::wrapper::Parameters,
    model::{Implementation, ServerCapabilities, ServerConfig},
    schemars, tool, tool_handler, tool_router,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const INSTRUCTIONS: &str = "Controls a Fender Tone Master Pro over USB. \
Edits are live: they are heard at once and stay unsaved until save_preset. \
Call get_preset before editing, to learn the block addresses and what their settings are now. \
Work in small steps and say what changed, so the user can listen. \
Raise levels gently, because the unit may be driving loud speakers. \
Ask the user before save_preset, clear_preset or import_preset, and before discarding unsaved edits, unless they just asked for exactly that. \
Fender's Pro Control cannot use the unit at the same time. This lets go of it after a minute without a call, or at once with release.";

const SIMULATED: &str =
    " THIS IS A SIMULATION: no unit is connected and nothing done here is real or heard.";

type Reply = Result<String, String>;

#[derive(Clone)]
pub struct Server {
    device: Arc<Device>,
    backups: PathBuf,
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
struct ReplaceBlock {
    /// The address of the block to replace, from get_preset.
    block: String,
    /// The new model's id from list_models.
    model: String,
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
    pub fn new(device: Device, backups: PathBuf, simulated: bool) -> Self {
        Self {
            device: Arc::new(device),
            backups,
            simulated,
        }
    }

    #[tool(
        description = "Whether the Tone Master Pro is connected, its firmware, and which preset is playing.",
        annotations(title = "Status", read_only_hint = true)
    )]
    async fn status(&self) -> Reply {
        let simulated = self.simulated;
        self.run(move |unit| {
            let state = unit.state()?;
            let mut status = json!({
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
        })
        .await
    }

    #[tool(
        description = "The presets in the user bank (My Presets) or the factory bank, with their slot numbers.",
        annotations(title = "List presets", read_only_hint = true)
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
            destructive_hint = true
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
        annotations(title = "Read a preset", read_only_hint = true)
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
        description = "Find amps, cabinets, pedals and effects to use in a preset. A combo or half stack brings its own cabinet, and an amp head needs a cabinet block after it.",
        annotations(title = "Find models", read_only_hint = true, open_world_hint = false)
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
            destructive_hint = true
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
            unit.load_scene(slot, discard_edits).map(|p| describe(&p))
        })
        .await
    }

    #[tool(
        description = "Add a scene to the preset playing now, made from how it sounds. Not saved. Then load it, and use edit_block_in_scene to give blocks settings of their own there. It is not put on a footswitch.",
        annotations(
            title = "Create a scene",
            read_only_hint = false,
            destructive_hint = false
        )
    )]
    async fn create_scene(
        &self,
        Parameters(CreateScene { name }): Parameters<CreateScene>,
    ) -> Reply {
        self.run(move |unit| unit.create_scene(&name).map(|p| describe(&p)))
            .await
    }

    #[tool(
        description = "Give a block settings of its own in the current scene, so changes to it stay in that scene. Blocks without them share their settings with every scene.",
        annotations(
            title = "Edit a block per scene",
            read_only_hint = false,
            destructive_hint = false
        )
    )]
    async fn edit_block_in_scene(
        &self,
        Parameters(BlockAddress { block }): Parameters<BlockAddress>,
    ) -> Reply {
        self.run(move |unit| {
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
            idempotent_hint = true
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
        description = "Add a block to the preset playing now, with its default settings. Only in the base scene. Not saved.",
        annotations(
            title = "Add a block",
            read_only_hint = false,
            destructive_hint = false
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
        self.run(move |unit| {
            unit.insert(&group, before.as_deref(), &model)
                .map(|p| describe(&p))
        })
        .await
    }

    #[tool(
        description = "Swap a block for another model, with its default settings. Only in the base scene. Not saved. Footswitches and scenes that used the old block may lose track of it.",
        annotations(
            title = "Replace a block",
            read_only_hint = false,
            destructive_hint = false
        )
    )]
    async fn replace_block(
        &self,
        Parameters(ReplaceBlock { block, model }): Parameters<ReplaceBlock>,
    ) -> Reply {
        self.run(move |unit| unit.replace(&block, &model).map(|p| describe(&p)))
            .await
    }

    #[tool(
        description = "Take a block out of the preset playing now. Only in the base scene. Not saved. To turn one off instead, set its bypass.",
        annotations(
            title = "Remove a block",
            read_only_hint = false,
            destructive_hint = false
        )
    )]
    async fn remove_block(
        &self,
        Parameters(BlockAddress { block }): Parameters<BlockAddress>,
    ) -> Reply {
        self.run(move |unit| unit.remove(&block).map(|p| describe(&p)))
            .await
    }

    #[tool(
        description = "Set the output level of the preset playing now. Not saved.",
        annotations(
            title = "Set the preset level",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
        )
    )]
    async fn set_preset_level(&self, Parameters(Level { level }): Parameters<Level>) -> Reply {
        self.run(move |unit| Ok(json!(unit.set_level(level)?).to_string()))
            .await
    }

    #[tool(
        description = "Set the tempo that delays and modulation follow. Not saved.",
        annotations(
            title = "Set the tempo",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true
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
            idempotent_hint = true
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
            destructive_hint = true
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
            destructive_hint = true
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
            destructive_hint = false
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
            destructive_hint = false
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
        description = "The backups kept when a preset was overwritten or cleared, newest first.",
        annotations(title = "List backups", read_only_hint = true, open_world_hint = false)
    )]
    async fn list_backups(&self) -> Reply {
        let mut backups = Vec::new();
        if self.backups.exists() {
            for entry in fs::read_dir(&self.backups).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                let changed = entry.metadata().and_then(|m| m.modified());
                backups.push((changed.map_err(|e| e.to_string())?, entry.path()));
            }
        }
        backups.sort();
        let paths: Vec<_> = backups.iter().rev().map(|(_, path)| path).collect();
        Ok(json!({ "backups": paths }).to_string())
    }

    #[tool(
        description = "Press a footswitch, open the tuner, run the looper, or move the master volume or an expression pedal, over MIDI. The unit does not confirm it.",
        annotations(
            title = "Use a control",
            read_only_hint = false,
            destructive_hint = false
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
            idempotent_hint = true
        )
    )]
    async fn release(&self) -> Reply {
        self.run(|unit| {
            unit.release();
            Ok("Released.".into())
        })
        .await
    }

    async fn run(
        &self,
        operation: impl FnOnce(&mut Unit) -> Result<String, Error> + Send + 'static,
    ) -> Reply {
        let device = self.device.clone();
        tokio::task::spawn_blocking(move || device.run(operation))
            .await
            .map_err(|e| e.to_string())?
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

pub fn bank_name(bank: Bank) -> &'static str {
    match bank {
        Bank::User => "user",
        Bank::Factory => "factory",
    }
}

/// A preset as Claude reads it, with the addresses the other tools take.
pub fn describe(preset: &Preset) -> String {
    let blocks = preset.blocks();
    let in_scene = preset.scene() != BASE_SCENE;
    let listed: Vec<Value> = blocks
        .iter()
        .map(|block| {
            let model = catalog::model(&block.model);
            let mut listed = json!({
                "block": format!("{}/{}", block.group, block.node),
                "model": block.model,
                "name": model.map(|m| &m.name),
                "parameters": block.parameters,
            });
            if in_scene {
                let own = preset.scene_entry(block).is_some_and(|e| e.len() > 1);
                listed["own_settings_in_scene"] = json!(own);
            }
            listed
        })
        .collect();
    let scenes = preset.scenes();
    json!({
        "name": preset.name(),
        "level": preset.level(),
        "bpm": preset.bpm(),
        "routing": preset.template(),
        "scene": scenes.get(preset.scene() as usize).unwrap_or(&"base"),
        "scenes": scenes,
        "processing": format!("{:.1} of {}", catalog::load(&blocks), catalog::budget()),
        "blocks": listed,
    })
    .to_string()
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

fn absolute(path: PathBuf) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("Give the full path of the file.".into());
    }
    Ok(path)
}
