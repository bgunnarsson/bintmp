//! Where things are: scenes, blocks along the signal path, and presets in their bank.

use std::collections::BTreeMap;

use serde_json::json;

use super::{Unit, scene_name};
use crate::{
    Error, Result, catalog, invalid,
    message::{self, BASE_SCENE, Bank, Event},
    preset::Preset,
};

/// The unit's signal paths, by the names it stores.
pub const ROUTINGS: [(&str, &str); 12] = [
    ("gtrSeries", "Instrument Series"),
    ("gtrParallel1", "Instrument Parallel 1"),
    ("gtrParallel2", "Instrument Parallel 2"),
    ("gtrSplit", "Instrument Split"),
    ("micSeries", "Mic/Line Series"),
    ("micParallel1", "Mic/Line Parallel 1"),
    ("micSplit", "Mic/Line Split"),
    ("gtrMicSeries", "Instrument + Mic/Line Series"),
    ("gtrMicParallel", "Instrument + Mic/Line Parallel"),
    ("gtrMicMix", "Instrument + Mic/Line Mix 1"),
    ("gtrMicMix2", "Instrument + Mic/Line Mix 2"),
    ("gtrMicMix3", "Instrument + Mic/Line Mix 3"),
];

impl Unit {
    pub fn rename_scene(&mut self, scene: u32, name: &str) -> Result<Preset> {
        let name = scene_name(name)?;
        let before = self.playing()?;
        let mut scenes = own_scenes(&before);
        let Some(renamed) = scenes.get_mut(scene as usize) else {
            return invalid("Only a scene can be renamed, not the preset itself.");
        };
        *renamed = name.to_owned();
        let sent = message::rename_scene(scene, name);
        self.edit(&sent, |after| after.scenes() == scenes)
    }

    pub fn delete_scene(&mut self, scene: u32) -> Result<Preset> {
        let before = self.scenes_at_rest()?;
        let mut scenes = own_scenes(&before);
        if scene as usize >= scenes.len() {
            return invalid("Only a scene can be deleted, not the preset itself.");
        }
        scenes.remove(scene as usize);
        let sent = message::delete_scene(scene);
        self.edit(&sent, |after| after.scenes() == scenes)?;
        self.repoint(&before, |old| match old {
            old if old == scene => None,
            old if old > scene => Some(old - 1),
            old => Some(old),
        })
    }

    /// Put a scene in the place of another, and close the gap it leaves.
    pub fn move_scene(&mut self, from: u32, to: u32) -> Result<Preset> {
        let before = self.scenes_at_rest()?;
        let mut order: Vec<u32> = (0..before.scenes().len() as u32).collect();
        if from.max(to) as usize >= order.len() {
            return invalid(format!("This preset has {} scenes.", order.len()));
        }
        if from == to {
            return Ok(before);
        }
        let moved = order.remove(from as usize);
        order.insert(to as usize, moved);
        let was = own_scenes(&before);
        let scenes: Vec<_> = order.iter().map(|i| was[*i as usize].clone()).collect();
        let sent = message::move_scene(from, to);
        self.edit(&sent, |after| after.scenes() == scenes)?;
        self.repoint(&before, |old| {
            order.iter().position(|i| *i == old).map(|i| i as u32)
        })
    }

    /// Make a block follow the preset again in the current scene.
    pub fn share_in_scene(&mut self, address: &str) -> Result<Preset> {
        let before = self.playing()?;
        if before.scene() == BASE_SCENE {
            return invalid("The base scene is the preset itself. Load one of its scenes first.");
        }
        let block = before.block(address)?;
        let own = |preset: &Preset| preset.scene_entry(&block).is_some_and(|e| e.len() > 1);
        if !own(&before) {
            return Ok(before);
        }
        let sent = message::set_scene_edit(&block.group, &block.node, false);
        self.edit(&sent, |after| !own(after))
    }

    /// Put a block before another one, or last in a group.
    pub fn move_block(
        &mut self,
        address: &str,
        group: &str,
        before: Option<&str>,
    ) -> Result<Preset> {
        let playing = self.on_base()?;
        let block = playing.block(address)?;
        if !playing.has_group(group) {
            return invalid(format!("This preset has no group {group}."));
        }
        let anchor = before.map(|b| playing.block(b)).transpose()?;
        if let Some(anchor) = &anchor {
            if anchor.group != group {
                return invalid(format!(
                    "{}/{} is not in {group}.",
                    anchor.group, anchor.node
                ));
            }
            if *anchor == block {
                return invalid("A block cannot be put before itself.");
            }
        }

        // By model: a block can be given a new id in a group that has its own already.
        let mut order: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for b in playing.blocks() {
            let last = anchor.is_none() && b.group == group;
            if anchor.as_ref() == Some(&b) {
                let to = order.entry(group.to_owned()).or_default();
                to.push(block.model.clone());
            }
            if b != block {
                order.entry(b.group).or_default().push(b.model);
            } else if !last {
                order.entry(b.group).or_default();
            }
        }
        if anchor.is_none() {
            let to = order.entry(group.to_owned()).or_default();
            to.push(block.model.clone());
        }
        order.retain(|_, models| !models.is_empty());

        let sent = message::move_node(
            &block.group,
            group,
            &block.node,
            anchor.as_ref().map(|a| a.node.as_str()),
        );
        self.edit(&sent, |after| {
            let mut now: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for b in after.blocks() {
                now.entry(b.group).or_default().push(b.model);
            }
            now == order
        })
    }

    /// Change the signal path. Gives back the preset, and the blocks that did not
    /// survive.
    pub fn set_routing(&mut self, routing: &str) -> Result<(Preset, Vec<String>)> {
        let before = self.on_base()?;
        let Some((id, _)) = ROUTINGS
            .iter()
            .find(|(id, name)| [id, name].iter().any(|n| n.eq_ignore_ascii_case(routing)))
        else {
            let names: Vec<_> = ROUTINGS.iter().map(|(id, _)| *id).collect();
            return invalid(format!("The routings are: {}.", names.join(", ")));
        };
        let after = self.edit(&message::switch_template(id), |after| {
            after.template() == Some(id)
        })?;
        let mut left: Vec<_> = after.blocks().into_iter().map(|b| b.model).collect();
        let lost = before
            .blocks()
            .into_iter()
            .filter(|b| match left.iter().position(|m| *m == b.model) {
                Some(at) => {
                    left.remove(at);
                    false
                }
                None => true,
            })
            .map(|b| format!("{}/{}", b.group, b.node))
            .collect();
        Ok((after, lost))
    }

    /// Swap a block for one the user saved on the unit. `index` counts from 0.
    pub fn use_saved_block(&mut self, address: &str, model: &str, index: u32) -> Result<Preset> {
        let playing = self.on_base()?;
        let block = playing.block(address)?;
        catalog::check(&playing.blocks(), model, Some(&block))?;
        let sent = message::replace_with_saved(&block.group, &block.node, model, index);
        let after = self.restructure(&sent, &Event::NodeReplaced)?;

        let models = |preset: &Preset| -> Vec<_> {
            let blocks = preset.blocks().into_iter();
            blocks.map(|b| (b.group, b.model)).collect()
        };
        let at = playing.blocks().iter().position(|b| *b == block);
        let mut expected = models(&playing);
        expected[at.expect("the block came from this preset")].1 = model.to_owned();
        self.landed(models(&after) == expected, after)
    }

    /// Move a preset to another slot. The ones between shift by one to make room.
    pub fn move_preset(&mut self, from: u32, name: &str, to: u32) -> Result<Vec<String>> {
        self.expect(from, Some(name))?;
        let mut names = self.list(Bank::User)?;
        if !(1..=names.len()).contains(&(to as usize)) {
            return invalid(format!("User slots go from 1 to {}.", names.len()));
        }
        // The loaded preset can end up under another number.
        self.keep_edits(false)?;
        if from == to {
            return Ok(names);
        }
        let moved = names.remove(from as usize - 1);
        names.insert(to as usize - 1, moved);
        self.session()?.send(&message::move_preset(from, to))?;
        if self.fresh_list()? != names {
            return Err(Error::Unproven(
                "The presets are not in the order this move should have given. Look at the list before moving or saving anything."
                    .into(),
            ));
        }
        Ok(names)
    }

    /// The preset with its base scene playing, for a change to the list of scenes.
    fn scenes_at_rest(&mut self) -> Result<Preset> {
        let playing = self.playing()?;
        if playing.scene() != BASE_SCENE {
            return invalid("Load the base scene first, so that no scene is moved while it plays.");
        }
        Ok(playing)
    }

    /// Keep footswitches on the scenes they were on. A scene that is not there anymore
    /// can crash the unit when its footswitch is pressed.
    fn repoint(&mut self, before: &Preset, moved: impl Fn(u32) -> Option<u32>) -> Result<Preset> {
        let mut now = self.playing()?;
        for address in 0..20 {
            let was: Vec<_> = before.footswitch(address).into_iter().cloned().collect();
            // From the last, so that clearing one does not move the next.
            for (index, function) in was.iter().enumerate().rev() {
                if function["func"] != "scene" {
                    continue;
                }
                let Some(old) = function["sceneSlot"].as_u64().map(|s| s as u32) else {
                    continue;
                };
                let functions = now.footswitch(address);
                if old == BASE_SCENE || functions.len() < index + 1 {
                    continue;
                }
                let left = functions.len() - 1;
                now = match moved(old) {
                    Some(new) if functions[index]["sceneSlot"] == new => continue,
                    Some(new) => {
                        let mut function = function.clone();
                        function["sceneSlot"] = json!(new);
                        let sent = message::set_footswitch(address, index as u32, &function);
                        self.edit(&sent, |after| {
                            let now = after.footswitch(address);
                            now.get(index).is_some_and(|f| f["sceneSlot"] == new)
                        })?
                    }
                    // Fewer functions than before: the unit has cleared it already.
                    None if functions.len() < was.len() => continue,
                    None => self
                        .edit(&message::clear_footswitch(address, index as u32), |after| {
                            after.footswitch(address).len() == left
                        })?,
                };
            }
        }
        Ok(now)
    }
}

fn own_scenes(preset: &Preset) -> Vec<String> {
    preset.scenes().into_iter().map(str::to_owned).collect()
}
