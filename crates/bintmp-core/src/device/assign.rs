//! What the footswitches and expression pedals do in a preset.

use serde_json::{Value, json};

use super::Unit;
use crate::{
    Result, invalid,
    message::{self, BASE_SCENE},
    preset::{Block, Preset, same},
};

/// The most functions the unit runs from one footswitch or pedal.
const MOST: usize = 5;

/// The last color a function can have. The next one, 20, means "not set" and is for
/// presets. A unit with it on a function restarted when FS MODE was pressed.
const LAST_COLOR: u64 = 19;

/// One of the eight footswitches that can be assigned, on either of its two pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Switch {
    pub number: u32,
    pub page: u32,
}

impl Switch {
    pub fn all() -> impl Iterator<Item = Self> {
        (1..=2).flat_map(|page| (1..=8).map(move |number| Self { number, page }))
    }

    /// Its place in the preset. The unit has ten in two rows, and keeps the last of each
    /// row for itself.
    pub fn address(self) -> Result<u32> {
        let Self { number, page } = self;
        if !(1..=8).contains(&number) || !(1..=2).contains(&page) {
            return invalid("Footswitches go from 1 to 8, on page 1 or 2.");
        }
        Ok((page - 1) * 10 + number - 1 + u32::from(number > 4))
    }
}

#[derive(Debug, Clone)]
pub enum Function {
    /// A scene's slot, or [`BASE_SCENE`].
    Scene(u32),
    /// Turns blocks on and off together.
    Bypass(Vec<String>),
    Parameter {
        block: String,
        parameter: String,
        on: Value,
        off: Value,
    },
    /// One of the looper's own function numbers.
    Looper(u32),
    MidiControl {
        channel: u32,
        controller: u32,
        on: u32,
        off: u32,
    },
    /// Amp control jack 1 or 2.
    AmpControl(u32),
    /// The unit's own JSON.
    Raw(Value),
}

/// How the footswitch shows.
#[derive(Debug, Clone)]
pub struct Look {
    pub label: String,
    pub color: u32,
    pub color_off: u32,
    pub momentary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pedal {
    One,
    Two,
    /// Moved by MIDI only.
    MidiOne,
    MidiTwo,
    ToeSwitch,
}

impl Pedal {
    pub const ALL: [Self; 5] = [
        Self::One,
        Self::Two,
        Self::MidiOne,
        Self::MidiTwo,
        Self::ToeSwitch,
    ];

    pub(super) fn wire(self) -> u32 {
        self as u32
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::One => "expression_1",
            Self::Two => "expression_2",
            Self::MidiOne => "midi_expression_1",
            Self::MidiTwo => "midi_expression_2",
            Self::ToeSwitch => "toe_switch",
        }
    }

    /// Its name in the preset.
    pub fn key(self) -> &'static str {
        match self {
            Self::One => "exp1",
            Self::Two => "exp2",
            Self::MidiOne => "midiExp1",
            Self::MidiTwo => "midiExp2",
            Self::ToeSwitch => "toe",
        }
    }
}

/// What a pedal does to a setting.
#[derive(Debug, Clone)]
pub struct Range {
    pub parameter: String,
    pub heel: f64,
    pub toe: f64,
    /// 0 leaves the block alone, 1 turns it off at the heel and 2 at the toe.
    pub rest: u32,
}

impl Unit {
    /// Put a function on a footswitch, at `position` from 1. Without one, the footswitch
    /// has to be free.
    pub fn assign_footswitch(
        &mut self,
        switch: Switch,
        position: Option<u32>,
        function: &Function,
        look: &Look,
    ) -> Result<Preset> {
        let address = switch.address()?;
        let playing = self.playing()?;
        let taken = playing.footswitch(address).len();
        let index = match position {
            None if taken > 0 => {
                return invalid(format!(
                    "Footswitch {} on page {} has {} already. Give a position from 1 to replace one, or {} to add another.",
                    switch.number,
                    switch.page,
                    count(taken),
                    taken + 1
                ));
            }
            None => 0,
            Some(position) if (1..=(taken + 1).min(MOST)).contains(&(position as usize)) => {
                position - 1
            }
            Some(_) => {
                return invalid(format!(
                    "That footswitch has {}, and holds {MOST} at most. The position can be 1 to {}.",
                    count(taken),
                    (taken + 1).min(MOST)
                ));
            }
        };
        let function = footswitch_json(&playing, function, look)?;
        let sent = message::set_footswitch(address, index, &function);
        self.edit(&sent, |after| {
            let now = after.footswitch(address);
            now.len() == taken.max(index as usize + 1) && holds(now[index as usize], &function)
        })
    }

    /// Take one function off a footswitch, or all of them.
    pub fn clear_footswitch(&mut self, switch: Switch, position: Option<u32>) -> Result<Preset> {
        let address = switch.address()?;
        let mut playing = self.playing()?;
        let taken = playing.footswitch(address).len() as u32;
        for index in positions(taken, position)? {
            let left = playing.footswitch(address).len() - 1;
            let sent = message::clear_footswitch(address, index);
            playing = self.edit(&sent, |after| after.footswitch(address).len() == left)?;
        }
        Ok(playing)
    }

    /// Let a pedal move a setting, or the toe switch turn a block on and off.
    pub fn assign_expression(
        &mut self,
        pedal: Pedal,
        address: &str,
        range: Option<&Range>,
    ) -> Result<Preset> {
        let playing = self.playing()?;
        let block = playing.block(address)?;
        let function = match (pedal, range) {
            (Pedal::ToeSwitch, None) => {
                json!({ "func": "on-off", "groupId": block.group, "nodeId": block.node })
            }
            (Pedal::ToeSwitch, Some(_)) => {
                return invalid("The toe switch turns a block on and off, and moves no setting.");
            }
            (_, None) => {
                return invalid("Say which setting the pedal moves, and from what to what.");
            }
            (_, Some(range)) => {
                if !parameter(&block, &range.parameter)?.is_number() {
                    return invalid(format!("{} is not a number to move.", range.parameter));
                }
                json!({
                    "func": "param",
                    "groupId": block.group,
                    "nodeId": block.node,
                    "paramId": range.parameter,
                    "valueType": "float",
                    "heel": range.heel,
                    "toe": range.toe,
                    "taper": "t50",
                    "expAutoOn": range.rest,
                    "expAutoOff": true,
                    "liveMode": false,
                })
            }
        };
        let taken = playing.pedal(pedal.key()).len();
        if taken >= MOST {
            return invalid(format!(
                "That pedal does {MOST} things already, the most it can."
            ));
        }
        let sent = message::add_expression(pedal.wire(), &function);
        self.edit(&sent, |after| {
            let now = after.pedal(pedal.key());
            now.len() == taken + 1 && now.iter().any(|f| holds(f, &function))
        })
    }

    pub fn clear_expression(&mut self, pedal: Pedal, position: Option<u32>) -> Result<Preset> {
        let mut playing = self.playing()?;
        let taken = playing.pedal(pedal.key()).len() as u32;
        for index in positions(taken, position)? {
            let left = playing.pedal(pedal.key()).len() - 1;
            let sent = message::remove_expression(pedal.wire(), index);
            playing = self.edit(&sent, |after| after.pedal(pedal.key()).len() == left)?;
        }
        Ok(playing)
    }
}

fn count(functions: usize) -> String {
    match functions {
        1 => "1 function".into(),
        _ => format!("{functions} functions"),
    }
}

/// Which functions to clear, from the last, so that one going does not move the next.
fn positions(taken: u32, position: Option<u32>) -> Result<Vec<u32>> {
    match position {
        _ if taken == 0 => invalid("Nothing is assigned there."),
        None => Ok((0..taken).rev().collect()),
        Some(position) if (1..=taken).contains(&position) => Ok(vec![position - 1]),
        Some(_) => invalid(format!("That has {}.", count(taken as usize))),
    }
}

fn parameter<'a>(block: &'a Block, name: &str) -> Result<&'a Value> {
    match block.parameters.get(name) {
        Some(value) => Ok(value),
        None => invalid(format!("{}/{} has no {name}.", block.group, block.node)),
    }
}

/// A function as the preset stores it. The unit puts an empty one in the place of one it
/// cannot read, without saying so.
fn footswitch_json(preset: &Preset, function: &Function, look: &Look) -> Result<Value> {
    let mut active = false;
    let mut json = match function {
        Function::Scene(scene) => {
            if *scene != BASE_SCENE && *scene as usize >= preset.scenes().len() {
                return invalid("This preset has no such scene.");
            }
            json!({
                "func": "scene",
                "sceneSlot": scene,
                "spillover": true,
                "ampControl1": false,
                "ampControl2": false,
                "midiData": [],
            })
        }
        Function::Bypass(addresses) => {
            let blocks = addresses
                .iter()
                .map(|a| preset.block(a))
                .collect::<Result<Vec<_>>>()?;
            let Some(first) = blocks.first() else {
                return invalid("Say which blocks the footswitch turns on and off.");
            };
            active = first.parameters.get("bypass") == Some(&json!(false));
            let nodes: Vec<_> = blocks
                .iter()
                .map(|b| json!({ "groupId": b.group, "nodeId": b.node }))
                .collect();
            json!({ "func": "on-off", "nodes": nodes })
        }
        Function::Parameter {
            block,
            parameter: name,
            on,
            off,
        } => {
            let block = preset.block(block)?;
            let now = parameter(&block, name)?;
            let whole = |value: &Value| value.as_f64().filter(|v| v.fract() == 0.0);
            let kind = match now {
                Value::Bool(_) if on.is_boolean() && off.is_boolean() => 3,
                Value::Number(_) if now.is_f64() && on.is_number() && off.is_number() => 2,
                Value::Number(_) if whole(on).is_some() && whole(off).is_some() => 1,
                Value::String(_) if on.is_string() && off.is_string() => 4,
                _ => {
                    return invalid(format!(
                        "{name} is {now} now, and {on} and {off} are another kind of value."
                    ));
                }
            };
            active = same(now, on);
            let stored = |value: &Value| match whole(value) {
                Some(value) if kind == 1 => json!(value as i64),
                _ => value.clone(),
            };
            json!({
                "func": "param",
                "groupId": block.group,
                "nodeId": block.node,
                "parameterId": name,
                "valueType": kind,
                "valueA": stored(on),
                "valueB": stored(off),
            })
        }
        Function::Looper(kind) => json!({ "func": "looper", "looperType": kind }),
        Function::MidiControl {
            channel,
            controller,
            on,
            off,
        } => json!({
            "func": "midi",
            "channel": channel,
            "cc": controller,
            "valueA": on,
            "valueB": off,
        }),
        Function::AmpControl(jack @ 1..=2) => json!({ "func": format!("ampcontrol{jack}") }),
        Function::AmpControl(_) => return invalid("There are amp controls 1 and 2."),
        Function::Raw(function) => {
            if !function["func"].is_string() {
                return invalid("A footswitch function is an object with a \"func\".");
            }
            function.clone()
        }
    };
    let look = json!({
        "customLabel": look.label,
        "colorA": look.color,
        "colorB": look.color_off,
        "switchType": u32::from(look.momentary),
        "linkGroup": 0,
        "isActive": active,
    });
    for (key, value) in look.as_object().into_iter().flatten() {
        if json.get(key).is_none() {
            json[key] = value.clone();
        }
    }
    for key in ["colorA", "colorB"] {
        if json[key].as_u64().is_none_or(|color| color > LAST_COLOR) {
            return invalid(format!("{key} has to be a color from 0 to {LAST_COLOR}."));
        }
    }
    Ok(json)
}

/// Whether a function is the one that was sent. The unit decides itself which are active.
fn holds(now: &Value, sent: &Value) -> bool {
    let sent = sent.as_object().into_iter().flatten();
    sent.filter(|(key, _)| *key != "isActive")
        .all(|(key, value)| same(&now[key], value))
}
