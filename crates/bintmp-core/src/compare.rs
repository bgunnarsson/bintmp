//! What differs between two presets.

use serde_json::{Map, Value, json};

use crate::{
    device::{Pedal, Switch},
    message::BASE_SCENE,
    preset::{Block, Preset, same},
};

/// What a preset holds beside its blocks, scenes, footswitches and pedals, by the names
/// the unit stores.
const REST: [&str; 7] = [
    "ampControl",
    "fxLoop",
    "inputImpedanceMode",
    "onLoadMidiMsgs",
    "outputMixerSettings",
    "presetFootswitchColorActive",
    "presetFootswitchColorInactive",
];

/// What is not the same in both, with the value in the first one and in the second.
/// Nothing when they are alike. Both have to be stored, or play their base scene.
pub fn compare(first: &Preset, second: &Preset) -> Map<String, Value> {
    let mut found = Map::new();
    let mut differ = |what: &str, a: Value, b: Value| {
        if !same(&a, &b) {
            found.insert(what.into(), json!({ "first": a, "second": b }));
        }
    };
    differ("name", json!(first.name()), json!(second.name()));
    differ("level", json!(first.level()), json!(second.level()));
    differ("bpm", json!(first.bpm()), json!(second.bpm()));
    differ("routing", json!(first.template()), json!(second.template()));
    differ("scenes", json!(first.scenes()), json!(second.scenes()));
    for key in REST {
        differ(key, first.json()[key].clone(), second.json()[key].clone());
    }
    for switch in Switch::all() {
        let Ok(at) = switch.address() else {
            continue;
        };
        let does = |preset: &Preset| functions(&preset.footswitch(at));
        let name = format!("footswitch_{}_page_{}", switch.number, switch.page);
        differ(&name, does(first), does(second));
    }
    for pedal in Pedal::ALL {
        let moves = |preset: &Preset| functions(&preset.pedal(pedal.key()));
        differ(pedal.name(), moves(first), moves(second));
    }

    let only = |one: &Preset, other: &Preset| -> Vec<String> {
        let others = other.roster();
        let gone = one.roster().into_iter().filter(|b| !others.contains(b));
        gone.map(|(group, node, _)| format!("{group}/{node}"))
            .collect()
    };
    for (key, blocks) in [
        ("blocks_only_in_first", only(first, second)),
        ("blocks_only_in_second", only(second, first)),
    ] {
        if !blocks.is_empty() {
            found.insert(key.into(), json!(blocks));
        }
    }
    if found.keys().all(|key| !key.starts_with("blocks_only")) && first.roster() != second.roster()
    {
        let order = |preset: &Preset| -> Vec<String> {
            let blocks = preset.blocks().into_iter();
            blocks.map(|b| format!("{}/{}", b.group, b.node)).collect()
        };
        let orders = json!({ "first": order(first), "second": order(second) });
        found.insert("block_order".into(), orders);
    }

    let base = settings(&first.blocks(), &second.blocks());
    let mut scenes = Map::new();
    let there = second.scenes();
    for (at, name) in (0..).zip(first.scenes()) {
        // A scene keeps its name when it moves, and more often than its place.
        let Some(to) = there.iter().position(|other| *other == name) else {
            continue;
        };
        let mut own = settings(&first.blocks_in(at), &second.blocks_in(to as u32));
        // What differs in the base scene and carries over is told once.
        own.retain(|setting| !base.contains(setting));
        if !own.is_empty() {
            scenes.insert(name.to_owned(), json!(own));
        }
    }
    if !base.is_empty() {
        found.insert("settings".into(), json!(base));
    }
    if !scenes.is_empty() {
        found.insert("settings_in_scenes".into(), json!(scenes));
    }
    found
}

/// Whether two presets sound the same in a scene of the same number.
pub(crate) fn alike_in(scene: u32, a: &Preset, b: &Preset) -> bool {
    let blocks = |preset: &Preset| match scene {
        BASE_SCENE => preset.blocks(),
        scene => preset.blocks_in(scene),
    };
    settings(&blocks(a), &blocks(b)).is_empty()
}

/// A meter, which moves on its own.
pub fn is_reading(parameter: &str) -> bool {
    parameter.starts_with("display")
}

/// What footswitches or pedals do, without whether they are on, which is not kept.
pub(crate) fn functions(functions: &[&Value]) -> Value {
    let kept = functions.iter().map(|function| {
        let mut function = (*function).clone();
        if let Some(function) = function.as_object_mut() {
            function.remove("isActive");
        }
        function
    });
    kept.collect()
}

fn settings(first: &[Block], second: &[Block]) -> Vec<Value> {
    let mut found = Vec::new();
    for a in first {
        let there = |b: &&Block| (&b.group, &b.node, &b.model) == (&a.group, &a.node, &a.model);
        let Some(b) = second.iter().find(there) else {
            continue;
        };
        for (parameter, value) in &a.parameters {
            let other = b.parameters.get(parameter).unwrap_or(&Value::Null);
            if !is_reading(parameter) && !same(value, other) {
                found.push(json!({
                    "block": format!("{}/{}", a.group, a.node),
                    "parameter": parameter,
                    "first": value,
                    "second": other,
                }));
            }
        }
    }
    found
}
