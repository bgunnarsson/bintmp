//! Going back to how a preset was, on the preset being played.

use serde_json::Value;

use super::{Pedal, Unit};
use crate::{
    Result,
    compare::{alike_in, functions, is_reading},
    invalid, message,
    message::BASE_SCENE,
    preset::{Block, Preset, same},
};

impl Unit {
    /// The preset being played as a whole, unsaved edits included. It is read in the base
    /// scene, since another scene covers the settings of that one.
    pub fn whole(&mut self) -> Result<Preset> {
        let scene = self.playing()?.scene();
        if scene == BASE_SCENE {
            return self.playing();
        }
        let whole = self.load_scene(BASE_SCENE, false)?;
        self.load_scene(scene, false)?;
        Ok(whole)
    }

    /// Turn the preset being played into `wanted`, as far as settings, scenes,
    /// footswitches and pedals go. Blocks and scenes added since are taken out. Ones that
    /// were taken out since cannot be put back like this, and then nothing is sent.
    pub fn restore_preset(&mut self, wanted: &Preset) -> Result<Preset> {
        let now = self.whole()?;
        let extra = extra_blocks(&now, wanted)?;
        let names = now.scenes();
        let kept = wanted.scenes();
        if names.len() < kept.len() || names.iter().zip(&kept).any(|(now, was)| now != was) {
            return invalid(
                "Scenes were deleted, renamed or moved since. Import the file as a preset of its own instead.",
            );
        }
        let visits: Vec<u32> = (0..kept.len() as u32)
            .filter(|scene| !alike_in(*scene, &now, wanted) || !alike_in(BASE_SCENE, &now, wanted))
            .collect();
        if !visits.is_empty() && self.scenes_discard_edits()? {
            return invalid(
                "The unit is set to throw unsaved edits away when the scene changes, which would undo this. Change that setting, or load the preset again.",
            );
        }

        self.load_scene(BASE_SCENE, false)?;
        for scene in (kept.len() as u32..names.len() as u32).rev() {
            self.delete_scene(scene)?;
        }
        for address in extra {
            self.remove(&address)?;
        }
        self.set_like(&wanted.blocks())?;
        for scene in visits {
            self.restore_scene(scene, wanted)?;
        }
        self.load_scene(BASE_SCENE, false)?;
        if let Some(level) = wanted.level() {
            self.set_level(level)?;
        }
        if let Some(bpm) = wanted.bpm() {
            self.set_tempo(bpm)?;
        }
        self.restore_switches(wanted)?;
        self.restore_pedals(wanted)?;
        if self.playing()?.name() != wanted.name() {
            self.rename(wanted.name())?;
        }
        self.playing()
    }

    fn restore_scene(&mut self, scene: u32, wanted: &Preset) -> Result<()> {
        let mut playing = self.load_scene(scene, false)?;
        for block in wanted.blocks() {
            let address = format!("{}/{}", block.group, block.node);
            let owns = |preset: &Preset| {
                let own = preset.entry_in(scene, &block);
                own.is_some_and(|own| own.len() > 1)
            };
            let bypasses = |preset: &Preset| {
                let own = preset.entry_in(scene, &block);
                own.is_some_and(|own| own.contains_key("bypass"))
            };
            if !owns(&playing) && (owns(wanted) || bypasses(wanted) && !bypasses(&playing)) {
                playing = self.edit_in_scene(&address)?;
            }
            if owns(&playing) && !owns(wanted) {
                playing = self.share_in_scene(&address)?;
            }
        }
        self.set_like(&wanted.blocks_in(scene))
    }

    /// Give the blocks the settings that others of the same address have.
    pub(super) fn set_like(&mut self, wanted: &[Block]) -> Result<()> {
        let playing = self.playing()?;
        let mut changes: Vec<(String, String, Value)> = Vec::new();
        for block in wanted {
            let address = format!("{}/{}", block.group, block.node);
            let now = playing.block(&address)?;
            for (parameter, value) in &block.parameters {
                let is = now.parameters.get(parameter);
                if !is_reading(parameter) && is.is_some_and(|is| !same(is, value)) {
                    changes.push((address.clone(), parameter.clone(), value.clone()));
                }
            }
        }
        if !changes.is_empty() {
            self.set(changes)?;
        }
        Ok(())
    }

    fn restore_switches(&mut self, wanted: &Preset) -> Result<()> {
        for address in 0..20 {
            let was = wanted.footswitch(address);
            let now = self.playing()?;
            if functions(&now.footswitch(address)) == functions(&was) {
                continue;
            }
            for index in (0..now.footswitch(address).len()).rev() {
                let sent = message::clear_footswitch(address, index as u32);
                self.edit(&sent, |after| after.footswitch(address).len() == index)?;
            }
            for (index, function) in was.iter().enumerate() {
                self.put_on_footswitch(address, index, function)?;
            }
        }
        Ok(())
    }

    /// Add a function that another preset stores, after the `index` that are there.
    pub(super) fn put_on_footswitch(
        &mut self,
        address: u32,
        index: usize,
        function: &Value,
    ) -> Result<()> {
        let sent = message::set_footswitch(address, index as u32, function);
        self.edit(&sent, |after| after.footswitch(address).len() == index + 1)?;
        Ok(())
    }

    pub(super) fn put_on_pedal(
        &mut self,
        pedal: Pedal,
        index: usize,
        function: &Value,
    ) -> Result<()> {
        let sent = message::add_expression(pedal.wire(), function);
        self.edit(&sent, |after| after.pedal(pedal.key()).len() == index + 1)?;
        Ok(())
    }

    fn restore_pedals(&mut self, wanted: &Preset) -> Result<()> {
        for pedal in Pedal::ALL {
            let was = wanted.pedal(pedal.key());
            let now = self.playing()?;
            if functions(&now.pedal(pedal.key())) == functions(&was) {
                continue;
            }
            if !now.pedal(pedal.key()).is_empty() {
                self.clear_expression(pedal, None)?;
            }
            for (index, function) in was.iter().enumerate() {
                self.put_on_pedal(pedal, index, function)?;
            }
        }
        Ok(())
    }
}

/// The blocks to take out to be left with those of `wanted`.
fn extra_blocks(now: &Preset, wanted: &Preset) -> Result<Vec<String>> {
    let kept = wanted.roster();
    let (same, extra): (Vec<_>, Vec<_>) = now
        .roster()
        .into_iter()
        .partition(|block| kept.contains(block));
    if same != kept || now.template() != wanted.template() {
        return invalid(
            "Blocks were removed, replaced or moved since, or the routing changed. Import the file as a preset of its own instead.",
        );
    }
    let extra = extra.into_iter();
    Ok(extra
        .map(|(group, node, _)| format!("{group}/{node}"))
        .collect())
}
