//! The server as a client meets it: a process, spoken to over its stdin and stdout.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

use serde_json::{Value, json};

struct Client {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    home: PathBuf,
    id: u64,
}

impl Client {
    fn new(test: &str) -> Self {
        let home = std::env::temp_dir().join(format!("bintmp-{}-{test}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        let mut process = Command::new(env!("CARGO_BIN_EXE_bintmp"))
            .arg("--simulate")
            .env("HOME", &home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut client = Self {
            input: process.stdin.take().unwrap(),
            output: BufReader::new(process.stdout.take().unwrap()),
            process,
            home,
            id: 0,
        };
        let hello = client.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "0" },
            }),
        );
        assert_eq!(hello["serverInfo"]["name"], "bintmp");
        let instructions = hello["instructions"].as_str().unwrap();
        assert!(instructions.contains("SIMULATION"));
        client.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        client
    }

    fn send(&mut self, message: Value) {
        writeln!(self.input, "{message}").unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let mut line = String::new();
            assert_ne!(self.output.read_line(&mut line).unwrap(), 0, "it exited");
            let reply: Value = serde_json::from_str(&line).unwrap();
            if reply["id"] == id {
                assert!(reply["error"].is_null(), "{reply}");
                return reply["result"].clone();
            }
        }
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Result<String, String> {
        let result = self.request(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        );
        let text = result["content"][0]["text"].as_str().unwrap().to_owned();
        if result["isError"] == true {
            Err(text)
        } else {
            Ok(text)
        }
    }

    fn json(&mut self, tool: &str, arguments: Value) -> Value {
        serde_json::from_str(&self.call(tool, arguments).unwrap()).unwrap()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

#[test]
fn every_tool_gives_all_four_hints() {
    let mut client = Client::new("tools");
    let tools = client.request("tools/list", json!({}))["tools"].clone();
    let tools = tools.as_array().unwrap();
    assert_eq!(tools.len(), 48);
    let reference = include_str!("../../../docs/tools.md");
    let mut idempotent = Vec::new();
    for tool in tools {
        let row = format!("| `{}` |", tool["name"].as_str().unwrap());
        assert!(reference.contains(&row), "docs/tools.md has no {row}");
        let hints = &tool["annotations"];
        for hint in [
            "readOnlyHint",
            "destructiveHint",
            "idempotentHint",
            "openWorldHint",
        ] {
            assert!(hints[hint].is_boolean(), "no {hint}: {tool}");
        }
        assert_eq!(hints["openWorldHint"], false, "{tool}");
        if hints["readOnlyHint"] == true {
            assert_eq!(hints["destructiveHint"], false, "{tool}");
            assert_eq!(hints["idempotentHint"], true, "{tool}");
        }
        if hints["idempotentHint"] == true {
            idempotent.push(tool["name"].as_str().unwrap());
        }
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
    }
    idempotent.sort_unstable();
    assert_eq!(
        idempotent,
        [
            "check_presets",
            "compare_presets",
            "edit_block_in_scene",
            "find_commands",
            "get_preset",
            "list_backups",
            "list_guitars",
            "list_models",
            "list_presets",
            "match_loudness",
            "read_unit",
            "release",
            "rename_preset",
            "rename_scene",
            "restore_snapshot",
            "save_preset_notes",
            "set_parameters",
            "set_preset_level",
            "set_tempo",
            "status",
        ]
    );
}

#[test]
fn a_tone_is_built_saved_and_put_back() {
    let mut client = Client::new("tone");
    let status = client.json("status", json!({}));
    assert_eq!(status["preset"], "E2E Rig");
    assert_eq!(status["simulated"], true);

    let found = client.json("list_models", json!({ "query": "klon" }));
    let found = found["models"].as_array().unwrap();
    assert!(found.iter().any(|m| m["id"] == "ACD_KlonCentaur"));

    client
        .call(
            "add_block",
            json!({ "model": "ACD_KlonCentaur", "group": "G1", "before": "G1/ACD_JC120" }),
        )
        .unwrap();
    let changed = client.json(
        "set_parameters",
        json!({ "changes": [
            { "block": "G1/ACD_KlonCentaur", "parameter": "level", "value": 0.6 },
            { "block": "G1/ACD_TubeScreamer", "parameter": "bypass", "value": true },
        ] }),
    );
    assert_eq!(changed["changed"].as_array().unwrap().len(), 2);
    let preset = client.json("get_preset", json!({}));
    let blocks = preset["blocks"].as_array().unwrap();
    let at = blocks
        .iter()
        .position(|b| b["block"] == "G1/ACD_KlonCentaur")
        .unwrap();
    assert_eq!(blocks[at + 1]["block"], "G1/ACD_JC120");

    let refused = client.call("load_preset", json!({ "slot": 2 }));
    assert!(refused.unwrap_err().contains("unsaved edits"));
    let refused = client.call("save_preset", json!({ "slot": 2 }));
    assert!(refused.unwrap_err().contains("E2E Pedalboard"));
    let saved = client.json(
        "save_preset",
        json!({ "slot": 2, "replaces": "E2E Pedalboard" }),
    );
    assert_eq!(saved["saved"], "E2E Rig");

    let backups = client.json("list_backups", json!({}));
    assert_eq!(backups["backups"][0], saved["backup"]);
    let imported = client.json("import_preset", json!({ "path": saved["backup"] }));
    assert_eq!(imported["imported"], "E2E Pedalboard");
    assert_eq!(imported["slot"], 4);
}

#[test]
fn an_edit_answers_with_what_it_changed() {
    let mut client = Client::new("changes");
    let added = client.json(
        "add_block",
        json!({ "model": "ACD_KlonCentaur", "group": "G1" }),
    );
    assert_eq!(added["new_blocks"].as_array().unwrap().len(), 1);
    assert_eq!(added["new_blocks"][0]["block"], "G1/ACD_KlonCentaur");
    assert_eq!(added["new_blocks"][0]["parameters"]["bypass"], false);
    let blocks = added["blocks"].as_array().unwrap();
    assert_eq!(blocks.last().unwrap(), "G1/ACD_KlonCentaur");
    for same in ["scenes", "settings", "routing", "footswitches"] {
        assert!(added[same].is_null(), "{same} did not change: {added}");
    }

    client.call("load_scene", json!({ "scene": "1" })).unwrap();
    client
        .call(
            "set_parameters",
            json!({ "changes": [
                { "block": "G1/ACD_KlonCentaur", "parameter": "level", "value": 0.9 },
            ] }),
        )
        .unwrap();
    let base = client.json("load_scene", json!({ "scene": "base" }));
    let settings = base["settings"].as_array().unwrap();
    let level = settings
        .iter()
        .find(|s| s["block"] == "G1/ACD_KlonCentaur")
        .unwrap();
    assert_eq!(level["after"], 0.5);
    assert!(base["new_blocks"].is_null());

    let cleared = client.json("clear_footswitch", json!({ "footswitch": 2 }));
    let switches = cleared["footswitches"].as_array().unwrap();
    assert_eq!(
        switches,
        &[json!({ "footswitch": 2, "page": 1, "functions": [] })]
    );
}

#[test]
fn a_footswitch_whose_block_is_gone_is_named() {
    let mut client = Client::new("orphans");
    let lost =
        json!([{ "footswitch": 2, "page": 1, "position": 1, "block": "G1/ACD_TubeScreamer" }]);
    let preset = client.json("get_preset", json!({}));
    assert!(preset["assignments_without_a_block"].is_null());
    let after = client.json(
        "replace_block",
        json!({ "block": "G1/ACD_TubeScreamer", "model": "ACD_KlonCentaur" }),
    );
    assert_eq!(after["assignments_without_a_block"], lost);
    let preset = client.json("get_preset", json!({}));
    assert_eq!(preset["assignments_without_a_block"], lost);

    let after = client.json(
        "assign_footswitch",
        json!({
            "footswitch": 2,
            "position": 1,
            "function": { "does": "bypass", "blocks": ["G1/ACD_KlonCentaur"] },
        }),
    );
    assert!(after["assignments_without_a_block"].is_null(), "{after}");
}

#[test]
fn scenes_are_compared_by_loudness() {
    let mut client = Client::new("loudness");
    let measured = client.json("measure_loudness", json!({ "scenes": ["Rhythm", "2"] }));
    let loudness = measured["loudness"].as_array().unwrap();
    assert_eq!(loudness[0]["scene"], "Rhythm");
    assert_eq!(loudness[1]["scene"], "Lead");
    assert_eq!(loudness[1]["louder_than_first_db"], 2.2);
    let all = client.json("measure_loudness", json!({ "pickups": "humbucker" }));
    assert_eq!(all["loudness"].as_array().unwrap().len(), 5);
    assert_eq!(all["loudness"][0]["scene"], "base");
}

#[test]
fn a_round_of_changes_is_undone() {
    let mut client = Client::new("snapshot");
    client
        .call("load_scene", json!({ "scene": "Lead" }))
        .unwrap();
    let taken = client.json("take_snapshot", json!({ "label": "before" }));
    assert_eq!(client.json("status", json!({}))["unsaved_edits"], true);
    assert_eq!(client.json("get_preset", json!({}))["scene"], "Lead");
    let file = taken["snapshot"].clone();

    client
        .call("load_scene", json!({ "scene": "base" }))
        .unwrap();
    for (tool, arguments) in [
        (
            "add_block",
            json!({ "model": "ACD_KlonCentaur", "group": "G1", "before": "G1/ACD_JC120" }),
        ),
        ("create_scene", json!({ "name": "Extra" })),
        (
            "set_parameters",
            json!({ "changes": [
                { "block": "ACD_JC120", "parameter": "treb", "value": 0.9 },
                { "block": "ACD_JC120", "parameter": "bright", "value": true },
            ] }),
        ),
        ("set_tempo", json!({ "bpm": 99 })),
        ("rename_preset", json!({ "name": "Other" })),
        ("clear_footswitch", json!({ "footswitch": 2 })),
        ("load_scene", json!({ "scene": "Rhythm" })),
        ("edit_block_in_scene", json!({ "block": "ACD_JC120" })),
        (
            "set_parameters",
            json!({ "changes": [
                { "block": "ACD_JC120", "parameter": "gain", "value": 0.9 },
            ] }),
        ),
    ] {
        client.call(tool, arguments).unwrap();
    }

    let compared = json!({ "first": { "file": file }, "second": "playing" });
    let different = client.json("compare_presets", compared.clone())["different"].clone();
    assert_eq!(different["name"]["second"], "Other");
    assert_eq!(
        different["blocks_only_in_second"],
        json!(["G1/ACD_KlonCentaur"])
    );
    assert!(
        different["settings_in_scenes"]["Rhythm"].is_array(),
        "{different}"
    );
    assert!(different["footswitch_2_page_1"].is_object());

    let restored = client.json("restore_snapshot", json!({ "path": file }));
    assert!(
        restored["still_different_from_the_file"].is_null(),
        "{restored}"
    );
    let different = client.json("compare_presets", compared)["different"].clone();
    assert_eq!(different, json!({}));

    let model = json!({ "block": "ACD_TubeScreamer", "model": "ACD_KlonCentaur" });
    client.call("replace_block", model).unwrap();
    let refused = client.call("restore_snapshot", json!({ "path": file }));
    assert!(refused.unwrap_err().contains("Import the file"));
    let listed = client.json("list_backups", json!({}));
    assert_eq!(listed["snapshots"], json!([file]));
}

#[test]
fn blocks_are_copied_from_another_preset() {
    let mut client = Client::new("copy");
    client.call("load_preset", json!({ "slot": 2 })).unwrap();
    client
        .call("create_scene", json!({ "name": "Lead" }))
        .unwrap();
    client
        .call("create_scene", json!({ "name": "Other" }))
        .unwrap();
    client
        .call("load_scene", json!({ "scene": "base" }))
        .unwrap();

    // The amp plays in the Lead scene of slot 1 and nowhere else.
    let copied = client.json(
        "copy_blocks",
        json!({ "from": { "slot": 1 }, "blocks": ["ACD_TwinReverb65NoFx"], "before": "cab1" }),
    );
    let amp = copied["copied"][0]["to"].clone();
    assert_eq!(copied["scene"], "base");
    let block = |client: &mut Client, scene: &str, block: &Value| {
        client
            .call("load_scene", json!({ "scene": scene }))
            .unwrap();
        let preset = client.json("get_preset", json!({}));
        let blocks = preset["blocks"].as_array().unwrap().clone();
        blocks.into_iter().find(|b| b["block"] == *block).unwrap()
    };
    let level = |block: &Value| block["parameters"]["outputLevel"].as_f64().unwrap();
    let lead = block(&mut client, "Lead", &amp);
    assert_eq!(lead["parameters"]["bypass"], false);
    assert!((level(&lead) - 0.45).abs() < 1e-6);
    assert_eq!(
        block(&mut client, "Other", &amp)["parameters"]["bypass"],
        true
    );
    assert_eq!(
        block(&mut client, "base", &amp)["parameters"]["bypass"],
        true
    );

    // The wah's footswitch is free here, and that of the reverb is not. There is a wah already.
    let copied = client.json(
        "copy_blocks",
        json!({
            "from": { "slot": 1 },
            "blocks": ["ACD_TMSpring63", "ACD_CryBabyQ535"],
            "scene": "Lead",
            "only_in_scenes": ["Other"],
        }),
    );
    let spring = copied["copied"][0]["to"].clone();
    assert_eq!(copied["copied"][1]["to"], "G1/ACD_CryBabyQ535_1");
    assert_eq!(copied["assigned"][0], "footswitch 8 on page 1");
    assert_eq!(copied["left_out"][0]["what"], "footswitch 4 on page 1");
    let other = block(&mut client, "Other", &spring);
    assert_eq!(other["parameters"]["bypass"], false);
    assert!((other["parameters"]["mix"].as_f64().unwrap() - 0.55).abs() < 1e-6);
    assert_eq!(
        block(&mut client, "Lead", &spring)["parameters"]["bypass"],
        true
    );
    let preset = client.json("get_preset", json!({}));
    assert!(preset["assignments_without_a_block"].is_null(), "{preset}");

    let in_scene = json!({ "from": { "slot": 1 }, "blocks": ["ACD_Boost"] });
    assert!(client.call("copy_blocks", in_scene).is_err());
}

#[test]
fn a_setlist_is_written_as_a_sheet() {
    let mut client = Client::new("sheet");
    let mut send = |name: &str, values: Value| {
        let sent = json!({ "command": name, "fields": values });
        client.call("send_command", sent).unwrap();
    };
    send("addSong", json!({ "songName": "Slow & Low" }));
    let preset = json!({
        "songSlot": 1, "songPresetSlot": 1, "userPresetSlot": 1, "footswitchLabel": "Verse",
        "footswitchColor": 9, "footswitchColorInactive": 0, "presetSceneSlot": 1,
    });
    send("assignSongPreset", preset);
    send("addSetlist", json!({ "setlistName": "Friday" }));
    send("addSetlistSong", json!({ "setlistSlot": 1, "songSlot": 1 }));

    let path = client.home.join("friday.html");
    let ask = json!({ "path": path, "setlist": "friday" });
    let note = json!({ "preset": "E2E Rig", "tuning": "Drop D", "guitar": "V" });
    client
        .call("save_preset_notes", json!({ "notes": [note] }))
        .unwrap();
    let cleared = json!({ "preset": "E2E Rig", "guitar": "" });
    let notes = client.json("save_preset_notes", json!({ "notes": [cleared] }));
    assert_eq!(notes["notes"], json!({ "E2E Rig": { "tuning": "Drop D" } }));

    let written = client.json("gig_sheet", ask.clone());
    assert_eq!(
        (&written["entries"], &written["without_notes"]),
        (&json!(1), &json!([]))
    );
    let page = fs::read_to_string(&path).unwrap();
    for text in [
        "Slow &amp; Low",
        "Verse",
        "Starts in Lead",
        "Drop D",
        "CEILING",
    ] {
        assert!(page.contains(text), "{text}");
    }
    assert!(
        client.call("gig_sheet", ask).is_err(),
        "it would write over a file"
    );

    let missing = json!({ "path": client.home.join("x.html"), "setlist": "Monday" });
    let refused = client.call("gig_sheet", missing).unwrap_err();
    assert!(refused.contains("Friday"), "{refused}");
    let all = client.json("gig_sheet", json!({ "path": client.home.join("all.html") }));
    assert!(all["entries"].as_u64().unwrap() > 1);
}

#[test]
fn stored_presets_are_checked() {
    let mut client = Client::new("check");
    client
        .call("remove_block", json!({ "block": "G1/ACD_TubeScreamer" }))
        .unwrap();
    let save = json!({ "slot": 1, "replaces": "E2E Rig" });
    client.call("save_preset", save).unwrap();
    let checked = client.json("check_presets", json!({}));
    let first = &checked["presets"][0];
    assert_eq!(first["name"], "E2E Rig");
    assert_eq!(first["findings"][0]["kind"], "problem");
    assert_eq!(first["findings"][0]["block"], "G1/ACD_TubeScreamer");
    let one = client.json("check_presets", json!({ "slots": [2] }));
    let listed = ["presets", "nothing_found"].map(|k| one[k].as_array().unwrap().len());
    assert_eq!(listed.iter().sum::<usize>(), 1);
}

#[test]
fn scenes_are_brought_to_a_loudness() {
    let mut client = Client::new("match");
    client.call("load_scene", json!({ "scene": "2" })).unwrap();
    let before = client.json("measure_loudness", json!({ "scenes": ["base", "Lead"] }));
    let base = before["loudness"][0]["lufs"].as_f64().unwrap() - 1.0;
    let targets = json!([
        { "scene": "Lead", "lufs": base + 3.0 },
        { "scene": "base", "lufs": base },
    ]);
    let matched = client.json("match_loudness", json!({ "targets": targets }));
    for scene in matched["matched"].as_array().unwrap() {
        let off = scene["lufs"].as_f64().unwrap() - scene["wanted_lufs"].as_f64().unwrap();
        assert!(off.abs() <= 0.3, "{matched}");
        assert!(scene["held_back"].is_null(), "{matched}");
    }
    // The scene that was playing plays again, and the preset level is as it was.
    let preset = client.json("get_preset", json!({}));
    assert_eq!(preset["scene"], "Lead");

    let loud = json!({ "targets": [{ "scene": "base", "lufs": 0 }] });
    let matched = client.json("match_loudness", loud);
    assert!(matched["matched"][0]["held_back"].is_string(), "{matched}");
}

#[test]
fn stored_presets_are_compared_by_loudness() {
    let mut client = Client::new("slots");
    client.call("load_preset", json!({ "slot": 3 })).unwrap();
    let measured = client.json("measure_loudness", json!({ "slots": [1, 2] }));
    let presets = measured["presets"].as_array().unwrap();
    assert_eq!(presets[0]["name"], "E2E Rig");
    assert_eq!(presets[0]["loudness"].as_array().unwrap().len(), 5);
    assert_eq!(presets[1]["loudness"].as_array().unwrap().len(), 1);
    let status = client.json("status", json!({}));
    assert_eq!(status["slot"], 3);
    assert_eq!(status["unsaved_edits"], false);

    client.call("set_tempo", json!({ "bpm": 99 })).unwrap();
    let refused = client.call("measure_loudness", json!({ "slots": [1] }));
    assert!(refused.unwrap_err().contains("unsaved edits"));
}

#[test]
fn a_recorded_guitar_plays_through_the_preset() {
    let mut client = Client::new("guitar");
    let ask = json!({ "scenes": ["base"], "guitar": "Strat" });
    let none = client.call("measure_loudness", ask.clone()).unwrap_err();
    assert!(none.contains("record_guitar"), "{none}");

    let recorded = client.json("record_guitar", json!({ "name": "Strat" }));
    // The simulated player waits a second, and then plays for six.
    let seconds = recorded["seconds"].as_f64().unwrap();
    assert!((4.0..=6.1).contains(&seconds), "{recorded}");
    assert!(fs::metadata(recorded["file"].as_str().unwrap()).is_ok());
    let again = client.call("record_guitar", json!({ "name": "Strat" }));
    assert!(again.unwrap_err().contains("already"));
    client
        .call("record_guitar", json!({ "name": "Strat", "replace": true }))
        .unwrap();
    let listed = client.json("list_guitars", json!({}));
    assert_eq!(listed["guitars"], json!(["Strat"]));

    let full = client.json("measure_loudness", ask.clone());
    let mut quieter = ask;
    quieter["quieter_db"] = json!(10);
    let weak = client.json("measure_loudness", quieter);
    let lufs = |m: &Value| m["loudness"][0]["lufs"].as_f64().unwrap();
    assert!(
        (lufs(&full) - lufs(&weak) - 10.0).abs() < 0.2,
        "{full} {weak}"
    );
}

#[test]
fn scenes_go_by_name_or_number() {
    let mut client = Client::new("scenes");
    let preset = client.json("get_preset", json!({}));
    let first = preset["scenes"][0].clone();
    let scene = client.json("load_scene", json!({ "scene": "1" }));
    assert_eq!(scene["scene"], first);
    let scene = client.json("load_scene", json!({ "scene": "base" }));
    assert_eq!(scene["scene"], "base");
    let scene = client.json("load_scene", json!({ "scene": first }));
    assert_eq!(scene["scene"], first);
    assert!(client.call("load_scene", json!({ "scene": "9" })).is_err());
}

#[test]
fn a_scene_goes_on_a_footswitch_and_a_setting_is_changed() {
    let mut client = Client::new("assign");
    client.call("load_preset", json!({ "slot": 2 })).unwrap();
    client
        .call("create_scene", json!({ "name": "Solo" }))
        .unwrap();
    let assigned = client.json(
        "assign_footswitch",
        json!({
            "footswitch": 5,
            "page": 2,
            "function": { "does": "scene", "scene": "Solo" },
            "label": "SOLO",
            "color": "red",
        }),
    );
    let switches = assigned["footswitches"].as_array().unwrap();
    let five = switches
        .iter()
        .find(|s| s["footswitch"] == 5 && s["page"] == 2)
        .unwrap();
    assert_eq!(five["functions"][0]["colorA"], 3);
    assert_eq!(five["functions"][0]["colorB"], 0);
    assert_eq!(five["functions"][0]["sceneSlot"], 0);

    let found = client.json("find_commands", json!({ "query": "tuner display" }));
    assert_eq!(found["commands"][0]["command"], "setTunerDisplay");
    assert_eq!(found["commands"][0]["fields"], json!({ "value": "uint32" }));
    let sent = client.json(
        "send_command",
        json!({ "command": "setTunerDisplay", "fields": { "value": 2 } }),
    );
    assert_eq!(sent["changed"][0]["after"], 2);
    let read = client.json("read_unit", json!({ "area": "preferences" }));
    assert_eq!(read["userPreferencesResponse"]["setTunerDisplay"], 2);
}
