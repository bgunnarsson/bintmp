//! What a preset's JSON holds.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::{Error, Result, invalid, message::BASE_SCENE};

/// The factory "Empty" preset. The unit plays it, under the stored name, in place of a
/// body it cannot load.
const EMPTY_TEMPLATE: &str = "af08d1ac-";

/// What a body must carry for the unit to load it instead of the empty template.
const KEYS: [&str; 15] = [
    "ampControl",
    "audioGraph",
    "bpm",
    "exp",
    "expAutoOffTime",
    "ftsw",
    "fxLoop",
    "info",
    "inputImpedanceMode",
    "lastLoadedScene",
    "onLoadMidiMsgs",
    "outputMixerSettings",
    "presetFootswitchColorActive",
    "presetFootswitchColorInactive",
    "scenes",
];
const INFO_KEYS: [&str; 8] = [
    "displayName",
    "product_id",
    "author",
    "timestamp",
    "created_at",
    "preset_id",
    "source_id",
    "version",
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Block {
    pub group: String,
    pub node: String,
    pub model: String,
    pub parameters: Map<String, Value>,
}

/// Where a write lands while a scene is current.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    Scene,
    /// The preset itself, which changes every scene that shares the block.
    Base,
    /// The sound changes, and the next scene change or save loses it.
    Nowhere,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Preset(Value);

impl Preset {
    pub fn new(json: Value) -> Self {
        Self(json)
    }

    pub fn parse(json: &[u8]) -> Result<Self> {
        serde_json::from_slice(json)
            .map(Self)
            .map_err(|e| Error::Invalid(format!("That is not a preset: {e}.")))
    }

    /// Read a file to look at: a `.preset` export, or its JSON.
    pub fn read_file(bytes: &[u8]) -> Result<Self> {
        if bytes.trim_ascii_start().starts_with(b"{") {
            Self::parse(bytes)
        } else {
            Self::parse(&crate::wire::xor_preset(bytes))
        }
    }

    /// Read a file to give to the unit, which has to hold all that it looks for.
    pub fn from_file(bytes: &[u8]) -> Result<Self> {
        let preset = Self::read_file(bytes)?;
        let missing = |at: &Value, keys: &[&'static str]| -> Vec<&'static str> {
            keys.iter()
                .copied()
                .filter(|k| at.get(k).is_none())
                .collect()
        };
        let mut lacks = missing(&preset.0, &KEYS);
        lacks.extend(missing(&preset.0["info"], &INFO_KEYS));
        if !lacks.is_empty() {
            return invalid(format!(
                "The unit would load that preset as an empty one, because it lacks: {}.",
                lacks.join(", ")
            ));
        }
        Ok(preset)
    }

    /// The `.preset` file Pro Control exports and imports.
    pub fn to_file(&self) -> Vec<u8> {
        crate::wire::xor_preset(self.0.to_string().as_bytes())
    }

    pub fn json(&self) -> &Value {
        &self.0
    }

    pub fn name(&self) -> &str {
        self.0["info"]["displayName"].as_str().unwrap_or_default()
    }

    pub fn id(&self) -> &str {
        self.0["info"]["preset_id"].as_str().unwrap_or_default()
    }

    /// Whether this is what the unit plays for an empty slot, or for a body it rejected.
    pub fn is_empty_template(&self) -> bool {
        self.id().starts_with(EMPTY_TEMPLATE) && self.blocks().is_empty()
    }

    pub fn level(&self) -> Option<f64> {
        self.0["audioGraph"]["presetLevel"].as_f64()
    }

    pub fn bpm(&self) -> Option<f64> {
        self.0["bpm"].as_f64()
    }

    pub fn template(&self) -> Option<&str> {
        self.0["audioGraph"]["template"].as_str()
    }

    pub fn scenes(&self) -> Vec<&str> {
        self.scene_list()
            .iter()
            .map(|s| s["sceneName"].as_str().unwrap_or_default())
            .collect()
    }

    /// The scene being played, or [`BASE_SCENE`].
    pub fn scene(&self) -> u32 {
        self.0["lastLoadedScene"]
            .as_u64()
            .map_or(BASE_SCENE, |s| s as u32)
    }

    /// The name of the scene being played, or "base".
    pub fn scene_name(&self) -> &str {
        let scenes = self.scenes();
        scenes.get(self.scene() as usize).copied().unwrap_or("base")
    }

    /// Every block in signal order, group by group.
    pub fn blocks(&self) -> Vec<Block> {
        ["guitarNodes", "micNodes"]
            .iter()
            .filter_map(|part| self.0["audioGraph"][part].as_object())
            .flatten()
            .flat_map(|(group, nodes)| {
                nodes.as_array().into_iter().flatten().map(|node| Block {
                    group: group.clone(),
                    node: text(&node["nodeId"]),
                    model: text(&node["FenderId"]),
                    parameters: node["dspUnitParameters"]
                        .as_object()
                        .cloned()
                        .unwrap_or_default(),
                })
            })
            .collect()
    }

    /// The blocks and their order, without their settings.
    pub fn roster(&self) -> Vec<(String, String, String)> {
        self.blocks()
            .into_iter()
            .map(|b| (b.group, b.node, b.model))
            .collect()
    }

    /// What a footswitch does, by its address from 0. The unit fills an unused one
    /// with nothing or with an empty function.
    pub fn footswitch(&self, address: u32) -> Vec<&Value> {
        functions(&self.0["ftsw"][address as usize])
    }

    /// What an expression pedal moves, by its name in the preset.
    pub fn pedal(&self, name: &str) -> Vec<&Value> {
        functions(&self.0["exp"][name])
    }

    pub fn has_group(&self, group: &str) -> bool {
        ["guitarNodes", "micNodes"]
            .iter()
            .any(|part| self.0["audioGraph"][part].get(group).is_some())
    }

    /// Find a block by its node id, or by `group/node` where two groups share one.
    pub fn block(&self, address: &str) -> Result<Block> {
        let (group, node) = match address.split_once('/') {
            Some((group, node)) => (Some(group), node),
            None => (None, address),
        };
        let blocks = self.blocks();
        let mut found = blocks
            .iter()
            .filter(|b| b.node == node && group.is_none_or(|g| g == b.group));
        match (found.next(), found.next()) {
            (Some(block), None) => Ok(block.clone()),
            (Some(_), Some(_)) => invalid(format!(
                "More than one group has a block {node}. Say which, like G1/{node}."
            )),
            (None, _) => {
                let nodes: Vec<_> = blocks
                    .iter()
                    .map(|b| format!("{}/{}", b.group, b.node))
                    .collect();
                invalid(format!(
                    "There is no block {address} in this preset. It has: {}.",
                    nodes.join(", ")
                ))
            }
        }
    }

    /// Every block as it is set in a scene. Only for a preset that is stored, or that plays
    /// its base scene: in another one, the settings of that scene cover those of the base.
    pub fn blocks_in(&self, scene: u32) -> Vec<Block> {
        let mut blocks = self.blocks();
        for block in &mut blocks {
            if let Some(own) = self.entry_in(scene, block) {
                block.parameters.extend(own.clone());
            }
        }
        blocks
    }

    /// What the scene being played keeps of its own for a block.
    pub fn scene_entry(&self, block: &Block) -> Option<&Map<String, Value>> {
        self.entry_in(self.scene(), block)
    }

    /// What a scene keeps of its own for a block.
    pub fn entry_in(&self, scene: u32, block: &Block) -> Option<&Map<String, Value>> {
        let scene = self.scene_list().get(scene as usize)?;
        ["guitarNodes", "micNodes"].iter().find_map(|part| {
            scene[part][&block.group][&block.node]["dspUnitParameters"].as_object()
        })
    }

    pub fn landing(&self, block: &Block, parameter: &str) -> Landing {
        if self.scene() == BASE_SCENE {
            return Landing::Base;
        }
        match self.scene_entry(block) {
            Some(entry) if parameter == "bypass" => {
                if entry.contains_key("bypass") {
                    Landing::Scene
                } else {
                    Landing::Nowhere
                }
            }
            Some(entry) if entry.len() > 1 => Landing::Scene,
            _ => Landing::Base,
        }
    }

    fn scene_list(&self) -> &[Value] {
        self.0["scenes"].as_array().map_or(&[], Vec::as_slice)
    }
}

fn functions(value: &Value) -> Vec<&Value> {
    let listed = value.as_array().into_iter().flatten();
    listed.filter(|f| f.get("func").is_some()).collect()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Whether two settings are the same, allowing for the unit keeping numbers in 32 bits.
pub fn same(a: &Value, b: &Value) -> bool {
    match (a.as_f64(), b.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() <= 1e-4 * b.abs().max(1.0),
        _ => a == b,
    }
}
