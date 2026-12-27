//! A unit that is not there, to build and test against.
//!
//! It follows what TMP Companion wrote down about firmware 1.8.58, traps included, and
//! reports the newest version the catalog is right for. It forgets a silent host, skips a
//! load it thinks is redundant, and goes down for good on an insert the real one would
//! crash on. It is only as right as those notes.

mod general;

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde_json::{Map, Value, json};

use crate::{
    Error, Result,
    audio::{Audio, RATE},
    catalog,
    device::Guitar,
    message::{BASE_SCENE, CONNECTION, PRESET, SETTINGS, message},
    preset::{Block, Landing, Preset},
    protocol,
    transport::Transport,
    wire::{Fields, Message, Reassembler, Report, deflate, frame, inflate, xor_preset},
};

const SLOTS: usize = 12;
const LAPSE: Duration = Duration::from_millis(750);
const DRAIN: u64 = 3;

/// The simulated unit. Its presets outlive a connection, as the real one's do.
#[derive(Clone)]
pub struct Simulator(Arc<Mutex<Unit>>);

/// Plays through the simulated preset, which only turns the guitar up and down.
struct Sound(Arc<Mutex<Unit>>);

struct Connection {
    unit: Arc<Mutex<Unit>>,
    reassembler: Reassembler,
    queue: Vec<Vec<u8>>,
    replies: VecDeque<Vec<u8>>,
    heard: Option<Instant>,
}

struct Unit {
    user: Vec<Option<Value>>,
    factory: Vec<Value>,
    /// The loaded preset with its unsaved edits, as a save would store it.
    working: Value,
    loaded: (u64, u64),
    /// The song it was loaded from, or 0.
    song: u64,
    dirty: bool,
    general: general::General,
    crashed: bool,
}

impl Default for Simulator {
    fn default() -> Self {
        let presets: Vec<Value> = serde_json::from_str(PRESETS).expect("the presets are valid");
        let mut user: Vec<_> = presets.iter().cloned().map(Some).collect();
        user.resize(SLOTS, None);
        Self(Arc::new(Mutex::new(Unit {
            working: presets[0].clone(),
            factory: presets,
            user,
            loaded: (1, 1),
            song: 0,
            dirty: false,
            general: general::General::default(),
            crashed: false,
        })))
    }
}

impl Simulator {
    pub fn connect(&self) -> Result<Box<dyn Transport>> {
        Ok(Box::new(Connection {
            unit: self.0.clone(),
            reassembler: Reassembler::default(),
            queue: Vec::new(),
            replies: VecDeque::new(),
            heard: None,
        }))
    }

    pub fn audio(&self) -> impl Audio + use<> {
        Sound(self.0.clone())
    }

    /// Whether the unit takes its sound from the computer, and not from the guitar.
    pub fn reamping(&self) -> bool {
        self.unit().general.setting("reampModeActive") == true
    }

    /// Set the unit to throw unsaved edits away when the scene changes.
    pub fn discard_edits_on_scene_change(&self) {
        self.unit().general.set("sceneChangeBehavior", &json!(1));
    }

    pub fn crashed(&self) -> bool {
        self.unit().crashed
    }

    /// Store a body as it is, whether or not the unit could load it.
    pub fn store(&self, slot: usize, preset: Value) {
        self.unit().user[slot - 1] = Some(preset);
    }

    pub fn stored(&self, slot: usize) -> Option<Preset> {
        self.unit().user[slot - 1].clone().map(Preset::new)
    }

    fn unit(&self) -> std::sync::MutexGuard<'_, Unit> {
        self.0.lock().expect("no simulated call panicked")
    }
}

impl Transport for Connection {
    fn write(&mut self, report: &Report) -> Result<()> {
        if self
            .unit
            .lock()
            .expect("no simulated call panicked")
            .crashed
        {
            return Err(Error::Usb("the simulated unit crashed".into()));
        }
        let open = self.heard.is_some_and(|at| at.elapsed() < LAPSE);
        if !open {
            self.heard = None;
            self.replies.clear();
            self.queue.clear();
        }
        if open {
            self.heard = Some(Instant::now());
        }
        let Some(body) = self.reassembler.push(&[&[0], &report[..]].concat()) else {
            return Ok(());
        };
        let top = Fields::parse(&body).expect("bintmp sends whole messages");
        let connects = top
            .message(CONNECTION)
            .is_some_and(|c| c.message(1).is_some());
        if connects || !open {
            let reply = match (connects, open) {
                (true, false) => {
                    self.heard = Some(Instant::now());
                    message(CONNECTION, 2, Message::new().uint(1, 1))
                }
                (true, true) => message(CONNECTION, 3, Message::new().uint(1, 1)),
                (false, _) => message(CONNECTION, 3, Message::new()),
            };
            self.reply(reply);
            return Ok(());
        }
        match top.uint(10) {
            0 => self.answer(&body),
            1 | 2 => self.queue.push(body),
            DRAIN => {
                self.queue.push(body);
                for body in std::mem::take(&mut self.queue) {
                    self.answer(&body);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        if self.replies.is_empty() {
            std::thread::sleep(timeout);
        }
        Ok(self.replies.pop_front())
    }
}

impl Audio for Sound {
    fn play(&self, guitar: &[f32]) -> Result<Vec<f32>> {
        let unit = self.0.lock().expect("no simulated call panicked");
        let preset = Preset::new(unit.overlaid());
        let amps = preset.blocks().into_iter().filter(|b| {
            let bypassed = b.parameters.get("bypass");
            bypassed != Some(&json!(true))
        });
        let level = |b: Block| b.parameters.get("outputLevel").and_then(Value::as_f64);
        let gain = amps.filter_map(level).product::<f64>() * preset.level().unwrap_or_default();
        let live = unit.general.setting("reampModeActive") == true;
        let heard = guitar.iter().enumerate().flat_map(|(i, sample)| {
            // Without the guitar there is only the unit's own noise, which never changes.
            let noise = if i % 48 < 24 { 0.001 } else { -0.001 };
            let sample = if live { *sample } else { noise };
            [sample * gain as f32; 2]
        });
        Ok(heard.collect())
    }

    /// Someone who waits a second, and then plays what bintmp comes with.
    fn record(&self, samples: usize) -> Result<Vec<f32>> {
        let unit = self.0.lock().expect("no simulated call panicked");
        if unit.general.setting("reampModeActive") == true {
            return Ok(vec![0.0; samples]);
        }
        let mut heard = vec![0.0; RATE as usize];
        heard.extend(Guitar::SingleCoil.samples());
        heard.resize(samples, 0.0);
        Ok(heard)
    }
}

impl Connection {
    fn reply(&mut self, body: Vec<u8>) {
        for report in frame(&body) {
            self.replies.push_back([&[0], &report[..]].concat());
        }
    }

    fn answer(&mut self, body: &[u8]) {
        let replies = {
            let mut unit = self.unit.lock().expect("no simulated call panicked");
            unit.handle(body).unwrap_or_default()
        };
        for reply in replies {
            self.reply(reply);
        }
    }
}

impl Unit {
    /// `None` for what it does not answer.
    fn handle(&mut self, body: &[u8]) -> Option<Vec<Vec<u8>>> {
        self.known(body).or_else(|| {
            let (name, value) = protocol::decode(body)?;
            if name == "setPresetInputImpedanceMode" {
                self.working["inputImpedanceMode"] = value["presetInputImpedanceMode"].clone();
                return Some(self.edited());
            }
            self.general.handle(name, &value)
        })
    }

    fn known(&mut self, body: &[u8]) -> Option<Vec<Vec<u8>>> {
        let top = Fields::parse(body)?;
        if let Some(settings) = top.message(SETTINGS) {
            if settings.message(1).is_some() {
                let newest = catalog::firmware().last()?;
                let version = Message::new().string(1, newest);
                return Some(vec![message(SETTINGS, 2, version)]);
            }
            let tempo = settings.message(12)?;
            self.working["bpm"] = json!(tempo.float(1)?);
            return Some(self.edited());
        }
        let preset = top.message(PRESET)?;
        let (field, value) = preset.iter().next()?;
        let crate::wire::Value::Bytes(value) = value else {
            return None;
        };
        self.preset(field, &Fields::parse(value)?)
    }

    fn preset(&mut self, field: u32, f: &Fields) -> Option<Vec<Vec<u8>>> {
        let slot = |n: u32| (f.uint(n) as usize).checked_sub(1);
        match field {
            1 => Some(vec![self.location(), self.info()]),
            2 => Some(vec![self.playing()]),
            4 => {
                let names: Vec<String> = match f.uint(1) {
                    1 => self
                        .user
                        .iter()
                        .map(|p| p.as_ref().map_or("--".into(), name))
                        .collect(),
                    4 => self.factory.iter().map(name).collect(),
                    _ => Vec::new(),
                };
                let list = names
                    .iter()
                    .fold(Message::new().uint(1, f.uint(1)), |list, name| {
                        list.message(2, Message::new().string(1, name))
                    });
                Some(vec![message(PRESET, 5, list)])
            }
            8 => {
                let stored = self.user.get(slot(2)?)?;
                let json = stored.as_ref().map_or("{}".into(), Value::to_string);
                let fields = Message::new()
                    .uint(1, 1)
                    .uint(2, f.uint(2))
                    .string(3, &json);
                Some(vec![message(PRESET, 9, fields)])
            }
            // A song plays a user preset.
            10 => {
                self.song = f.uint(4);
                self.load((if f.uint(1) == 5 { 1 } else { f.uint(1) }, f.uint(6)))
            }
            12 => {
                let whole = f.iter().find_map(|(field, v)| match v {
                    crate::wire::Value::Uint(v) if field == 4 => Some(v as i32),
                    _ => None,
                });
                let value = whole
                    .map(|v| json!(v))
                    .or_else(|| f.float(5).map(|v| json!(v)))
                    .or_else(|| f.string(6).map(Value::from))
                    .unwrap_or_else(|| json!(f.uint(7) != 0));
                self.change(&f.string(1)?, &f.string(2)?, &f.string(3)?, value)?;
                Some(self.edited())
            }
            13 => {
                self.working["info"]["displayName"] = f.string(1)?.into();
                Some(self.edited())
            }
            14 => {
                *self.user.get_mut(slot(1)?)? = Some(self.working.clone());
                self.loaded = (1, f.uint(1));
                self.dirty = false;
                Some(vec![
                    message(PRESET, 25, Message::new().uint(1, 1)),
                    self.info(),
                ])
            }
            15 => {
                *self.user.get_mut(slot(1)?)? = None;
                Some(Vec::new())
            }
            16 => {
                let (from, to) = (slot(1)?, slot(2)?);
                let moved = self.user.remove(from);
                self.user.insert(to, moved);
                if self.loaded == (1, f.uint(1)) {
                    self.loaded.1 = f.uint(2);
                }
                Some(Vec::new())
            }
            34 => self.insert(&f.string(1)?, f.string(2), &f.string(3)?),
            35 => {
                let nodes = self.nodes(&f.string(1)?)?;
                let node = f.string(2)?;
                nodes.retain(|n| n["nodeId"] != *node);
                let mut replies = vec![message(PRESET, 36, Message::new().string(2, &node))];
                replies.extend(self.edited());
                Some(replies)
            }
            37 => {
                let (group, node) = (f.string(1)?, f.string(3)?);
                let nodes = self.nodes(&group)?;
                let at = nodes.iter().position(|n| n["nodeId"] == *node)?;
                let mut moved = nodes.remove(at);
                let to = self.nodes(&f.string(2)?)?;
                let before = f.string(4);
                let at = before.and_then(|b| to.iter().position(|n| n["nodeId"] == *b));
                if to.iter().any(|n| n["nodeId"] == *node) {
                    moved["nodeId"] = json!(format!("{node}_moved"));
                }
                to.insert(at.unwrap_or(to.len()), moved);
                Some(self.edited())
            }
            39 => self.replace(&f.string(1)?, &f.string(2)?, &f.string(3)?),
            43 => {
                let template = f.string(1)?;
                if template.ends_with("Series") {
                    let groups = self.working["audioGraph"]["guitarNodes"].as_object_mut()?;
                    for (_, nodes) in groups.iter_mut().filter(|(group, _)| *group != "G1") {
                        *nodes = json!([]);
                    }
                }
                self.working["audioGraph"]["template"] = json!(template);
                Some(self.edited())
            }
            54 => {
                // What it cannot read, it swaps for a function of its own.
                let function = serde_json::from_str(&f.string(3)?)
                    .unwrap_or_else(|_| json!({ "func": "mode" }));
                let row = self.working["ftsw"].get_mut(f.uint(1) as usize)?;
                let row = functions(row)?;
                match row.get_mut(f.uint(2) as usize) {
                    Some(old) => *old = function,
                    None => row.push(function),
                }
                Some(self.edited())
            }
            55 => {
                let row = self.working["ftsw"].get_mut(f.uint(1) as usize)?;
                remove(functions(row)?, f.uint(2))?;
                Some(self.edited())
            }
            56 => {
                let function = serde_json::from_str(&f.string(2)?).ok()?;
                functions(self.pedal(f.uint(1))?)?.push(function);
                Some(self.edited())
            }
            57 => {
                remove(functions(self.pedal(f.uint(1))?)?, f.uint(2))?;
                Some(self.edited())
            }
            76 => {
                self.working["audioGraph"]["presetLevel"] = json!(f.float(1)?);
                Some(self.edited())
            }
            100 => self.replace(&f.string(1)?, &f.string(2)?, &f.string(3)?),
            101 => self.scene(f.uint(1)),
            103 => {
                let name = f.string(1)?;
                let groups = self.working["audioGraph"]["guitarNodes"].as_object()?;
                let own: Map<_, _> = groups
                    .iter()
                    .map(|(group, nodes)| {
                        let nodes = nodes.as_array().into_iter().flatten();
                        let copies: Map<_, _> = nodes
                            .filter_map(|n| {
                                let entry = json!({ "dspUnitParameters": n["dspUnitParameters"] });
                                Some((n["nodeId"].as_str()?.to_owned(), entry))
                            })
                            .collect();
                        (group.clone(), Value::Object(copies))
                    })
                    .collect();
                let scenes = self.working["scenes"].as_array_mut()?;
                let slot = scenes.len() as u64;
                scenes.push(json!({ "sceneName": name, "guitarNodes": own }));
                let created = Message::new().uint(1, slot).string(2, &name);
                let mut replies = vec![message(PRESET, 104, created)];
                replies.extend(self.edited());
                Some(replies)
            }
            105 => {
                remove(self.working["scenes"].as_array_mut()?, f.uint(1))?;
                Some(self.edited())
            }
            107 => {
                let (node, group) = (f.string(1)?, f.string(2)?);
                if f.uint(3) == 0 {
                    let scene = self.working["lastLoadedScene"].as_u64()? as usize;
                    let entry = &mut self.working["scenes"][scene]["guitarNodes"][&group][&node];
                    let own = entry["dspUnitParameters"].as_object_mut()?;
                    own.retain(|parameter, _| parameter == "bypass");
                    return Some(self.edited());
                }
                let block = Preset::new(self.working.clone())
                    .block(&format!("{group}/{node}"))
                    .ok()?;
                let scene = self.working["lastLoadedScene"].as_u64()? as usize;
                self.working["scenes"][scene]["guitarNodes"][&group][&node] =
                    json!({ "dspUnitParameters": block.parameters });
                let mut replies = vec![message(PRESET, 108, Message::new().string(1, &node))];
                replies.extend(self.edited());
                Some(replies)
            }
            109 => {
                let scene = self.working["scenes"].get_mut(f.uint(1) as usize)?;
                scene["sceneName"] = f.string(2)?.into();
                Some(self.edited())
            }
            117 => {
                let file = inflate(f.bytes(1)?)?;
                let preset = serde_json::from_slice(&xor_preset(&file)).ok()?;
                *self.user.iter_mut().find(|p| p.is_none())? = Some(preset);
                Some(Vec::new())
            }
            128 => {
                let scenes = self.working["scenes"].as_array_mut()?;
                let moved = remove(scenes, f.uint(1))?;
                scenes.insert(f.uint(2) as usize, moved);
                Some(self.edited())
            }
            131 => {
                let scenes = self.working["scenes"].as_array_mut()?;
                let mut copy = scenes.get(f.uint(2) as usize)?.clone();
                let slot = scenes.len() as u64;
                copy["sceneName"] = f.string(1)?.into();
                scenes.push(copy);
                let created = Message::new().uint(1, slot).string(2, &f.string(1)?);
                let mut replies = vec![message(PRESET, 104, created)];
                replies.extend(self.edited());
                Some(replies)
            }
            _ => None,
        }
    }

    fn load(&mut self, target: (u64, u64)) -> Option<Vec<Vec<u8>>> {
        let index = (target.1 as usize).checked_sub(1)?;
        let mut replies = Vec::new();
        if self.loaded != target || self.dirty {
            let body = match target.0 {
                1 => self.user.get(index)?.clone(),
                _ => self.factory.get(index).cloned(),
            };
            let loadable = body
                .clone()
                .is_some_and(|b| Preset::from_file(b.to_string().as_bytes()).is_ok());
            if body.is_some() && !loadable {
                replies.push(message(PRESET, 53, Message::new().uint(1, 6)));
            }
            let shown = body.as_ref().map_or("--".into(), name);
            self.working = body.filter(|_| loadable).unwrap_or_else(|| {
                json!({
                    "info": { "displayName": shown, "preset_id": "af08d1ac-0000" },
                    "audioGraph": { "guitarNodes": { "G1": [] }, "presetLevel": 0.5 },
                    "lastLoadedScene": BASE_SCENE,
                    "scenes": [],
                })
            });
            self.loaded = target;
            self.dirty = false;
        }
        let scene = self.working["lastLoadedScene"].as_u64()?;
        replies.extend([
            self.playing(),
            self.location(),
            self.info(),
            message(PRESET, 102, Message::new().uint(1, scene)),
        ]);
        Some(replies)
    }

    fn scene(&mut self, scene: u64) -> Option<Vec<Vec<u8>>> {
        if self.general.setting("sceneChangeBehavior") == 1 && self.loaded.0 == 1 {
            self.working = self.user[self.loaded.1 as usize - 1].clone()?;
        }
        if scene != u64::from(BASE_SCENE)
            && scene as usize >= self.working["scenes"].as_array()?.len()
        {
            self.crashed = true;
            return None;
        }
        if self.working["lastLoadedScene"] == scene {
            return Some(self.edited());
        }
        self.working["lastLoadedScene"] = scene.into();
        let mut replies = vec![
            self.playing(),
            message(PRESET, 102, Message::new().uint(1, scene)),
        ];
        replies.extend(self.edited());
        Some(replies)
    }

    fn change(&mut self, group: &str, node: &str, parameter: &str, value: Value) -> Option<()> {
        let preset = Preset::new(self.working.clone());
        let block = preset.block(&format!("{group}/{node}")).ok()?;
        let settings = match preset.landing(&block, parameter) {
            Landing::Nowhere => return Some(()),
            Landing::Base => self
                .nodes(group)?
                .iter_mut()
                .find(|n| n["nodeId"] == *node)?,
            Landing::Scene => {
                &mut self.working["scenes"][preset.scene() as usize]["guitarNodes"][group][node]
            }
        };
        let setting = &mut settings["dspUnitParameters"][parameter];
        // The unit ignores a float for a setting it keeps as a whole number.
        if !(setting.is_i64() && value.is_f64()) {
            *setting = value;
        }
        Some(())
    }

    fn insert(&mut self, group: &str, before: Option<String>, model: &str) -> Option<Vec<Vec<u8>>> {
        let total = catalog::load(&Preset::new(self.working.clone()).blocks());
        let nodes = self.nodes(group)?;
        let at = match before {
            Some(node) => nodes.iter().position(|n| n["nodeId"] == *node),
            None => Some(nodes.len()),
        };
        let Some(at) = at.filter(|_| (total + catalog::cost(model)).round() <= catalog::budget())
        else {
            self.crashed = true;
            return None;
        };
        let node = fresh(nodes, model);
        nodes.insert(at, node.clone());
        self.copy_to_scenes(group, &node);
        Some(self.confirm(33, &node))
    }

    fn replace(&mut self, group: &str, node: &str, model: &str) -> Option<Vec<Vec<u8>>> {
        let nodes = self.nodes(group)?;
        let Some(at) = nodes.iter().position(|n| n["nodeId"] == *node) else {
            return Some(vec![message(PRESET, 53, Message::new().uint(1, 14))]);
        };
        nodes.remove(at);
        let new = fresh(nodes, model);
        nodes.insert(at, new.clone());
        for scene in self.working["scenes"].as_array_mut().into_iter().flatten() {
            if let Some(own) = scene["guitarNodes"][group].as_object_mut() {
                own.remove(node);
            }
        }
        self.copy_to_scenes(group, &new);
        Some(self.confirm(40, &new))
    }

    /// The unit gives every scene its own copy of a new block, turned on like the block.
    fn copy_to_scenes(&mut self, group: &str, node: &Value) {
        let id = node["nodeId"].as_str().unwrap_or_default();
        for scene in self.working["scenes"].as_array_mut().into_iter().flatten() {
            scene["guitarNodes"][group][id] =
                json!({ "dspUnitParameters": node["dspUnitParameters"] });
        }
    }

    fn confirm(&mut self, field: u32, node: &Value) -> Vec<Vec<u8>> {
        let mut replies = vec![message(
            PRESET,
            field,
            Message::new().string(3, &node.to_string()),
        )];
        replies.extend(self.edited());
        replies
    }

    fn nodes(&mut self, group: &str) -> Option<&mut Vec<Value>> {
        self.working["audioGraph"]["guitarNodes"]
            .get_mut(group)?
            .as_array_mut()
    }

    fn pedal(&mut self, pedal: u64) -> Option<&mut Value> {
        let name = ["exp1", "exp2", "midiExp1", "midiExp2", "toe"].get(pedal as usize)?;
        self.working["exp"].get_mut(name)
    }

    /// The preset with the current scene laid over it.
    fn overlaid(&self) -> Value {
        let mut playing = self.working.clone();
        let scene = self.working["lastLoadedScene"].as_u64().unwrap_or_default() as usize;
        let groups = playing["audioGraph"]["guitarNodes"].as_object_mut();
        for (group, nodes) in groups.into_iter().flatten() {
            for node in nodes.as_array_mut().into_iter().flatten() {
                let id = node["nodeId"].as_str().unwrap_or_default().to_owned();
                let own = &self.working["scenes"][scene]["guitarNodes"][&group][&id];
                for (key, value) in own["dspUnitParameters"].as_object().into_iter().flatten() {
                    node["dspUnitParameters"][key] = value.clone();
                }
            }
        }
        playing
    }

    fn playing(&self) -> Vec<u8> {
        let block = deflate(self.overlaid().to_string().as_bytes());
        message(PRESET, 3, Message::new().bytes(1, &block))
    }

    fn edited(&mut self) -> Vec<Vec<u8>> {
        self.dirty = true;
        vec![self.info()]
    }

    fn info(&self) -> Vec<u8> {
        let fields = Message::new()
            .string(1, &name(&self.working))
            .uint(2, self.dirty.into());
        message(PRESET, 22, fields)
    }

    fn location(&self) -> Vec<u8> {
        let (tab, slot) = self.loaded;
        let fields = Message::new().uint(1, tab).uint(4, self.song);
        message(PRESET, 11, fields.uint(6, slot))
    }
}

/// The functions of a footswitch or pedal, which can hold nothing or an empty one.
fn functions(row: &mut Value) -> Option<&mut Vec<Value>> {
    if row.is_null() {
        *row = json!([]);
    }
    let functions = row.as_array_mut()?;
    functions.retain(|f| f.get("func").is_some());
    Some(functions)
}

fn remove(list: &mut Vec<Value>, index: u64) -> Option<Value> {
    ((index as usize) < list.len()).then(|| list.remove(index as usize))
}

fn name(preset: &Value) -> String {
    Preset::new(preset.clone()).name().to_owned()
}

const PRESETS: &str = include_str!("../data/simulated-presets.json");

/// A new node of `model`, under the first id of its kind that is free.
fn fresh(nodes: &[Value], model: &str) -> Value {
    let taken = |id: &str| nodes.iter().any(|n| n["nodeId"] == *id);
    let mut id = model.to_owned();
    let mut copy = 0;
    while taken(&id) {
        copy += 1;
        id = format!("{model}_{copy}");
    }
    let mut settings = Map::from_iter([
        ("bypass".to_owned(), json!(false)),
        ("bypassType".to_owned(), json!("Pre")),
        ("level".to_owned(), json!(0.5)),
    ]);
    // A block that is in its presets gets the settings it has there.
    let presets: Vec<Value> = serde_json::from_str(PRESETS).expect("the presets are valid");
    let known = presets.into_iter().map(Preset::new).find_map(|preset| {
        let mut blocks = preset.blocks().into_iter();
        blocks.find(|block| block.model == model)
    });
    if let Some(known) = known {
        settings = known.parameters;
        settings.insert("bypass".to_owned(), json!(false));
    }
    if model == "ACD_PolyPitchShifter" {
        settings.insert("pitchshiftcoarse".to_owned(), json!(-2));
    }
    json!({ "FenderId": model, "nodeId": id, "nodeType": "dspUnit", "dspUnitParameters": settings })
}
