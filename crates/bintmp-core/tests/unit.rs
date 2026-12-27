//! Every operation against the simulated unit.

use std::{fs, path::PathBuf, time::Duration};

use bintmp_core::{
    Device, Error,
    commands::Area,
    device::{Function, Guitar, Look, Pedal, Range, Switch, Unit},
    message::{BASE_SCENE, Bank},
    preset::Preset,
    session::Location,
    sim::Simulator,
    transport::Transport,
    wire::Report,
};
use serde_json::{Map, Value, json};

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
        let audio = simulator.audio();
        Self {
            simulator,
            device: Device::new(move || unit.connect(), audio, folder.join("backups")),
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
fn a_whole_number_setting_changes_and_takes_no_fraction() {
    let rig = Rig::new("whole");
    rig.run(|u| u.insert("G1", None, "ACD_PolyPitchShifter"))
        .unwrap();
    let capo = |value| set("ACD_PolyPitchShifter", "pitchshiftcoarse", value);
    for value in [json!(-5), json!(3.0), json!(0)] {
        let wanted = capo(value.clone());
        let changes = rig.run(|u| u.set(wanted)).unwrap();
        assert_eq!(changes[0].after.as_f64(), value.as_f64());
    }
    let wanted = capo(json!(-4.5));
    assert!(matches!(rig.run(|u| u.set(wanted)), Err(Error::Invalid(_))));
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
    assert!(rig.run(|u| u.create_scene("base", None)).is_err());
    rig.run(|u| u.create_scene("Rhythm", None)).unwrap();
    let after = rig.run(|u| u.create_scene("Lead", None)).unwrap();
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
fn a_created_scene_has_its_own_copy_of_every_block() {
    let rig = Rig::new("scene-copies");
    rig.run(|u| u.load(user(2), false)).unwrap();
    let base = rig.run(|u| u.create_scene("Lead", None)).unwrap();
    let old = base.block("ACD_KingOfTone").unwrap();
    rig.run(|u| u.set(set("ACD_KingOfTone", "bypass", json!(false))))
        .unwrap();
    rig.run(|u| u.insert("G1", None, "ACD_Boost")).unwrap();

    let lead = rig.run(|u| u.load_scene(0, false)).unwrap();
    let pedal = lead.block("ACD_KingOfTone").unwrap();
    assert_eq!(pedal.parameters, old.parameters);
    assert_eq!(
        lead.block("ACD_Boost").unwrap().parameters["bypass"],
        json!(false)
    );
    rig.run(|u| u.set(set("ACD_Boost", "bypass", json!(true))))
        .unwrap();
    let base = rig.run(|u| u.load_scene(BASE_SCENE, false)).unwrap();
    assert_eq!(
        base.block("ACD_Boost").unwrap().parameters["bypass"],
        json!(false)
    );

    rig.run(|u| u.replace("ACD_Boost", "ACD_BluesBreaker"))
        .unwrap();
    let lead = rig.run(|u| u.load_scene(0, false)).unwrap();
    assert_eq!(
        lead.block("ACD_BluesBreaker").unwrap().parameters["bypass"],
        json!(false)
    );
    for block in lead.blocks() {
        assert_eq!(lead.scene_entry(&block).unwrap(), &block.parameters);
    }
}

#[test]
fn a_preset_takes_eight_scenes_and_no_more() {
    let rig = Rig::new("eight-scenes");
    rig.run(|u| u.load(user(2), false)).unwrap();
    for n in 1..=8 {
        rig.run(move |u| u.create_scene(&format!("Scene {n}"), None))
            .unwrap();
    }
    assert!(rig.run(|u| u.create_scene("Scene 9", None)).is_err());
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

/// Loses the first edit that names a Klon on its way to the unit.
struct Lossy {
    unit: Box<dyn Transport>,
    lost: bool,
}

impl Transport for Lossy {
    fn write(&mut self, report: &Report) -> Result<(), Error> {
        if !self.lost && report.windows(8).any(|w| w == b"ACD_Klon") {
            self.lost = true;
            return Ok(());
        }
        self.unit.write(report)
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>, Error> {
        self.unit.read(timeout)
    }
}

#[test]
fn an_edit_that_lands_does_not_hide_one_that_did_not() {
    let mut rig = Rig::new("spoiled");
    let simulator = rig.simulator.clone();
    let open = move || -> Result<Box<dyn Transport>, Error> {
        Ok(Box::new(Lossy {
            unit: simulator.connect()?,
            lost: false,
        }))
    };
    rig.device = Device::new(open, rig.simulator.audio(), rig.folder.join("backups"));

    assert!(matches!(
        rig.run(|u| u.insert("G1", None, "ACD_KlonCentaur")),
        Err(Error::Unproven(_))
    ));
    let free = Switch { number: 8, page: 2 };
    rig.run(move |u| u.assign_footswitch(free, None, &Function::Looper(0), &look("")))
        .unwrap();
    let refused = rig.run(|u| u.save(4, None)).unwrap_err().to_string();
    assert!(refused.contains("Load the preset again"), "{refused}");

    rig.run(|u| u.load(user(1), true)).unwrap();
    rig.run(|u| u.save(4, None)).unwrap();
}

#[test]
fn scenes_are_measured_and_left_as_they_were() {
    let rig = Rig::new("loudness");
    rig.run(|u| u.load_scene(1, false)).unwrap();
    let before = rig.run(|u| u.playing()).unwrap();
    let measured = rig
        .run(|u| u.measure(&[0, 1, BASE_SCENE], &Guitar::SingleCoil))
        .unwrap();
    // The amp is at 0.35 in Rhythm and in the base scene, and at 0.45 in Lead.
    let louder = measured[1].lufs - measured[0].lufs;
    assert!((louder - 20.0 * (0.45f64 / 0.35).log10()).abs() < 0.05);
    assert!((measured[2].lufs - measured[0].lufs).abs() < 0.05);
    assert!(!rig.simulator.reamping());
    let after = rig.run(|u| u.playing()).unwrap();
    assert_eq!(after.scene(), 1);
    assert!((after.level().unwrap() - before.level().unwrap()).abs() < 1e-4);

    // The preset level counts, and turning it down to measure does not.
    rig.run(|u| u.set_level(0.64)).unwrap();
    let again = rig.run(|u| u.measure(&[1], &Guitar::SingleCoil)).unwrap();
    assert!((again[0].lufs - measured[1].lufs - 6.02).abs() < 0.05);

    assert!(rig.run(|u| u.measure(&[7], &Guitar::Humbucker)).is_err());
}

#[test]
fn a_silent_scene_is_an_error_and_leaves_the_guitar_on() {
    let rig = Rig::new("silent");
    rig.run(|u| u.load(user(3), false)).unwrap();
    let silent = rig.run(|u| u.measure(&[0, 2], &Guitar::Humbucker));
    assert!(matches!(silent, Err(Error::Sound(m)) if m.contains("silence")));
    assert!(!rig.simulator.reamping());
    let after = rig.run(|u| u.playing()).unwrap();
    assert_eq!(after.scene(), BASE_SCENE);
    assert!((after.level().unwrap() - 0.32).abs() < 1e-4);
}

#[test]
fn level_and_tempo_read_back() {
    let rig = Rig::new("globals");
    assert_eq!(rig.run(|u| u.set_level(0.5)).unwrap().after, json!(0.5));
    assert!(rig.run(|u| u.set_level(1.5)).is_err());
    assert_eq!(rig.run(|u| u.set_tempo(92.5)).unwrap().after, json!(92.5));
}

fn look(label: &str) -> Look {
    Look {
        label: label.into(),
        color: 9,
        color_off: 0,
        momentary: false,
    }
}

fn switch(number: u32) -> Switch {
    Switch { number, page: 1 }
}

fn fields(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

/// The names of the scenes a preset's footswitches load, by footswitch address.
fn scene_switches(preset: &Preset) -> Vec<(u32, String)> {
    let scenes = preset.scenes();
    (0..20)
        .flat_map(|address| {
            preset
                .footswitch(address)
                .into_iter()
                .map(move |f| (address, f))
        })
        .filter(|(_, f)| f["func"] == "scene")
        .map(|(address, f)| {
            let slot = f["sceneSlot"].as_u64().unwrap() as usize;
            (address, scenes[slot].to_owned())
        })
        .collect()
}

#[test]
fn scenes_are_renamed_copied_moved_and_deleted_with_their_footswitches() {
    let rig = Rig::new("arrange-scenes");
    let before = rig.run(|u| u.playing()).unwrap();
    let assigned = scene_switches(&before);
    assert!(assigned.iter().any(|(_, name)| name == "Lead"));

    let after = rig.run(|u| u.move_scene(1, 3)).unwrap();
    assert_eq!(after.scenes(), ["Rhythm", "Ceiling", "Shared", "Lead"]);
    assert_eq!(scene_switches(&after), assigned);

    let after = rig.run(|u| u.delete_scene(1)).unwrap();
    assert_eq!(after.scenes(), ["Rhythm", "Shared", "Lead"]);
    let left: Vec<_> = assigned
        .into_iter()
        .filter(|(_, name)| name != "Ceiling")
        .collect();
    assert_eq!(scene_switches(&after), left);

    let after = rig.run(|u| u.rename_scene(2, "Solo")).unwrap();
    assert_eq!(after.scenes(), ["Rhythm", "Shared", "Solo"]);
    let after = rig.run(|u| u.create_scene("Solo 2", Some(2))).unwrap();
    assert_eq!(after.scenes(), ["Rhythm", "Shared", "Solo", "Solo 2"]);

    assert!(rig.run(|u| u.rename_scene(BASE_SCENE, "x")).is_err());
    assert!(rig.run(|u| u.delete_scene(BASE_SCENE)).is_err());
    assert!(rig.run(|u| u.move_scene(0, 4)).is_err());
    rig.run(|u| u.load_scene(0, false)).unwrap();
    assert!(rig.run(|u| u.delete_scene(0)).is_err());
}

#[test]
fn a_block_can_follow_the_preset_again_in_a_scene() {
    let rig = Rig::new("share");
    rig.run(|u| u.load_scene(0, false)).unwrap();
    rig.run(|u| u.edit_in_scene("cab1")).unwrap();
    let after = rig.run(|u| u.share_in_scene("cab1")).unwrap();
    let cabinet = after.block("cab1").unwrap();
    assert!(after.scene_entry(&cabinet).unwrap().len() < 2);
}

#[test]
fn a_footswitch_takes_what_it_is_given() {
    let rig = Rig::new("footswitch");
    let functions = [
        Function::Scene(1),
        Function::Bypass(vec!["ACD_Boost".into(), "ACD_TubeScreamer".into()]),
        Function::Parameter {
            block: "ACD_TubeScreamer".into(),
            parameter: "level".into(),
            on: json!(0.8),
            off: json!(0.5),
        },
        Function::Looper(2),
        Function::Raw(json!({ "func": "tap" })),
    ];
    for (function, position) in functions.into_iter().zip(1..) {
        let after = rig
            .run(move |u| {
                let switch = Switch { number: 8, page: 2 };
                u.assign_footswitch(switch, Some(position), &function, &look("Mine"))
            })
            .unwrap();
        assert_eq!(after.footswitch(18).len(), position as usize);
        assert_eq!(after.footswitch(18)[0]["customLabel"], "Mine");
    }

    let unset = json!({ "func": "scene", "sceneSlot": 0, "colorA": 3, "colorB": 20 });
    let refused =
        rig.run(move |u| u.assign_footswitch(switch(1), None, &Function::Raw(unset), &look("")));
    assert!(refused.unwrap_err().to_string().contains("colorB"));

    let assign = |switch: Switch, position, function: Function| {
        rig.run(move |u| u.assign_footswitch(switch, position, &function, &look("")))
    };
    let full = Switch { number: 8, page: 2 };
    assert!(assign(full, Some(6), Function::Looper(0)).is_err());
    let taken = assign(switch(2), None, Function::Looper(0)).unwrap_err();
    assert!(taken.to_string().contains("has 1 function already"));
    assert!(assign(switch(9), None, Function::Looper(0)).is_err());
    assert!(assign(switch(1), None, Function::Scene(7)).is_err());
    assert!(
        assign(
            switch(1),
            None,
            Function::Bypass(vec!["ACD_Missing".into()])
        )
        .is_err()
    );
    let wrong = Function::Parameter {
        block: "ACD_TubeScreamer".into(),
        parameter: "level".into(),
        on: json!(true),
        off: json!(0.5),
    };
    assert!(assign(switch(1), None, wrong).is_err());

    let after = rig.run(move |u| u.clear_footswitch(full, Some(2))).unwrap();
    assert_eq!(after.footswitch(18)[1]["func"], "param");
    let after = rig.run(move |u| u.clear_footswitch(full, None)).unwrap();
    assert!(after.footswitch(18).is_empty());
    assert!(rig.run(move |u| u.clear_footswitch(full, None)).is_err());
}

#[test]
fn a_pedal_moves_a_setting_and_the_toe_switch_a_block() {
    let rig = Rig::new("expression");
    let range = |parameter: &str| Range {
        parameter: parameter.into(),
        heel: 0.0,
        toe: 1.0,
        rest: 1,
    };
    let (level, missing, text) = (range("level"), range("nonsense"), range("freqrange"));
    let after = rig
        .run(move |u| u.assign_expression(Pedal::One, "ACD_TubeScreamer", Some(&level)))
        .unwrap();
    assert_eq!(after.pedal("exp1")[0]["paramId"], "level");
    assert_eq!(after.pedal("exp1")[0]["expAutoOn"], 1);
    let after = rig
        .run(|u| u.assign_expression(Pedal::ToeSwitch, "ACD_CryBabyQ535", None))
        .unwrap();
    assert_eq!(after.pedal("toe")[0]["func"], "on-off");

    let refused =
        rig.run(move |u| u.assign_expression(Pedal::One, "ACD_TubeScreamer", Some(&missing)));
    assert!(refused.is_err());
    let refused = rig.run(move |u| u.assign_expression(Pedal::One, "ACD_CryBabyQ535", Some(&text)));
    assert!(refused.is_err());
    assert!(
        rig.run(|u| u.assign_expression(Pedal::One, "ACD_TubeScreamer", None))
            .is_err()
    );

    let after = rig.run(|u| u.clear_expression(Pedal::One, None)).unwrap();
    assert!(after.pedal("exp1").is_empty());
}

#[test]
fn a_block_moves_and_the_routing_changes() {
    let rig = Rig::new("move-block");
    let nodes = |p: &Preset| p.blocks().into_iter().map(|b| b.node).collect::<Vec<_>>();
    let after = rig
        .run(|u| u.move_block("ACD_Boost", "G1", Some("ACD_JC120")))
        .unwrap();
    assert_eq!(
        nodes(&after)[..3],
        ["ACD_TubeScreamer", "ACD_Boost", "ACD_JC120"]
    );
    let after = rig
        .run(|u| u.move_block("ACD_TubeScreamer", "G1", None))
        .unwrap();
    assert_eq!(nodes(&after).last().unwrap(), "ACD_TubeScreamer");
    let after = rig.run(|u| u.move_block("ACD_Boost", "G2", None)).unwrap();
    assert_eq!(after.block("G2/ACD_Boost").unwrap().group, "G2");
    assert!(
        rig.run(|u| u.move_block("ACD_JC120", "G1", Some("G2/ACD_Boost")))
            .is_err()
    );
    assert!(
        rig.run(|u| u.move_block("ACD_JC120", "G1", Some("ACD_JC120")))
            .is_err()
    );

    assert!(rig.run(|u| u.set_routing("sideways")).is_err());
    let (after, lost) = rig.run(|u| u.set_routing("gtrParallel1")).unwrap();
    assert_eq!(after.template(), Some("gtrParallel1"));
    assert!(lost.is_empty());
    let (_, lost) = rig.run(|u| u.set_routing("Instrument Series")).unwrap();
    assert_eq!(lost, ["G2/ACD_Boost"]);
}

#[test]
fn a_preset_moves_between_slots() {
    let rig = Rig::new("move-preset");
    assert!(rig.run(|u| u.move_preset(1, "E2E Parallel", 3)).is_err());
    let names = rig.run(|u| u.move_preset(1, "E2E Rig", 3)).unwrap();
    assert_eq!(names[..3], ["E2E Pedalboard", "E2E Parallel", "E2E Rig"]);
    let loaded = rig.run(|u| Ok(u.state()?.loaded)).unwrap();
    assert_eq!(loaded, Some(user(3)));

    rig.run(|u| u.set_level(0.4)).unwrap();
    assert!(rig.run(|u| u.move_preset(1, "E2E Pedalboard", 2)).is_err());
}

#[test]
fn a_command_says_what_it_changed() {
    let rig = Rig::new("command");
    let send = |name: &'static str, values: Value| {
        rig.run(move |u| u.command(name, &fields(values), None))
    };
    let sent = send("micInputGain", json!({ "value": -6 })).unwrap();
    assert_eq!(
        sent["changed"],
        json!([{ "what": "inputSettingsResponse.micInputGain", "before": 0, "after": -6 }])
    );
    let read = rig.run(|u| u.read(Area::Inputs, None)).unwrap();
    assert_eq!(read["inputSettingsResponse"]["micInputGain"], -6);

    let sent = send(
        "setPresetInputImpedanceMode",
        json!({ "presetInputImpedanceMode": "1M" }),
    );
    assert_eq!(sent.unwrap()["changed"][0]["what"], "inputImpedanceMode");

    for (name, says) in [
        ("saveCurrentPreset", "save_preset"),
        ("wifiConnect", "password"),
        ("nonsense", "find_commands"),
        ("factoryResetRequest", "erase everything"),
        ("plus45PhantomPower", "phantom power"),
    ] {
        let values = match name {
            "plus45PhantomPower" => json!({ "value": true }),
            _ => json!({}),
        };
        let refused = send(name, values).unwrap_err().to_string();
        assert!(refused.contains(says), "{refused}");
    }
}

#[test]
fn songs_and_setlists_are_made_played_and_removed() {
    let rig = Rig::new("songs");
    let send = |name: &'static str, values: Value, confirm: Option<&'static str>| {
        rig.run(move |u| u.command(name, &fields(values), confirm))
    };
    send("addSong", json!({ "songName": "Second" }), None).unwrap();
    send("addSong", json!({ "songName": "First" }), None).unwrap();
    send("addSetlist", json!({ "setlistName": "Friday" }), None).unwrap();
    let assigned = send(
        "assignSongPreset",
        json!({
            "songSlot": 1,
            "songPresetSlot": 1,
            "userPresetSlot": 2,
            "footswitchLabel": "Verse",
            "footswitchColor": 9,
            "footswitchColorInactive": 0,
            "presetSceneSlot": 8,
        }),
        None,
    );
    assert!(!assigned.unwrap()["changed"].as_array().unwrap().is_empty());
    let added = send(
        "addSetlistSong",
        json!({ "setlistSlot": 1, "songSlot": 2 }),
        None,
    );
    assert_eq!(
        added.unwrap()["changed"][0]["after"],
        json!({ "songSlot": 2 })
    );

    assert!(rig.run(|u| u.load_song(1, 2, false)).is_err());
    let playing = rig.run(|u| u.load_song(1, 1, false)).unwrap();
    assert_eq!(playing.name(), "E2E Pedalboard");
    let song = |rig: &Rig| rig.run(|u| Ok(u.state()?.song.map(|s| s.song))).unwrap();
    assert_eq!(song(&rig), Some(1));
    rig.run(|u| u.load(user(2), false)).unwrap();
    assert_eq!(song(&rig), None);

    let mut broken = rig.simulator.stored(2).unwrap().json().clone();
    broken.as_object_mut().unwrap().remove("exp");
    rig.simulator.store(2, broken);
    rig.run(|u| u.load(user(1), false)).unwrap();
    let refused = rig.run(|u| u.load_song(1, 1, false)).unwrap_err();
    assert!(refused.to_string().contains("could not load slot 2"));

    let refused = send("removeSong", json!({ "songSlot": 1 }), Some("Second"));
    assert!(refused.unwrap_err().to_string().contains("First"));
    send("removeSong", json!({ "songSlot": 1 }), Some("First")).unwrap();
    let songs = rig.run(|u| u.read(Area::Setlist, Some(1))).unwrap();
    assert_eq!(songs["setlistSongListResponse"]["record"][0]["songSlot"], 1);

    let failed = send(
        "renameSong",
        json!({ "songSlot": 5, "songName": "x" }),
        None,
    );
    assert!(matches!(failed, Err(Error::Refused(m)) if m.contains("songError")));
    assert!(rig.run(|u| u.read(Area::Song, None)).is_err());
}
