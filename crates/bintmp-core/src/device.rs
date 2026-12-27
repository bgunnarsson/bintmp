//! What can be done with the unit. Every write checks what it was given against the
//! preset being played, and reads back what the unit made of it.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use serde_json::Value;

use crate::{
    Error, Result,
    audio::Audio,
    catalog, invalid,
    message::{self, BASE_SCENE, Bank, Event, Setting},
    preset::{Block, Landing, Preset, same},
    session::{LAPSE, Location, Session, State},
    transport::Transport,
};

mod arrange;
mod assign;
mod copy;
mod general;
mod loudness;
mod record;
mod restore;

pub use assign::{Function, Look, Pedal, Range, Switch};
pub use copy::{Copied, Copy};
pub use loudness::{Guitar, Limit, Loudness, Matched, Measured};

/// How long an unused connection is kept, before Pro Control may have the unit again.
const IDLE: Duration = Duration::from_secs(60);

type Open = Box<dyn Fn() -> Result<Box<dyn Transport>> + Send>;
type Job = Box<dyn FnOnce(&mut Unit) + Send>;

/// The unit, on a thread of its own that keeps the connection alive between calls.
pub struct Device(mpsc::Sender<Job>);

impl Device {
    pub fn new(
        open: impl Fn() -> Result<Box<dyn Transport>> + Send + 'static,
        audio: impl Audio + 'static,
        backups: PathBuf,
    ) -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let mut unit = Unit {
            open: Box::new(open),
            audio: Arc::new(audio),
            backups,
            session: None,
            released: None,
            used: Instant::now(),
            spoiled: Vec::new(),
        };
        thread::spawn(move || {
            loop {
                let job = if unit.session.is_some() {
                    queue.recv_timeout(Duration::from_millis(1))
                } else {
                    queue.recv().map_err(|_| RecvTimeoutError::Disconnected)
                };
                match job {
                    Ok(job) => job(&mut unit),
                    Err(RecvTimeoutError::Timeout) => unit.idle(),
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Self(jobs)
    }

    /// Run one operation. It blocks until the unit has answered.
    pub fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut Unit) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (done, result) = mpsc::channel();
        let job: Job = Box::new(move |unit| {
            let outcome = operation(unit);
            if matches!(
                outcome,
                Err(Error::Closed | Error::Usb(_) | Error::NoAnswer(_))
            ) {
                unit.release();
            }
            // The caller waits for this, so it can only be gone when the process is.
            let _ = done.send(outcome);
        });
        self.0.send(job).map_err(|_| Error::Closed)?;
        result.recv().map_err(|_| Error::Closed)?
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Change {
    pub block: String,
    pub parameter: String,
    pub before: Value,
    pub after: Value,
}

#[derive(Debug, Serialize)]
pub struct Saved {
    pub name: String,
    /// What the slot held before, as a `.preset` file. `None` when it was empty.
    pub backup: Option<PathBuf>,
}

pub struct Unit {
    open: Open,
    audio: Arc<dyn Audio>,
    backups: PathBuf,
    session: Option<Session>,
    /// When the last connection sent its last report.
    released: Option<Instant>,
    used: Instant,
    /// The presets whose playing copy may not be what was asked for, and why. An edit adds
    /// itself here and takes only itself off, so that one that lands does not hide an
    /// earlier one that did not.
    spoiled: Vec<(Option<Location>, String)>,
}

impl Unit {
    /// Let another app have the unit.
    pub fn release(&mut self) {
        if let Some(session) = self.session.take() {
            self.released = Some(session.last_write());
        }
    }

    pub fn state(&mut self) -> Result<&State> {
        let session = self.session()?;
        session.refresh()?;
        Ok(&session.state)
    }

    /// Whether the unit is set to throw unsaved edits away when the scene changes.
    pub fn scenes_discard_edits(&mut self) -> Result<bool> {
        self.session()?.scenes_discard_edits()
    }

    /// The names in a bank, in slot order. Slot 1 comes first.
    pub fn list(&mut self, bank: Bank) -> Result<Vec<String>> {
        let session = self.session()?;
        session.send(&message::preset_list(bank, message::DRAIN))?;
        session.wait("the preset list", |event, _| match event {
            Event::PresetList(got, names) if *got == bank => Some(names.clone()),
            _ => None,
        })
    }

    /// The preset as it plays now, unsaved edits and the current scene included.
    pub fn playing(&mut self) -> Result<Preset> {
        self.session()?.working_copy().map(Preset::new)
    }

    /// A user preset as it is stored.
    pub fn stored(&mut self, slot: u32) -> Result<Preset> {
        self.occupied(slot)?;
        self.read_stored(slot)
    }

    pub fn load(&mut self, target: Location, discard: bool) -> Result<Preset> {
        let names = self.list(target.bank)?;
        let Some(name) = target
            .slot
            .checked_sub(1)
            .and_then(|i| names.get(i as usize))
        else {
            return invalid(format!("There are {} slots in that bank.", names.len()));
        };
        if is_empty(name) {
            return invalid(format!("Slot {} is empty.", target.slot));
        }
        self.keep_edits(discard)?;
        if self.session()?.state.loaded == Some(target) {
            // The unit skips a load of the preset it thinks it already has.
            self.load_slot(neighbour(target, names.len()))?;
        }
        self.load_slot(target)?;
        let playing = self.playing()?;
        self.loaded_whole(target.slot, playing)
    }

    /// Refuse the empty preset that the unit plays in place of one it cannot load.
    fn loaded_whole(&mut self, slot: u32, playing: Preset) -> Result<Preset> {
        if self.session()?.state.preset_error.is_some() || playing.is_empty_template() {
            self.spoil("The unit could not load this preset and plays an empty one in its place.")?;
            return Err(Error::Unproven(format!(
                "The unit could not load slot {slot} and plays an empty preset under its name. What is stored is untouched, so do not save over it."
            )));
        }
        Ok(playing)
    }

    pub fn load_scene(&mut self, scene: u32, discard: bool) -> Result<Preset> {
        let playing = self.playing()?;
        if scene == playing.scene() {
            return Ok(playing);
        }
        // The unit plays an empty preset, or crashes, for a scene that is not there.
        if scene != BASE_SCENE && scene as usize >= playing.scenes().len() {
            return invalid(format!(
                "This preset has {} scenes.",
                playing.scenes().len()
            ));
        }
        if !discard && self.scenes_discard_edits()? {
            self.keep_edits(false)?;
        }
        let session = self.session()?;
        session.state.preset_error = None;
        session.send(&message::load_scene(scene))?;
        let (mut playing, mut arrived) = (false, false);
        let loaded = session.wait("the scene change", |event, _| {
            playing |= matches!(event, Event::WorkingCopy(_));
            arrived |= *event == Event::SceneLoaded(scene);
            if matches!(event, Event::PresetError(_)) {
                return Some(false);
            }
            (playing && arrived).then_some(true)
        })?;
        if !loaded {
            self.spoil("The unit refused a scene change.")?;
            return Err(Error::Refused(
                "the scene did not load. Load the preset again before saving anything.".into(),
            ));
        }
        self.playing()
    }

    /// Add a scene after the ones the preset has. The unit makes it from what is playing,
    /// or from the scene in `copy`.
    pub fn create_scene(&mut self, name: &str, copy: Option<u32>) -> Result<Preset> {
        let name = scene_name(name)?;
        let before = self.playing()?;
        // The slot after the last scene is the one that means the base scene.
        if before.scenes().len() >= BASE_SCENE as usize {
            return invalid(format!("A preset holds {BASE_SCENE} scenes at most."));
        }
        let sent = match copy {
            Some(scene) if scene as usize >= before.scenes().len() => {
                return invalid("There is no such scene to copy.");
            }
            Some(scene) => message::copy_scene(name, scene),
            None => message::create_scene(name),
        };
        let after = self.restructure(&sent, &Event::SceneCreated)?;

        let mut scenes = before.scenes();
        scenes.push(name);
        let landed = after.scenes() == scenes && after.roster() == before.roster();
        self.landed(landed, after)
    }

    /// Change settings on the preset being played. All of them are checked before the
    /// first is sent.
    pub fn set(&mut self, wanted: Vec<(String, String, Value)>) -> Result<Vec<Change>> {
        let before = self.playing()?;
        let mut writes = Vec::new();
        for (address, parameter, value) in wanted {
            let block = before.block(&address)?;
            let Some(current) = block.parameters.get(&parameter).cloned() else {
                let has: Vec<_> = block.parameters.keys().map(String::as_str).collect();
                return invalid(format!(
                    "{address} has no {parameter}. It has: {}.",
                    has.join(", ")
                ));
            };
            let setting = setting(&address, &parameter, &current, &value)?;
            if before.scene() != BASE_SCENE && before.landing(&block, &parameter) != Landing::Scene
            {
                return invalid(format!(
                    "The current scene has no settings of its own for {address}, so {parameter} would not stay in it. Turn on scene editing for the block with edit_block_in_scene, or load the base scene to change it for the whole preset."
                ));
            }
            writes.push((block, parameter, setting, value, current));
        }

        let session = self.session()?;
        for (block, parameter, setting, _, _) in &writes {
            session.send(&message::set_parameter(
                &block.group,
                &block.node,
                parameter,
                setting,
            ))?;
        }

        let after = self.playing()?;
        let mut changes = Vec::new();
        let mut missed = Vec::new();
        for (block, parameter, _, value, before) in writes {
            let address = format!("{}/{}", block.group, block.node);
            let now = after.block(&address)?.parameters[&parameter].clone();
            if !same(&now, &value) {
                missed.push(format!("{address} {parameter} is {now}, not {value}"));
            }
            changes.push(Change {
                block: address,
                parameter,
                before,
                after: now,
            });
        }
        if !missed.is_empty() {
            return Err(Error::Unproven(format!(
                "Not everything took: {}.",
                missed.join("; ")
            )));
        }
        Ok(changes)
    }

    /// Give a block settings of its own in the current scene, starting from how it
    /// sounds there now.
    pub fn edit_in_scene(&mut self, address: &str) -> Result<Preset> {
        let before = self.playing()?;
        if before.scene() == BASE_SCENE {
            return invalid("The base scene is the preset itself. Load one of its scenes first.");
        }
        let block = before.block(address)?;
        let entry = before.scene_entry(&block).cloned().unwrap_or_default();
        if entry.len() > 1 && entry.contains_key("bypass") {
            return Ok(before);
        }
        let session = self.session()?;
        session.send(&message::set_scene_edit(&block.group, &block.node, true))?;
        session.wait("the scene edit switch", |event, _| {
            matches!(event, Event::SceneEditSet).then_some(())
        })?;
        // Turning it on copies the block from the base scene, over what this one had.
        for (parameter, value) in &entry {
            let setting = setting(address, parameter, value, value)?;
            session.send(&message::set_parameter(
                &block.group,
                &block.node,
                parameter,
                &setting,
            ))?;
        }
        let after = self.playing()?;
        let landed = after.scene_entry(&block);
        let kept = entry.iter().all(|(k, v)| {
            landed
                .and_then(|e| e.get(k))
                .is_some_and(|now| same(now, v))
        });
        if landed.is_none_or(|e| e.len() < 2) || !kept {
            self.spoil("Scene editing did not turn on cleanly.")?;
            return Err(Error::Unproven(format!(
                "Scene editing for {address} did not turn on cleanly. Load the preset again before saving."
            )));
        }
        Ok(after)
    }

    /// Put a block before another one, or at the end of a group.
    pub fn insert(&mut self, group: &str, before: Option<&str>, model: &str) -> Result<Preset> {
        let playing = self.on_base()?;
        if !playing.has_group(group) {
            return invalid(format!("This preset has no group {group}."));
        }
        let anchor = match before {
            Some(address) => {
                let block = playing.block(address)?;
                if block.group != group {
                    return invalid(format!("{address} is in {}, not {group}.", block.group));
                }
                Some(block.node)
            }
            None => None,
        };
        catalog::check(&playing.blocks(), model, None)?;
        let sent = message::insert_node(group, anchor.as_deref(), model);
        let after = self.restructure(&sent, &Event::NodeInserted)?;

        let old = playing.roster();
        let now = after.roster();
        let added: Vec<_> = now.iter().filter(|b| !old.contains(b)).collect();
        let landed = now.len() == old.len() + 1
            && matches!(added[..], [(g, _, m)] if g == group && m == model);
        self.landed(landed, after)
    }

    pub fn replace(&mut self, address: &str, model: &str) -> Result<Preset> {
        let playing = self.on_base()?;
        let block = playing.block(address)?;
        catalog::check(&playing.blocks(), model, Some(&block))?;
        let sent = message::replace_node(&block.group, &block.node, model);
        let after = self.restructure(&sent, &Event::NodeReplaced)?;

        let old = playing.roster();
        let now = after.roster();
        let at = old
            .iter()
            .position(|(g, n, _)| (g, n) == (&block.group, &block.node));
        let landed = now.len() == old.len()
            && now.iter().zip(&old).enumerate().all(|(i, (now, old))| {
                if Some(i) == at {
                    now.0 == block.group && now.2 == model
                } else {
                    now == old
                }
            });
        self.landed(landed, after)
    }

    pub fn remove(&mut self, address: &str) -> Result<Preset> {
        let playing = self.on_base()?;
        let block = playing.block(address)?;
        let sent = message::remove_node(&block.group, &block.node);
        let after = self.restructure(&sent, &Event::NodeRemoved)?;

        let mut left = playing.roster();
        left.retain(|(g, n, _)| (g, n) != (&block.group, &block.node));
        let landed = after.roster() == left;
        self.landed(landed, after)
    }

    /// From 0 to 1.
    pub fn set_level(&mut self, level: f64) -> Result<Change> {
        if !(0.0..=1.0).contains(&level) {
            return invalid("The preset level goes from 0 to 1.");
        }
        self.set_global(
            "presetLevel",
            level,
            &message::preset_level(level as f32),
            Preset::level,
        )
    }

    pub fn set_tempo(&mut self, bpm: f64) -> Result<Change> {
        if !(20.0..=300.0).contains(&bpm) {
            return invalid("The tempo goes from 20 to 300 BPM.");
        }
        self.set_global("bpm", bpm, &message::tempo(bpm as f32), Preset::bpm)
    }

    pub fn rename(&mut self, name: &str) -> Result<()> {
        let name = name.trim();
        if name.is_empty() || is_empty(name) {
            return invalid("The unit lists an empty slot under that name. Pick another.");
        }
        self.session()?.send(&message::rename_preset(name))?;
        let now = self.playing()?;
        if now.name() != name {
            return Err(Error::Unproven(format!(
                "The preset is called {:?}, not {name:?}.",
                now.name()
            )));
        }
        Ok(())
    }

    /// Store what is playing in a user slot. `expected` is the name of the preset that
    /// slot holds now, which this replaces, or `None` when it should be empty.
    pub fn save(&mut self, slot: u32, expected: Option<&str>) -> Result<Saved> {
        self.expect(slot, expected)?;
        let session = self.session()?;
        session.refresh()?;
        let loaded = session.state.loaded;
        let refused = session.state.preset_error.is_some();
        if let Some((_, reason)) = self.spoiled.iter().find(|(at, _)| *at == loaded) {
            return invalid(format!(
                "{reason} Load the preset again before saving, or the slot may end up with the wrong blocks."
            ));
        }
        let playing = self.playing()?;
        if refused || playing.is_empty_template() {
            return invalid(
                "The unit refused an edit or plays an empty preset, so saving could store the wrong thing. Load the preset again first.",
            );
        }

        let old = match expected {
            Some(_) => Some(self.read_stored(slot)?),
            None => None,
        };
        let backup = old
            .as_ref()
            .map(|old| self.back_up(slot, old))
            .transpose()?;

        let session = self.session()?;
        session.send(&message::save_preset(slot))?;
        let saved = session.wait("the save", |event, _| match event {
            Event::PresetSaved => Some(true),
            Event::PresetError(_) => Some(false),
            _ => None,
        })?;
        if !saved {
            return Err(Error::Refused("the preset was not saved.".into()));
        }

        let stored = self.read_stored(slot)?;
        // With a scene current, what plays is that scene and what is stored is the base.
        let whole = playing.scene() == BASE_SCENE;
        if stored.name() != playing.name()
            || stored.scenes() != playing.scenes()
            || !matches(&stored, &playing, whole)
        {
            let kept = match &backup {
                Some(path) => format!(" What it held before is in {}.", path.display()),
                None => String::new(),
            };
            return Err(Error::Unproven(format!(
                "Slot {slot} does not hold what was playing after the save.{kept}"
            )));
        }

        let level = |p: &Preset| p.level().unwrap_or_default();
        let level_moved = old.is_none_or(|old| (level(&old) - level(&stored)).abs() > 1e-4);
        if whole && level_moved {
            // Until a real load, returning to the base scene brings the old level back.
            let slots = self.list(Bank::User)?.len();
            let target = Location {
                bank: Bank::User,
                slot,
            };
            self.load_slot(neighbour(target, slots))?;
            self.load_slot(target)?;
        }
        Ok(Saved {
            name: stored.name().to_owned(),
            backup,
        })
    }

    /// Empty a user slot, keeping a backup.
    pub fn clear(&mut self, slot: u32, expected: &str) -> Result<Saved> {
        self.expect(slot, Some(expected))?;
        self.refuse_loaded(slot)?;
        let stored = self.read_stored(slot)?;
        let backup = self.back_up(slot, &stored)?;
        self.session()?.send(&message::clear_preset(slot))?;
        let names = self.fresh_list()?;
        if !is_empty(&names[slot as usize - 1]) {
            return Err(Error::Unproven(format!(
                "Slot {slot} still holds {:?}.",
                names[slot as usize - 1]
            )));
        }
        Ok(Saved {
            name: expected.to_owned(),
            backup: Some(backup),
        })
    }

    /// Put a preset file in the lowest empty user slot, which is where the unit always
    /// puts one, and say which that was.
    pub fn import(&mut self, preset: &Preset) -> Result<u32> {
        let names = self.fresh_list()?;
        let Some(index) = names.iter().position(|n| is_empty(n)) else {
            return invalid("Every user slot is taken. Clear one first.");
        };
        let slot = index as u32 + 1;
        self.session()?
            .send(&message::import_preset(&preset.to_file()))?;
        let names = self.fresh_list()?;
        if is_empty(&names[index]) {
            return Err(Error::Unproven(format!(
                "The import did not arrive in slot {slot}, where it should have. Check the list before trying again."
            )));
        }
        let stored = self.read_stored(slot)?;
        if stored.id() != preset.id() || !matches(&stored, preset, true) {
            return Err(Error::Unproven(format!(
                "Slot {slot} holds {:?}, which is not what was imported.",
                stored.name()
            )));
        }
        Ok(slot)
    }

    /// Write a stored preset to a new file that Pro Control can import too.
    pub fn export(&mut self, slot: u32, path: &Path) -> Result<Preset> {
        let stored = self.stored(slot)?;
        write_new(path, &stored.to_file())?;
        Ok(stored)
    }

    fn session(&mut self) -> Result<&mut Session> {
        self.used = Instant::now();
        let session = match self.session.take() {
            Some(session) => session,
            None => {
                if let Some(released) = self.released.take() {
                    // A host that comes back sooner is sent what the last one was owed.
                    thread::sleep(LAPSE.saturating_sub(released.elapsed()));
                }
                Session::open((self.open)()?)?
            }
        };
        Ok(self.session.insert(session))
    }

    fn idle(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        let lost = session.pump(Duration::from_millis(20)).is_err();
        if lost || self.used.elapsed() > IDLE {
            self.release();
        }
    }

    /// Keep the preset being played in a file, unsaved edits and all.
    pub fn snapshot(&mut self, folder: &Path, label: &str) -> Result<(Preset, PathBuf)> {
        let whole = self.whole()?;
        let name = format!("{} {label}", whole.name());
        let path = keep(folder, name.trim(), &whole)?;
        Ok((whole, path))
    }

    /// The user list from a new connection. One that has just written a slot can be
    /// given the list from before.
    fn fresh_list(&mut self) -> Result<Vec<String>> {
        // Leaves the unit time to have read what was sent last.
        self.session()?.pump(Duration::from_millis(200))?;
        self.release();
        self.list(Bank::User)
    }

    fn load_slot(&mut self, target: Location) -> Result<()> {
        self.spoiled.clear();
        let session = self.session()?;
        session.state.preset_error = None;
        session.send(&message::load_preset(target.bank, target.slot))?;
        let (mut playing, mut arrived, mut described) = (false, false, false);
        session.wait("the preset to load", |event, state| {
            playing |= matches!(event, Event::WorkingCopy(_));
            arrived |= matches!(event, Event::PresetLoaded { .. }) && state.loaded == Some(target);
            described |= arrived && matches!(event, Event::PresetInfo { .. });
            (playing && described).then_some(())
        })
    }

    fn keep_edits(&mut self, discard: bool) -> Result<()> {
        if discard {
            return Ok(());
        }
        let session = self.session()?;
        session.refresh()?;
        if session.state.dirty == Some(true) {
            return invalid(format!(
                "{:?} has unsaved edits, and this would lose them. Save it first, or say to discard them.",
                session.state.name
            ));
        }
        Ok(())
    }

    fn spoil(&mut self, reason: &str) -> Result<()> {
        let loaded = self.session()?.state.loaded;
        self.spoiled.push((loaded, reason.to_owned()));
        Ok(())
    }

    /// The preset being played, for an edit to its blocks. A save can lose one made
    /// while a scene is current.
    fn on_base(&mut self) -> Result<Preset> {
        let playing = self.playing()?;
        if playing.scene() != BASE_SCENE {
            return invalid(
                "Blocks can only be added, replaced or removed in the base scene. Load it first with load_scene.",
            );
        }
        Ok(playing)
    }

    fn restructure(&mut self, sent: &[u8], confirm: &Event) -> Result<Preset> {
        // Stays set if anything below fails: the edit may or may not have landed.
        self.spoil("An edit to the blocks or scenes was not confirmed.")?;
        let session = self.session()?;
        session.state.preset_error = None;
        session.send(sent)?;
        let confirmed = session.wait("the edit", |event, _| match event {
            Event::PresetError(_) => Some(false),
            event => (event == confirm).then_some(true),
        });
        match confirmed {
            Ok(true) | Err(Error::NoAnswer(_)) => self.playing(),
            Ok(false) => Err(Error::Refused(
                "the edit did not go in. Load the preset again before saving.".into(),
            )),
            Err(error) => Err(error),
        }
    }

    /// Send an edit and read the preset back. `landed` says whether it is there.
    fn edit(&mut self, sent: &[u8], landed: impl Fn(&Preset) -> bool) -> Result<Preset> {
        // Stays set if anything below fails, as in `restructure`.
        self.spoil("An edit was not confirmed.")?;
        let session = self.session()?;
        session.state.preset_error = None;
        session.send(sent)?;
        let mut after = self.playing()?;
        if !landed(&after) && self.session()?.state.preset_error.is_none() {
            self.session()?.pump(Duration::from_millis(300))?;
            after = self.playing()?;
        }
        if let Some(code) = self.session()?.state.preset_error {
            return Err(Error::Refused(format!(
                "error {code}. Load the preset again before saving."
            )));
        }
        let landed = landed(&after);
        self.landed(landed, after)
    }

    /// Close the edit that `restructure` or `edit` opened.
    fn landed(&mut self, landed: bool, after: Preset) -> Result<Preset> {
        if !landed {
            return Err(Error::Unproven(
                "The preset is not what this edit should have made it. Look at the preset before trying again, and load it again before saving.".into(),
            ));
        }
        self.spoiled.pop();
        Ok(after)
    }

    fn set_global(
        &mut self,
        parameter: &str,
        value: f64,
        sent: &[u8],
        read: impl Fn(&Preset) -> Option<f64>,
    ) -> Result<Change> {
        let before = read(&self.playing()?).into();
        self.session()?.send(sent)?;
        let after = read(&self.playing()?).into();
        if !same(&after, &value.into()) {
            return Err(Error::Unproven(format!(
                "{parameter} is {after}, not {value}."
            )));
        }
        Ok(Change {
            block: "preset".into(),
            parameter: parameter.into(),
            before,
            after,
        })
    }

    /// The name in a slot, once it is known to hold a preset.
    fn occupied(&mut self, slot: u32) -> Result<String> {
        match self.slot_name(slot)? {
            Some(name) => Ok(name),
            None => invalid(format!("Slot {slot} is empty.")),
        }
    }

    fn slot_name(&mut self, slot: u32) -> Result<Option<String>> {
        let names = self.list(Bank::User)?;
        match slot.checked_sub(1).and_then(|i| names.get(i as usize)) {
            Some(name) => Ok(Some(name.clone()).filter(|n| !is_empty(n))),
            None => invalid(format!("User slots go from 1 to {}.", names.len())),
        }
    }

    /// Refuse to touch a slot that does not hold what the caller thinks it does.
    fn expect(&mut self, slot: u32, expected: Option<&str>) -> Result<()> {
        let holds = self.slot_name(slot)?;
        if holds.as_deref() != expected {
            return invalid(match holds {
                Some(name) => format!("Slot {slot} holds {name:?}."),
                None => format!("Slot {slot} is empty."),
            });
        }
        Ok(())
    }

    fn refuse_loaded(&mut self, slot: u32) -> Result<()> {
        let loaded = self.state()?.loaded;
        let target = Location {
            bank: Bank::User,
            slot,
        };
        if loaded == Some(target) {
            return invalid("That preset is loaded. Load another one first.");
        }
        Ok(())
    }

    fn read_stored(&mut self, slot: u32) -> Result<Preset> {
        Preset::parse(&self.session()?.stored_preset(slot)?)
    }

    fn back_up(&self, slot: u32, preset: &Preset) -> Result<PathBuf> {
        keep(
            &self.backups,
            &format!("{slot:03}-{}", preset.name()),
            preset,
        )
    }
}

/// Write a preset to a file of its own, under a name with the time in it.
fn keep(folder: &Path, name: &str, preset: &Preset) -> Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let name: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let path = folder.join(format!("{name}-{time}.preset"));
    write_new(&path, &preset.to_file())?;
    Ok(path)
}

fn scene_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("base") {
        return invalid("A scene needs a name of its own, and \"base\" is the preset itself.");
    }
    Ok(name)
}

pub fn is_empty(name: &str) -> bool {
    matches!(name, "" | "--" | "Empty")
}

fn neighbour(target: Location, slots: usize) -> Location {
    let slot = if (target.slot as usize) < slots {
        target.slot + 1
    } else {
        target.slot - 1
    };
    Location { slot, ..target }
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = fs::File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

/// The value as the unit takes it, when it is the kind of value that is there now.
fn setting(address: &str, parameter: &str, current: &Value, value: &Value) -> Result<Setting> {
    match (current, value) {
        (Value::Number(now), Value::Number(n)) if !now.is_f64() => {
            let number = n.as_f64().unwrap_or_default();
            if number.fract() != 0.0 || number.abs() > f64::from(i32::MAX) {
                return invalid(format!(
                    "{address} {parameter} takes a whole number, not {value}."
                ));
            }
            Ok(Setting::Whole(number as i32))
        }
        (Value::Number(_), Value::Number(n)) => {
            let number = n.as_f64().unwrap_or_default() as f32;
            if !number.is_finite() {
                return invalid(format!("{value} is too large a number."));
            }
            Ok(Setting::Number(number))
        }
        (Value::Bool(_), Value::Bool(on)) => Ok(Setting::Switch(*on)),
        (Value::String(_), Value::String(text)) => Ok(Setting::Text(text.clone())),
        _ => invalid(format!(
            "{address} {parameter} is {current} now, and {value} is another kind of value."
        )),
    }
}

/// Whether two presets hold the same blocks, and with `settings` the same settings.
fn matches(a: &Preset, b: &Preset, settings: bool) -> bool {
    let equal = |a: &Block, b: &Block| {
        a.parameters.len() == b.parameters.len()
            && a.parameters
                .iter()
                .all(|(k, v)| b.parameters.get(k).is_some_and(|other| same(v, other)))
    };
    a.roster() == b.roster()
        && (!settings || a.blocks().iter().zip(&b.blocks()).all(|(a, b)| equal(a, b)))
}
