//! Every operation against the simulated unit.

use std::{fs, path::PathBuf, time::Duration};

use bintmp_core::{
    Device, Error,
    device::Unit,
    message::{BASE_SCENE, Bank},
    preset::Preset,
    session::Location,
    sim::Simulator,
};
use serde_json::json;

struct Rig {
    simulator: Simulator,
    device: Device,
    folder: PathBuf,
}

impl Rig {
    fn new(test: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("bintmp-{}-{test}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let simulator = Simulator::default();
        let unit = simulator.clone();
        Self {
            simulator,
            device: Device::new(move || unit.connect(), folder.join("backups")),
            folder,
        }
    }

    fn run<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut Unit) -> Result<T, Error> + Send + 'static,
    ) -> Result<T, Error> {
        let result = self.device.run(operation);
        assert!(!self.simulator.crashed(), "the unit was crashed");
        result
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn user(slot: u32) -> Location {
    Location {
        bank: Bank::User,
        slot,
    }
}

fn set(
    block: &str,
    parameter: &str,
    value: serde_json::Value,
) -> Vec<(String, String, serde_json::Value)> {
    vec![(block.into(), parameter.into(), value)]
}

#[test]
fn it_connects_and_lists() {
    let rig = Rig::new("lists");
    let (firmware, loaded) = rig
        .run(|u| {
            let state = u.state()?;
            Ok((state.firmware.clone(), state.loaded))
        })
        .unwrap();
    assert_eq!(firmware.as_deref(), Some("1.8.87"));
    assert_eq!(loaded, Some(user(1)));
    let names = rig.run(|u| u.list(Bank::User)).unwrap();
    assert_eq!(
        names[..4],
        ["E2E Rig", "E2E Pedalboard", "E2E Parallel", "--"]
    );
}

#[test]
fn the_connection_outlives_a_quiet_spell_and_a_release() {
    let rig = Rig::new("quiet");
    rig.run(|u| u.playing()).unwrap();
    std::thread::sleep(Duration::from_millis(1200));
    rig.run(|u| u.playing()).unwrap();
    rig.run(|u| {
        u.release();
        u.playing()
    })
    .unwrap();
}

#[test]
fn a_setting_changes_and_a_wrong_one_is_not_sent() {
    let rig = Rig::new("set");
    let changes = rig
        .run(|u| {
            let mut wanted = set("ACD_TubeScreamer", "overdrive", json!(0.7));
            wanted.extend(set("G1/ACD_CryBabyQ535", "freqrange", json!("Low")));
            wanted.extend(set("ACD_JC120", "bypass", json!(true)));
            u.set(wanted)
        })
        .unwrap();
    assert_eq!(changes.len(), 3);
    assert_eq!(changes[0].before, json!(0.0));

    for wrong in [
        set("ACD_TubeScreamer", "nonsense", json!(1)),
        set("ACD_TubeScreamer", "overdrive", json!("loud")),
        set("ACD_Missing", "level", json!(1)),
    ] {
        let mut wanted = set("ACD_TubeScreamer", "level", json!(0.1));
        wanted.extend(wrong);
        assert!(matches!(rig.run(|u| u.set(wanted)), Err(Error::Invalid(_))));
    }
    let level = rig
        .run(|u| u.playing()?.block("ACD_TubeScreamer"))
        .unwrap()
        .parameters["level"]
        .clone();
    assert_eq!(level, json!(0.65));
}

#[test]
fn a_load_keeps_unsaved_edits_unless_told_to_discard_them() {
    let rig = Rig::new("load");
    rig.run(|u| u.set_level(0.9)).unwrap();
    assert!(matches!(
        rig.run(|u| u.load(user(2), false)),
        Err(Error::Invalid(_))
    ));
    let playing = rig.run(|u| u.load(user(1), true)).unwrap();
    assert_eq!(playing.level(), Some(0.32));
    let playing = rig.run(|u| u.load(user(2), false)).unwrap();
    assert_eq!(playing.name(), "E2E Pedalboard");
    assert!(rig.run(|u| u.load(user(4), false)).is_err());
    assert!(rig.run(|u| u.load(user(0), false)).is_err());
}

#[test]
fn blocks_go_in_change_and_come_out() {
    let rig = Rig::new("blocks");
    let nodes = |p: Preset| p.blocks().into_iter().map(|b| b.node).collect::<Vec<_>>();

    let after = rig
        .run(|u| u.insert("G1", Some("cab1"), "ACD_Boost"))
        .unwrap();
    let at = nodes(after).iter().position(|n| n == "cab1").unwrap();
    let after = nodes(rig.run(|u| u.playing()).unwrap());
    assert_eq!(after[at - 1], "ACD_Boost_1");

    let after = rig
        .run(|u| u.replace("ACD_Boost_1", "ACD_KlonCentaur"))
        .unwrap();
    assert_eq!(nodes(after)[at - 1], "ACD_KlonCentaur");
    let after = rig.run(|u| u.remove("ACD_KlonCentaur")).unwrap();
    assert!(!nodes(after).contains(&"ACD_KlonCentaur".to_string()));

    let after = rig
        .run(|u| u.insert("G1", None, "ACD_KlonCentaur"))
        .unwrap();
    assert_eq!(nodes(after).last().unwrap(), "ACD_KlonCentaur");
}

#[test]
fn an_insert_that_would_crash_the_unit_is_never_sent() {
    let rig = Rig::new("crash");
    // A model's id is not the id of the block that holds it.
    let by_model = rig.run(|u| u.insert("G1", Some("ACD_CabSimTMS"), "ACD_Boost"));
    assert!(matches!(by_model, Err(Error::Invalid(_))));
    assert!(rig.run(|u| u.insert("G1", None, "ACD_Nonsense")).is_err());
    assert!(rig.run(|u| u.insert("G9", None, "ACD_Boost")).is_err());
    let refused = (0..40).find_map(|_| rig.run(|u| u.insert("G1", None, "ACD_KlonCentaur")).err());
    assert!(matches!(refused, Some(Error::Invalid(m)) if m.contains("does not fit")));
}

#[test]
fn a_save_proves_itself_and_keeps_what_was_there() {
    let rig = Rig::new("save");
    rig.run(|u| u.insert("G1", None, "ACD_KlonCentaur"))
        .unwrap();
    rig.run(|u| u.set_level(0.4)).unwrap();
    rig.run(|u| u.rename("Lead")).unwrap();

    assert!(rig.run(|u| u.save(2, None)).is_err());
    assert!(rig.run(|u| u.save(2, Some("E2E Rig"))).is_err());
    assert_eq!(rig.simulator.stored(2).unwrap().name(), "E2E Pedalboard");

    let saved = rig.run(|u| u.save(2, Some("E2E Pedalboard"))).unwrap();
    let stored = rig.simulator.stored(2).unwrap();
    assert_eq!(stored.name(), "Lead");
    assert_eq!(stored.blocks().last().unwrap().model, "ACD_KlonCentaur");

    let backup = Preset::from_file(&fs::read(saved.backup.unwrap()).unwrap()).unwrap();
    assert_eq!(backup.name(), "E2E Pedalboard");

    let saved = rig.run(|u| u.save(4, None)).unwrap();
    assert!(saved.backup.is_none());
    assert_eq!(rig.simulator.stored(4).unwrap().name(), "Lead");
}

#[test]
fn a_cleared_preset_comes_back_from_its_backup() {
    let rig = Rig::new("clear");
    assert!(rig.run(|u| u.clear(1, "E2E Rig")).is_err(), "it is loaded");
    let original = rig.simulator.stored(3).unwrap();
    let cleared = rig.run(|u| u.clear(3, "E2E Parallel")).unwrap();
    assert!(rig.simulator.stored(3).is_none());

    let backup = Preset::from_file(&fs::read(cleared.backup.unwrap()).unwrap()).unwrap();
    assert_eq!(rig.run(move |u| u.import(&backup)).unwrap(), 3);
    assert_eq!(rig.simulator.stored(3).unwrap(), original);
}

#[test]
fn an_export_never_overwrites_a_file() {
    let rig = Rig::new("export");
    let path = rig.folder.join("rig.preset");
    let to = path.clone();
    rig.run(move |u| u.export(1, &to)).unwrap();
    assert_eq!(
        Preset::from_file(&fs::read(&path).unwrap()).unwrap(),
        rig.simulator.stored(1).unwrap()
    );
    assert!(rig.run(move |u| u.export(1, &path)).is_err());
}

#[test]
fn a_scene_takes_only_edits_that_stay_in_it() {
    let rig = Rig::new("scenes");
    let base = rig.run(|u| u.playing()).unwrap();
    assert!(!base.scenes().is_empty());
    assert!(rig.run(|u| u.load_scene(7, false)).is_err());

    let scene = rig.run(|u| u.load_scene(0, false)).unwrap();
    assert_eq!(scene.scene(), 0);
    let on_base = rig.run(|u| u.insert("G1", None, "ACD_Boost"));
    assert!(matches!(on_base, Err(Error::Invalid(m)) if m.contains("base scene")));

    // The scene has no entry for the cabinet, so a change would reach every scene.
    let cabinet = scene.block("cab1").unwrap();
    if scene.scene_entry(&cabinet).is_none() {
        assert!(
            rig.run(|u| u.set(set("cab1", "level", json!(0.9))))
                .is_err()
        );
    }
    rig.run(|u| u.edit_in_scene("cab1")).unwrap();
    rig.run(|u| u.set(set("cab1", "level", json!(0.9))))
        .unwrap();
    let base = rig.run(|u| u.load_scene(BASE_SCENE, false)).unwrap();
    assert_eq!(base.block("cab1").unwrap().parameters["level"], json!(0.5));
    let scene = rig.run(|u| u.load_scene(0, false)).unwrap();
    let level = scene.block("cab1").unwrap().parameters["level"].as_f64();
    assert!((level.unwrap() - 0.9).abs() < 1e-4);
}

#[test]
fn a_created_scene_takes_its_own_settings_and_is_saved() {
    let rig = Rig::new("create-scene");
    rig.run(|u| u.load(user(2), false)).unwrap();
    assert!(rig.run(|u| u.create_scene("base")).is_err());
    rig.run(|u| u.create_scene("Rhythm")).unwrap();
    let after = rig.run(|u| u.create_scene("Lead")).unwrap();
    assert_eq!(after.scenes(), ["Rhythm", "Lead"]);

    rig.run(|u| u.load_scene(1, false)).unwrap();
    rig.run(|u| u.edit_in_scene("ACD_KingOfTone")).unwrap();
    rig.run(|u| u.set(set("ACD_KingOfTone", "bypass", json!(false))))
        .unwrap();
    let rhythm = rig.run(|u| u.load_scene(0, false)).unwrap();
    let pedal = rhythm.block("ACD_KingOfTone").unwrap();
    assert_eq!(pedal.parameters["bypass"], json!(true));

    rig.run(|u| u.load_scene(BASE_SCENE, false)).unwrap();
    rig.run(|u| u.save(2, Some("E2E Pedalboard"))).unwrap();
    let stored = rig.simulator.stored(2).unwrap();
    assert_eq!(stored.scenes(), ["Rhythm", "Lead"]);
}

#[test]
fn a_preset_takes_eight_scenes_and_no_more() {
    let rig = Rig::new("eight-scenes");
    rig.run(|u| u.load(user(2), false)).unwrap();
    for n in 1..=8 {
        rig.run(move |u| u.create_scene(&format!("Scene {n}")))
            .unwrap();
    }
    assert!(rig.run(|u| u.create_scene("Scene 9")).is_err());
}

#[test]
fn turning_on_scene_editing_keeps_what_the_scene_had() {
    let rig = Rig::new("overlay");
    let mut preset = rig.simulator.stored(2).unwrap().json().clone();
    preset["scenes"] = json!([{
        "sceneName": "Solo",
        "guitarNodes": { "G1": { "ACD_KingOfTone": { "dspUnitParameters": { "bypass": false } } } },
    }]);
    rig.simulator.store(2, preset);
    rig.run(|u| u.load(user(2), false)).unwrap();
    rig.run(|u| u.load_scene(0, false)).unwrap();
    let after = rig.run(|u| u.edit_in_scene("ACD_KingOfTone")).unwrap();
    let block = after.block("ACD_KingOfTone").unwrap();
    assert_eq!(block.parameters["bypass"], json!(false));
    assert!(after.scene_entry(&block).unwrap().len() > 1);
}

#[test]
fn a_scene_change_that_would_lose_edits_is_refused() {
    let rig = Rig::new("discard");
    rig.simulator.discard_edits_on_scene_change();
    rig.run(|u| u.set(set("ACD_TubeScreamer", "level", json!(0.2))))
        .unwrap();
    assert!(rig.run(|u| u.load_scene(0, false)).is_err());
    rig.run(|u| u.load_scene(0, true)).unwrap();
}

#[test]
fn a_preset_the_unit_rejects_is_not_saved_over() {
    let rig = Rig::new("reject");
    let mut preset = rig.simulator.stored(2).unwrap().json().clone();
    preset.as_object_mut().unwrap().remove("exp");
    assert!(Preset::from_file(preset.to_string().as_bytes()).is_err());
    rig.simulator.store(2, preset.clone());

    assert!(matches!(
        rig.run(|u| u.load(user(2), false)),
        Err(Error::Unproven(_))
    ));
    assert!(rig.run(|u| u.save(2, Some("E2E Pedalboard"))).is_err());
    assert_eq!(rig.simulator.stored(2).unwrap().json(), &preset);

    rig.run(|u| u.load(user(1), true)).unwrap();
    rig.run(|u| u.save(1, Some("E2E Rig"))).unwrap();
}

#[test]
fn level_and_tempo_read_back() {
    let rig = Rig::new("globals");
    assert_eq!(rig.run(|u| u.set_level(0.5)).unwrap().after, json!(0.5));
    assert!(rig.run(|u| u.set_level(1.5)).is_err());
    assert_eq!(rig.run(|u| u.set_tempo(92.5)).unwrap().after, json!(92.5));
}
