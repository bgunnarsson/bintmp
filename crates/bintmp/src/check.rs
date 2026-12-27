//! What is wrong with a preset, or likely to be, as far as its settings tell.

use bintmp_core::{
    catalog,
    device::Switch,
    message::BASE_SCENE,
    preset::{Block, Preset, same},
};
use serde_json::{Value, json};

use crate::server::{address, without_block};

/// From here up, a gate closed on ringing chords in the presets it was tried in. At -60 it
/// did not.
const GATE: f64 = -50.0;

/// What the noise gates call their threshold, in dB.
const THRESHOLDS: [(&str, &str); 2] = [
    ("ACD_ChromeGate", "threshold"),
    ("ACD_NoiseGate", "thresholddb"),
];

#[derive(Clone, Copy)]
enum Weight {
    /// It does not do what it should.
    Problem,
    /// Fine if it is meant.
    Look,
}

/// Everything found, the problems first.
pub fn check(preset: &Preset) -> Vec<Value> {
    let mut found = Vec::new();
    switches(preset, &mut found);
    let names = preset.scenes();
    let scenes = [BASE_SCENE].into_iter().chain(0..names.len() as u32);
    let mut sounds: Vec<(Weight, String, Vec<&str>)> = Vec::new();
    for scene in scenes {
        let name = names.get(scene as usize).unwrap_or(&"base");
        for (weight, what) in sound(preset, &preset.blocks_in(scene)) {
            // The same thing in every scene is one finding.
            match sounds.iter_mut().find(|(_, other, _)| *other == what) {
                Some((_, _, scenes)) => scenes.push(name),
                None => sounds.push((weight, what, vec![name])),
            }
        }
    }
    found.extend(
        sounds
            .into_iter()
            .map(|(weight, what, scenes)| (weight, json!({ "what": what, "scenes": scenes }))),
    );
    let load = catalog::load(&preset.blocks());
    if load.round() > catalog::budget() {
        let what = format!(
            "It uses {load:.1} of the unit's {} units of processing, which can crash the audio.",
            catalog::budget()
        );
        found.push((Weight::Problem, json!({ "what": what })));
    }
    found.sort_by_key(|(weight, _)| matches!(weight, Weight::Look));
    found
        .into_iter()
        .map(|(weight, mut finding)| {
            finding["kind"] = json!(match weight {
                Weight::Problem => "problem",
                Weight::Look => "worth a look",
            });
            finding
        })
        .collect()
}

fn switches(preset: &Preset, found: &mut Vec<(Weight, Value)>) {
    for mut lost in without_block(preset) {
        lost["what"] = json!("It is assigned to a block that is not in the preset.");
        found.push((Weight::Problem, lost));
    }
    let names = preset.scenes();
    let mut reached = vec![false; names.len()];
    for switch in Switch::all() {
        let Ok(at) = switch.address() else {
            continue;
        };
        for function in preset.footswitch(at) {
            if function["func"] != "scene" {
                continue;
            }
            let Some(scene) = function["sceneSlot"].as_u64() else {
                continue;
            };
            let (weight, what) = if scene == u64::from(BASE_SCENE) {
                (
                    Weight::Look,
                    "It loads the base scene, which is also what plays when the preset loads.",
                )
            } else if let Some(reached) = reached.get_mut(scene as usize) {
                *reached = true;
                continue;
            } else {
                (
                    Weight::Problem,
                    "It loads a scene that is not in the preset, which can crash the unit.",
                )
            };
            let finding = json!({ "what": what, "footswitch": switch.number, "page": switch.page });
            found.push((weight, finding));
        }
    }
    let unreached: Vec<_> = names
        .iter()
        .zip(&reached)
        .filter(|(_, reached)| !**reached)
        .map(|(name, _)| name)
        .collect();
    if !unreached.is_empty() {
        let what = "No footswitch loads these scenes.";
        found.push((Weight::Look, json!({ "what": what, "scenes": unreached })));
    }
    let base = preset.blocks();
    for (scene, name) in (0..).zip(&names) {
        if alike(&base, &preset.blocks_in(scene)) {
            let what = "This scene sounds the same as the base scene.";
            found.push((Weight::Look, json!({ "what": what, "scenes": [name] })));
        }
    }
}

/// What can be heard in one scene.
fn sound(preset: &Preset, blocks: &[Block]) -> Vec<(Weight, String)> {
    let mut found = Vec::new();
    let on: Vec<&Block> = blocks
        .iter()
        .filter(|b| b.parameters.get("bypass") != Some(&json!(true)))
        .collect();
    for block in &on {
        let gate = THRESHOLDS.iter().find(|(model, _)| *model == block.model);
        let threshold = gate.and_then(|(_, name)| block.parameters.get(*name)?.as_f64());
        if let Some(threshold) = threshold.filter(|t| *t >= GATE) {
            found.push((
                Weight::Look,
                format!(
                    "{} opens at {threshold:.0} dB, which can cut off ringing chords and soft notes.",
                    address(block)
                ),
            ));
        }
    }

    let category =
        |block: &Block| catalog::model(&block.model).map_or("", |model| model.category.as_str());
    let brings_cabinet = |b: &Block| matches!(category(b), "Combo Amps" | "Half Stacks");
    let cabinet = |b: &Block| category(b) == "Cabinets";
    // Within one path, one block feeds the next.
    let mut miked: Option<&Block> = None;
    let mut path = "";
    for block in &on {
        if block.group != path {
            path = &block.group;
            miked = None;
        }
        if cabinet(block) || brings_cabinet(block) {
            if let Some(first) = miked.filter(|_| cabinet(block)) {
                found.push((
                    Weight::Problem,
                    format!(
                        "{} plays into {}, so the sound goes through two cabinets.",
                        address(first),
                        address(block)
                    ),
                ));
            }
            miked = Some(block);
        }
    }

    // In other routings the cabinet can be in a path that comes later.
    if preset.template() == Some("gtrSeries") {
        let head = on.iter().rposition(|b| category(b) == "Amp Heads");
        if let Some(head) = head
            && !on[head..].iter().any(|b| cabinet(b))
        {
            found.push((
                Weight::Look,
                format!(
                    "{} is an amp head with no cabinet after it. That is right only into a real one.",
                    address(on[head])
                ),
            ));
        }
    }
    found
}

fn alike(a: &[Block], b: &[Block]) -> bool {
    a.iter().zip(b).all(|(a, b)| {
        let mut settings = a.parameters.iter();
        let off = |block: &Block| block.parameters.get("bypass") == Some(&json!(true));
        off(a) && off(b)
            || settings.all(|(name, value)| {
                name.starts_with("display")
                    || b.parameters.get(name).is_some_and(|b| same(value, b))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(change: impl FnOnce(&mut Value)) -> Preset {
        let presets = include_str!("../../bintmp-core/data/simulated-presets.json");
        let mut presets: Vec<Value> = serde_json::from_str(presets).unwrap();
        change(&mut presets[0]);
        Preset::new(presets.swap_remove(0))
    }

    fn said(preset: &Preset, what: &str) -> Vec<Value> {
        let found = check(preset).into_iter();
        found
            .filter(|f| f["what"].as_str().unwrap().contains(what))
            .collect()
    }

    fn node(model: &str, parameters: Value) -> Value {
        json!({ "FenderId": model, "nodeId": model, "dspUnitParameters": parameters })
    }

    #[test]
    fn a_high_gate_is_found_in_the_scenes_it_plays_in() {
        let gated = preset(|p| {
            let gate = json!({ "bypass": false, "threshold": -41.0 });
            p["audioGraph"]["guitarNodes"]["G1"][0] = node("ACD_ChromeGate", gate);
            let own = json!({ "dspUnitParameters": { "bypass": false, "threshold": -60.0 } });
            p["scenes"][0]["guitarNodes"]["G1"]["ACD_ChromeGate"] = own;
        });
        let found = said(&gated, "ringing chords");
        assert_eq!(found.len(), 1);
        let scenes = found[0]["scenes"].as_array().unwrap();
        assert!(scenes.contains(&json!("base")) && !scenes.contains(&json!("Rhythm")));
    }

    #[test]
    fn a_combo_into_a_cabinet_is_a_problem_and_a_head_into_one_is_not() {
        let rig = |amp: &str| {
            let amp = node(amp, json!({ "bypass": false }));
            let cabinet = node("ACD_Mar1960tvGB", json!({ "bypass": false }));
            preset(|p| p["audioGraph"]["guitarNodes"]["G1"] = json!([amp, cabinet]))
        };
        let doubled = said(&rig("ACD_JC120CabIR"), "two cabinets");
        assert_eq!(doubled[0]["kind"], "problem");
        assert!(said(&rig("ACD_JC120"), "two cabinets").is_empty());
        assert!(said(&rig("ACD_JC120"), "no cabinet").is_empty());
        let head = preset(|p| {
            let head = node("ACD_JC120", json!({ "bypass": false }));
            p["audioGraph"]["guitarNodes"]["G1"] = json!([head]);
            p["audioGraph"]["template"] = json!("gtrSeries");
        });
        assert_eq!(said(&head, "no cabinet").len(), 1);
    }

    #[test]
    fn footswitches_that_lead_nowhere_are_found() {
        let lost = preset(|p| {
            p["ftsw"][0] = json!([{ "func": "scene", "sceneSlot": 7 }]);
            p["ftsw"][1] = json!([{ "func": "scene", "sceneSlot": 8 }]);
            let gone = json!([{ "groupId": "G1", "nodeId": "ACD_Gone" }]);
            p["ftsw"][2] = json!([{ "func": "on-off", "nodes": gone }]);
        });
        assert_eq!(said(&lost, "crash the unit")[0]["footswitch"], 1);
        assert_eq!(said(&lost, "loads the base scene")[0]["footswitch"], 2);
        assert_eq!(said(&lost, "not in the preset.")[0]["footswitch"], 3);
        assert_eq!(check(&lost)[0]["kind"], "problem");
    }

    #[test]
    fn a_scene_like_the_base_scene_is_found() {
        let same = preset(|p| p["scenes"] = json!([{ "sceneName": "Same" }]));
        let found = said(&same, "sounds the same");
        assert_eq!(found[0]["scenes"], json!(["Same"]));
    }
}
