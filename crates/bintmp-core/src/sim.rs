//! A unit that is not there, to build and test against.
//!
//! It follows what TMP Companion wrote down about firmware 1.8.58, traps included, and
//! reports the newest version the catalog is right for. It forgets a silent host, skips a
//! load it thinks is redundant, and goes down for good on an insert the real one would
//! crash on. It is only as right as those notes.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde_json::{Map, Value, json};

use crate::{
    Error, Result, catalog,
    message::{BASE_SCENE, CONNECTION, PRESET, SETTINGS, message},
    preset::{Landing, Preset},
    transport::Transport,
    wire::{Fields, Message, Reassembler, Report, deflate, frame, inflate, xor_preset},
};

const SLOTS: usize = 12;
const LAPSE: Duration = Duration::from_millis(750);
const DRAIN: u64 = 3;

/// The simulated unit. Its presets outlive a connection, as the real one's do.
#[derive(Clone)]
pub struct Simulator(Arc<Mutex<Unit>>);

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
    dirty: bool,
    scenes_discard: bool,
    crashed: bool,
}

impl Default for Simulator {
    fn default() -> Self {
        let presets: Vec<Value> =
            serde_json::from_str(include_str!("../data/simulated-presets.json"))
                .expect("simulated-presets.json is valid");
        let mut user: Vec<_> = presets.iter().cloned().map(Some).collect();
        user.resize(SLOTS, None);
        Self(Arc::new(Mutex::new(Unit {
            working: presets[0].clone(),
            factory: presets,
            user,
            loaded: (1, 1),
            dirty: false,
            scenes_discard: false,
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

    /// Set the unit to throw unsaved edits away when the scene changes.
    pub fn discard_edits_on_scene_change(&self) {
        self.unit().scenes_discard = true;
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
        let top = Fields::parse(body)?;
        if let Some(settings) = top.message(SETTINGS) {
            if settings.message(1).is_some() {
                let newest = catalog::firmware().last()?;
                let version = Message::new().string(1, newest);
                return Some(vec![message(SETTINGS, 2, version)]);
            }
            if settings.message(47).is_some() {
                let fields = Message::new().uint(1, 0);
                let fields = if self.scenes_discard {
                    fields.message(12, Message::new().uint(1, 1))
                } else {
                    fields
                };
                return Some(vec![message(SETTINGS, 48, fields)]);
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
            10 => self.load((f.uint(1), f.uint(6))),
            12 => {
                let value = f
                    .float(5)
                    .map(|v| json!(v))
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
            34 => self.insert(&f.string(1)?, f.string(2), &f.string(3)?),
            35 => {
                let nodes = self.nodes(&f.string(1)?)?;
                let node = f.string(2)?;
                nodes.retain(|n| n["nodeId"] != *node);
                let mut replies = vec![message(PRESET, 36, Message::new().string(2, &node))];
                replies.extend(self.edited());
                Some(replies)
            }
            39 => self.replace(&f.string(1)?, &f.string(2)?, &f.string(3)?),
            76 => {
                self.working["audioGraph"]["presetLevel"] = json!(f.float(1)?);
                Some(self.edited())
            }
            101 => self.scene(f.uint(1)),
            103 => {
                let name = f.string(1)?;
                let groups = self.working["audioGraph"]["guitarNodes"].as_object()?;
                let shared: Map<_, _> = groups
                    .iter()
                    .map(|(group, nodes)| {
                        let nodes = nodes.as_array().into_iter().flatten();
                        let bypasses: Map<_, _> = nodes
                            .filter_map(|n| {
                                let bypass = &n["dspUnitParameters"]["bypass"];
                                let entry = json!({ "dspUnitParameters": { "bypass": bypass } });
                                Some((n["nodeId"].as_str()?.to_owned(), entry))
                            })
                            .collect();
                        (group.clone(), Value::Object(bypasses))
                    })
                    .collect();
                let scenes = self.working["scenes"].as_array_mut()?;
                let slot = scenes.len() as u64;
                scenes.push(json!({ "sceneName": name, "guitarNodes": shared }));
                let created = Message::new().uint(1, slot).string(2, &name);
                let mut replies = vec![message(PRESET, 104, created)];
                replies.extend(self.edited());
                Some(replies)
            }
            107 => {
                let (node, group) = (f.string(1)?, f.string(2)?);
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
            117 => {
                let file = inflate(f.bytes(1)?)?;
                let preset = serde_json::from_slice(&xor_preset(&file)).ok()?;
                *self.user.iter_mut().find(|p| p.is_none())? = Some(preset);
                Some(Vec::new())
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
        if self.scenes_discard && self.loaded.0 == 1 {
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
        settings["dspUnitParameters"][parameter] = value;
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
        Some(self.confirm(33, &node))
    }

    fn replace(&mut self, group: &str, node: &str, model: &str) -> Option<Vec<Vec<u8>>> {
        let nodes = self.nodes(group)?;
        let Some(at) = nodes.iter().position(|n| n["nodeId"] == *node) else {
            return Some(vec![message(PRESET, 53, Message::new().uint(1, 14))]);
        };
        nodes.remove(at);
        let node = fresh(nodes, model);
        nodes.insert(at, node.clone());
        Some(self.confirm(40, &node))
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

    /// The preset with the current scene laid over it.
    fn playing(&self) -> Vec<u8> {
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
        let block = deflate(playing.to_string().as_bytes());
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
        message(PRESET, 11, Message::new().uint(1, tab).uint(6, slot))
    }
}

fn name(preset: &Value) -> String {
    Preset::new(preset.clone()).name().to_owned()
}

/// A new node of `model`, under the first id of its kind that is free.
fn fresh(nodes: &[Value], model: &str) -> Value {
    let taken = |id: &str| nodes.iter().any(|n| n["nodeId"] == *id);
    let mut id = model.to_owned();
    let mut copy = 0;
    while taken(&id) {
        copy += 1;
        id = format!("{model}_{copy}");
    }
    let settings = Map::from_iter([
        ("bypass".to_owned(), json!(false)),
        ("bypassType".to_owned(), json!("Pre")),
        ("level".to_owned(), json!(0.5)),
    ]);
    json!({ "FenderId": model, "nodeId": id, "nodeType": "dspUnit", "dspUnitParameters": settings })
}
