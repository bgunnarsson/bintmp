//! The blocks the unit has, and how many of them a preset can hold.

use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

use serde::{Deserialize, Serialize};

use crate::{Result, invalid, preset::Block};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// The gear it is modelled on.
    pub models: Option<String>,
    pub category: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    #[serde(skip_serializing)]
    pub available: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Limits {
    firmware: Vec<String>,
    budget: f64,
    unknown_cost: f64,
    cost: HashMap<String, f64>,
    convolution: HashSet<String>,
    cabinet: HashSet<String>,
    cabinet_exempt: HashSet<String>,
    looper: String,
    fx_loops: HashSet<String>,
    fx_loop_stereo: String,
    fx_loop_mono: HashSet<String>,
    cab_carry_over: HashSet<String>,
}

const CABINETS: usize = 2;
const LOOPERS: usize = 2;

/// The cabinet block that takes over the cabinet it replaces, as both of its cabinets.
const CABINET_BLOCK: &str = "ACD_CabSimTMS";

static MODELS: LazyLock<Vec<Model>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/models.json")).expect("models.json is valid")
});

static LIMITS: LazyLock<Limits> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/limits.json")).expect("limits.json is valid")
});

pub fn models() -> impl Iterator<Item = &'static Model> {
    MODELS.iter().filter(|m| m.available)
}

pub fn model(id: &str) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.id == id)
}

/// The firmware versions the catalog and the limits are right for, oldest first.
pub fn firmware() -> &'static [String] {
    &LIMITS.firmware
}

pub fn cost(model: &str) -> f64 {
    LIMITS
        .cost
        .get(model)
        .copied()
        .unwrap_or(LIMITS.unknown_cost)
}

pub fn budget() -> f64 {
    LIMITS.budget
}

pub fn load(blocks: &[Block]) -> f64 {
    blocks.iter().map(|b| cost(&b.model)).sum()
}

/// Whether `candidate` fits, in place of `replaced` when there is one.
///
/// The unit does not check an insert itself. One that is over budget takes its audio
/// server down, so nothing may be sent that has not passed here.
pub fn check(blocks: &[Block], candidate: &str, replaced: Option<&Block>) -> Result<()> {
    let limits = &*LIMITS;
    let known = model(candidate).is_some_and(|m| m.available);
    if !known {
        return invalid(format!(
            "There is no block with the id {candidate}. Look it up with list_models."
        ));
    }
    let rest: Vec<&Block> = blocks
        .iter()
        .filter(|b| replaced.is_none_or(|r| (&r.group, &r.node) != (&b.group, &b.node)))
        .collect();

    let total = rest.iter().map(|b| cost(&b.model)).sum::<f64>() + cost(candidate);
    if total.round() > limits.budget {
        return invalid(format!(
            "{candidate} does not fit: the preset would use {total:.1} of the unit's {} units of processing. Remove or replace a heavier block first.",
            limits.budget
        ));
    }

    let has = |model: &String| rest.iter().any(|b| b.model == *model);
    if limits.fx_loops.contains(candidate) {
        let clash = has(&candidate.to_string())
            || (candidate == limits.fx_loop_stereo && limits.fx_loop_mono.iter().any(has))
            || (limits.fx_loop_mono.contains(candidate) && has(&limits.fx_loop_stereo));
        if clash {
            return invalid("That FX loop is already in use in this preset.");
        }
    }

    if limits.convolution.contains(candidate)
        && rest.iter().any(|b| limits.convolution.contains(&b.model))
    {
        return invalid("A preset holds one convolution reverb, and this one already has it.");
    }

    if limits.cabinet.contains(candidate) && !limits.cabinet_exempt.contains(candidate) {
        let carries_over = candidate == CABINET_BLOCK
            && replaced.is_some_and(|r| limits.cab_carry_over.contains(&r.model));
        let weight = |double: bool| if double { 2 } else { 1 };
        let used: usize = rest
            .iter()
            .filter(|b| limits.cabinet.contains(&b.model))
            .map(|b| weight(b.parameters.get("cabsim2enabled") == Some(&true.into())))
            .sum();
        if used + weight(carries_over) > CABINETS {
            return invalid(
                "A preset holds two cabinets, counting the ones inside combos and half stacks, and this one would go over.",
            );
        }
    }

    if candidate == limits.looper
        && rest.iter().filter(|b| b.model == limits.looper).count() >= LOOPERS
    {
        return invalid("A preset holds two loopers, and this one already has them.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blocks(models: &[&str]) -> Vec<Block> {
        models
            .iter()
            .enumerate()
            .map(|(i, model)| Block {
                group: "G1".into(),
                node: format!("{model}_{i}"),
                model: model.to_string(),
                parameters: Default::default(),
            })
            .collect()
    }

    #[test]
    fn a_combo_is_the_model_with_its_cabinet() {
        let bassman = models()
            .find(|m| m.id.starts_with("ACD_TM59Bassman"))
            .unwrap();
        assert_eq!(bassman.id, "ACD_TM59BassmanCabIR");
        assert!(LIMITS.cabinet.contains(&bassman.id));
    }

    #[test]
    fn the_budget_holds_to_the_rounded_total() {
        let heavy = models()
            .find(|m| cost(&m.id) >= 15.0 && !LIMITS.cabinet.contains(&m.id))
            .unwrap();
        let each = cost(&heavy.id);
        let fits = ((76.49 / each) as usize) - 1;
        let chain = blocks(&vec![heavy.id.as_str(); fits]);
        assert!(check(&chain, &heavy.id, None).is_ok());
        let full = blocks(&vec![heavy.id.as_str(); fits + 1]);
        assert!(check(&full, &heavy.id, None).is_err());
        assert!(check(&full, &heavy.id, Some(&full[0])).is_ok());
    }

    #[test]
    fn a_third_cabinet_is_refused_and_a_swap_is_not() {
        let chain = blocks(&["ACD_CabSimTMS", "ACD_CabSimTMS"]);
        assert!(check(&chain, "ACD_TM59BassmanCabIR", None).is_err());
        assert!(check(&chain, "ACD_TM59BassmanCabIR", Some(&chain[0])).is_ok());
    }

    #[test]
    fn an_unknown_model_is_refused() {
        assert!(check(&[], "ACD_Nonsense", None).is_err());
    }
}
