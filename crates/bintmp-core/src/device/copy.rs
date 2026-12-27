//! Bringing blocks from one preset into another.

use serde_json::{Value, json};

use super::{Pedal, Switch, Unit};
use crate::{
    Result, catalog,
    compare::is_reading,
    invalid,
    message::BASE_SCENE,
    preset::{Block, Landing, Preset, same},
};

/// Which blocks to copy, and where to.
#[derive(Debug, Clone, Default)]
pub struct Copy {
    /// Their addresses in the other preset, in the order to put them.
    pub blocks: Vec<String>,
    /// The scene of the other preset to take the settings from, for every scene. Without
    /// one, scenes of the same name get the settings they have there.
    pub scene: Option<u32>,
    /// The group to put them in, or the one they come from.
    pub group: Option<String>,
    /// The block to put them in front of, or the end of the group.
    pub before: Option<String>,
    /// The scenes that have them on, or all as they were.
    pub only_in: Option<Vec<u32>>,
}

/// What became of a copy.
#[derive(Debug, Clone)]
pub struct Copied {
    pub preset: Preset,
    /// Where each block came from, and its address here.
    pub blocks: Vec<(String, String)>,
    /// The footswitches and pedals that came along, by name.
    pub assigned: Vec<String>,
    /// Those that did not, and settings that found no place, with why.
    pub left: Vec<(String, &'static str)>,
}

impl Unit {
    /// Copy blocks into the preset being played, with their settings, and with the
    /// footswitches and pedals that use nothing else. Everything that can be is checked
    /// before the first block is sent.
    pub fn copy_blocks(&mut self, from: &Preset, copy: &Copy) -> Result<Copied> {
        let before = self.on_base()?;
        if copy.blocks.is_empty() {
            return invalid("Say which blocks to copy.");
        }
        let base = match copy.scene {
            Some(scene) => from.blocks_in(scene),
            None => from.blocks(),
        };
        let mut sources: Vec<Block> = Vec::new();
        for address in &copy.blocks {
            let found = from.block(address)?;
            let is = |b: &&Block| (&b.group, &b.node) == (&found.group, &found.node);
            if sources.iter().any(|b| is(&b)) {
                return invalid(format!("{address} is there twice."));
            }
            sources.extend(base.iter().find(is).cloned());
        }
        let anchor = copy.before.as_deref().map(|a| before.block(a));
        let anchor = anchor.transpose()?;
        let mut there = before.blocks();
        for source in &sources {
            let group = copy.group.as_ref().unwrap_or(&source.group);
            if !before.has_group(group) {
                return invalid(format!("This preset has no group {group}."));
            }
            if anchor.as_ref().is_some_and(|a| a.group != *group) {
                return invalid(format!(
                    "The block to put them in front of is not in {group}."
                ));
            }
            catalog::check(&there, &source.model, None)?;
            there.push(source.clone());
        }

        // How each scene here should have them, the base scene first.
        let names = before.scenes();
        let mut wanted = Vec::new();
        for scene in [BASE_SCENE].into_iter().chain(0..names.len() as u32) {
            let name = names.get(scene as usize);
            let same_name = from.scenes().iter().position(|s| Some(s) == name);
            let blocks = match same_name {
                Some(at) if copy.scene.is_none() => from.blocks_in(at as u32),
                _ => base.clone(),
            };
            let mut set: Vec<Block> = Vec::new();
            for source in &sources {
                let is = |b: &&Block| (&b.group, &b.node) == (&source.group, &source.node);
                set.extend(blocks.iter().find(is).cloned());
            }
            if let Some(only) = &copy.only_in {
                for block in &mut set {
                    let off = json!(!only.contains(&scene));
                    block.parameters.insert("bypass".into(), off);
                }
            }
            wanted.push((scene, set));
        }
        let differs = |set: &Vec<Block>| {
            let off = set
                .iter()
                .any(|b| b.parameters.get("bypass") == Some(&json!(true)));
            off || *set != wanted[0].1
        };
        if wanted[1..].iter().any(|(_, set)| differs(set)) && self.scenes_discard_edits()? {
            return invalid(
                "The unit is set to throw unsaved edits away when the scene changes, and these blocks need settings in the scenes. Change that setting first.",
            );
        }

        let mut now = before.clone();
        let mut blocks = Vec::new();
        for source in &sources {
            let group = copy.group.as_ref().unwrap_or(&source.group);
            let old = now.roster();
            now = self.insert(group, copy.before.as_deref(), &source.model)?;
            let added = now.roster().into_iter().find(|b| !old.contains(b));
            blocks.extend(added.map(|(group, node, _)| (group, node)));
        }
        for (_, set) in &mut wanted {
            for (block, (group, node)) in set.iter_mut().zip(&blocks) {
                block.group.clone_from(group);
                block.node.clone_from(node);
            }
        }
        self.set_like(&wanted[0].1)?;
        for (scene, set) in &wanted[1..] {
            self.copy_into_scene(*scene, set)?;
        }
        self.load_scene(BASE_SCENE, false)?;

        let mut unknown = Vec::new();
        for block in &wanted[0].1 {
            let address = format!("{}/{}", block.group, block.node);
            let has = now.block(&address)?.parameters;
            for parameter in block.parameters.keys() {
                if !has.contains_key(parameter) {
                    unknown.push((
                        format!("{address} {parameter}"),
                        "The block has no such setting here.",
                    ));
                }
            }
        }

        let moved: Vec<_> = sources.iter().zip(&blocks).collect();
        let (assigned, mut left) = self.copy_assignments(from, &moved)?;
        left.extend(unknown);
        let address = |group: &str, node: &str| format!("{group}/{node}");
        Ok(Copied {
            preset: self.playing()?,
            blocks: moved
                .iter()
                .map(|(from, (group, node))| {
                    (address(&from.group, &from.node), address(group, node))
                })
                .collect(),
            assigned,
            left,
        })
    }

    fn copy_into_scene(&mut self, scene: u32, wanted: &[Block]) -> Result<()> {
        let there = self.whole()?.blocks_in(scene);
        let off = |block: &Block, now: &Block| -> Vec<String> {
            let settings = block.parameters.iter().filter(|(name, value)| {
                let is = now.parameters.get(*name);
                !is_reading(name) && is.is_some_and(|is| !same(is, value))
            });
            settings.map(|(name, _)| name.clone()).collect()
        };
        let differing: Vec<(&Block, Vec<String>)> = wanted
            .iter()
            .filter_map(|block| {
                let now = there
                    .iter()
                    .find(|b| (&b.group, &b.node) == (&block.group, &block.node))?;
                Some((block, off(block, now)))
            })
            .filter(|(_, settings)| !settings.is_empty())
            .collect();
        if differing.is_empty() {
            return Ok(());
        }
        let mut playing = self.load_scene(scene, false)?;
        for (block, settings) in differing {
            if settings
                .iter()
                .any(|name| playing.landing(block, name) != Landing::Scene)
            {
                playing = self.edit_in_scene(&format!("{}/{}", block.group, block.node))?;
            }
        }
        self.set_like(wanted)
    }

    #[expect(clippy::type_complexity)]
    fn copy_assignments(
        &mut self,
        from: &Preset,
        moved: &[(&Block, &(String, String))],
    ) -> Result<(Vec<String>, Vec<(String, &'static str)>)> {
        let (mut assigned, mut left) = (Vec::new(), Vec::new());
        for switch in Switch::all() {
            let address = switch.address()?;
            let name = format!("footswitch {} on page {}", switch.number, switch.page);
            let free = self.playing()?.footswitch(address).is_empty();
            let (functions, partly) = repoint(&from.footswitch(address), moved);
            if partly {
                left.push((name.clone(), "It also uses blocks that were not copied."));
            }
            if functions.is_empty() {
                continue;
            }
            if !free {
                left.push((name, "It does something else in this preset."));
                continue;
            }
            for (index, function) in functions.iter().enumerate() {
                self.put_on_footswitch(address, index, function)?;
            }
            assigned.push(name);
        }
        for pedal in Pedal::ALL {
            let name = pedal.name().to_owned();
            let free = self.playing()?.pedal(pedal.key()).is_empty();
            let (functions, _) = repoint(&from.pedal(pedal.key()), moved);
            if functions.is_empty() {
                continue;
            }
            if !free {
                left.push((name, "It does something else in this preset."));
                continue;
            }
            for (index, function) in functions.iter().enumerate() {
                self.put_on_pedal(pedal, index, function)?;
            }
            assigned.push(name);
        }
        Ok((assigned, left))
    }
}

/// The functions that use nothing but the blocks that moved, with their new addresses, and
/// whether there are any that also use others.
fn repoint(functions: &[&Value], moved: &[(&Block, &(String, String))]) -> (Vec<Value>, bool) {
    let mut pointed = Vec::new();
    let mut partly = false;
    for function in functions {
        let mut function = (*function).clone();
        let (mut ours, mut others) = (0, 0);
        let mut point = |at: &mut Value| {
            let used = |from: &Block| at["groupId"] == *from.group && at["nodeId"] == *from.node;
            match moved.iter().find(|(from, _)| used(from)) {
                Some((_, (group, node))) => {
                    at["groupId"] = json!(group);
                    at["nodeId"] = json!(node);
                    ours += 1;
                }
                None => others += 1,
            }
        };
        if function.get("nodeId").is_some() {
            point(&mut function);
        }
        for node in function["nodes"].as_array_mut().into_iter().flatten() {
            point(node);
        }
        if ours > 0 && others == 0 {
            pointed.push(function);
        }
        partly |= ours > 0 && others > 0;
    }
    (pointed, partly)
}
