//! A page for a tablet or a laptop on stage, that shows what the unit is playing.

use std::{
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, TcpListener, TcpStream, UdpSocket},
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use bintmp_core::{
    Device, Error,
    device::Unit,
    message::{Bank, SongPlace},
    preset::Preset,
};
use serde_json::{Value, json};

use crate::{
    notes::{self, Note, Notes},
    sheet::{self, presses},
};

pub const PORT: u16 = 8128;

/// How long an answer is good for. Several screens can ask, and the unit is asked once.
const FRESH: Duration = Duration::from_millis(800);

/// How often the preset is read though nothing loaded, for edits and blocks turned on or
/// off.
const REREAD: Duration = Duration::from_secs(5);

/// How often the songs are read again.
const RELIST: Duration = Duration::from_secs(60);

/// How long a browser gets to ask for something.
const PATIENCE: Duration = Duration::from_secs(2);

pub struct Stage {
    device: Device,
    notes: PathBuf,
    last: Mutex<Option<(Instant, Value)>>,
    seen: Mutex<Seen>,
}

/// What was read before, so that the unit is asked for as little as possible.
#[derive(Default)]
struct Seen {
    loads: u64,
    preset: Option<(Instant, Preset)>,
    songs: Option<(Instant, SongPlace, Value)>,
}

impl Stage {
    pub fn new(device: Device, notes: PathBuf) -> Self {
        Self {
            device,
            notes,
            last: Mutex::default(),
            seen: Mutex::default(),
        }
    }

    /// Show it until the program is stopped.
    pub fn serve(self, lan: bool, port: u16) -> anyhow::Result<()> {
        let address = if lan {
            Ipv4Addr::UNSPECIFIED
        } else {
            Ipv4Addr::LOCALHOST
        };
        let listener = TcpListener::bind((address, port))?;
        let port = listener.local_addr()?.port();
        println!("On this computer  http://localhost:{port}");
        if lan {
            match lan_address() {
                Some(address) => println!("On the network    http://{address}:{port}"),
                None => println!("This computer is on no network."),
            }
            println!("Anyone on the network can see it. Nobody can change anything with it.");
        }
        println!("Stop it with Ctrl+C.");
        self.listen(&listener);
        Ok(())
    }

    fn listen(self, listener: &TcpListener) {
        let stage = Arc::new(self);
        for stream in listener.incoming().flatten() {
            let stage = stage.clone();
            // A browser that went away is no reason to stop.
            thread::spawn(move || stage.answer(stream).ok());
        }
    }

    fn answer(&self, mut stream: TcpStream) -> std::io::Result<()> {
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let mut asked = [0; 8192];
        let mut length = 0;
        while !asked[..length].windows(4).any(|end| end == b"\r\n\r\n") {
            let read = stream.read(&mut asked[length..])?;
            if read == 0 {
                return Ok(());
            }
            length += read;
        }
        let line = asked[..length].split(|b| *b == b'\r').next();
        let (status, kind, body) = match line.unwrap_or_default() {
            line if line.starts_with(b"GET / ") => {
                ("200 OK", "text/html", include_str!("stage.html").to_owned())
            }
            line if line.starts_with(b"GET /now ") => {
                ("200 OK", "application/json", self.now().to_string())
            }
            _ => ("404 Not Found", "text/plain", "Not here.".to_owned()),
        };
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn now(&self) -> Value {
        // One that panicked while it held a lock left nothing half done.
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, now)) = &*last
            && at.elapsed() < FRESH
        {
            return now.clone();
        }
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let mut before = std::mem::take(&mut *seen);
        let looked = notes::read(&self.notes).and_then(|notes| {
            self.device.run(move |unit| {
                let now = look(unit, &mut before, &notes)?;
                Ok((now, before))
            })
        });
        let now = match looked {
            Ok((now, after)) => {
                *seen = after;
                now
            }
            Err(error) => json!({ "error": error.to_string() }),
        };
        *last = Some((Instant::now(), now.clone()));
        now
    }
}

/// The address other computers reach this one at. Nothing is sent to find it.
fn lan_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // An address that is kept for documentation, and only says which way is out.
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    Some(socket.local_addr().ok()?.ip())
}

fn look(unit: &mut Unit, seen: &mut Seen, notes: &Notes) -> Result<Value, Error> {
    let state = unit.state()?;
    let (loads, loaded, place) = (state.loads, state.loaded, state.song);
    let unsaved = state.dirty == Some(true);
    let preset = match seen.preset.take() {
        Some((at, preset))
            if loads == seen.loads && preset.name() == state.name && at.elapsed() < REREAD =>
        {
            (at, preset)
        }
        _ => (Instant::now(), unit.playing()?),
    };
    seen.loads = loads;
    let (_, preset) = &*seen.preset.insert(preset);

    let songs = match place {
        Some(place) => match seen.songs.take() {
            Some(songs) if songs.1 == place && songs.0.elapsed() < RELIST => Some(songs),
            _ => Some((Instant::now(), place, around(unit, place, notes)?)),
        },
        None => None,
    };
    seen.songs = songs;

    let note = notes.get(preset.name()).cloned().unwrap_or_default();
    let slot = loaded.filter(|l| l.bank == Bank::User).map(|l| l.slot);
    let switches: Vec<_> = presses(preset)
        .into_iter()
        .map(|press| {
            json!({
                "number": press.switch.number,
                "page": press.switch.page,
                "label": press.label,
                "lit": press.lit,
            })
        })
        .collect();
    let mut now = json!({
        "preset": preset.name(),
        "slot": slot,
        "scene": preset.scenes().get(preset.scene() as usize),
        "unsaved": unsaved,
        "shift": sheet::shift(&preset.blocks()),
        "note": note,
        "switches": switches,
    });
    if let Some((_, _, songs)) = &seen.songs {
        now["song"] = songs["song"].clone();
        now["next"] = songs["next"].clone();
    }
    Ok(now)
}

/// The song that plays, and the one after it.
fn around(unit: &mut Unit, place: SongPlace, notes: &Notes) -> Result<Value, Error> {
    let songs = sheet::songs(unit)?;
    let at = |slot: u32| songs.get((slot as usize).checked_sub(1)?);
    let next = if place.setlist == 0 {
        place.song + 1
    } else {
        let setlist = sheet::setlist(unit, place.setlist)?;
        setlist.get(place.place as usize).copied().unwrap_or(0)
    };
    let mut around = json!({});
    if let Some(record) = at(place.song) {
        let song = sheet::song(record);
        around["song"] = json!({ "name": song.name, "notes": song.notes, "bpm": song.bpm });
    }
    if let Some(record) = at(next) {
        let presets = sheet::song_presets(unit, next)?;
        let slot = presets.first().and_then(|p| p["userPresetSlot"].as_u64());
        let names = unit.list(Bank::User)?;
        let preset = slot.and_then(|slot| names.get((slot as usize).checked_sub(1)?));
        let note: Option<&Note> = preset.and_then(|preset| notes.get(preset));
        around["next"] = json!({
            "name": sheet::song(record).name,
            "preset": preset,
            "note": note,
        });
    }
    Ok(around)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bintmp_core::{message::Bank, session::Location, sim::Simulator};
    use serde_json::Map;
    use std::fs;

    fn fields(values: Value) -> Map<String, Value> {
        values.as_object().unwrap().clone()
    }

    fn stage(test: &str) -> Stage {
        let folder = std::env::temp_dir().join(format!("bintmp-{}-{test}", std::process::id()));
        let simulator = Simulator::default();
        let audio = simulator.audio();
        let backups = folder.join("backups");
        let device = Device::new(move || simulator.connect(), audio, backups);
        Stage::new(device, folder.join("notes.json"))
    }

    fn again(stage: &Stage) -> Value {
        *stage.last.lock().unwrap() = None;
        stage.now()
    }

    #[test]
    fn it_follows_scenes_and_songs() {
        let stage = stage("stage");
        let tuned = Note {
            tuning: Some("Drop D".into()),
            ..Note::default()
        };
        notes::save(&stage.notes, vec![("E2E Pedalboard".into(), tuned)]).unwrap();
        let now = stage.now();
        assert_eq!(now["preset"], "E2E Rig");
        assert!(now["scene"].is_null() && now["song"].is_null(), "{now}");

        stage.device.run(|u| u.load_scene(1, false)).unwrap();
        let now = again(&stage);
        assert_eq!(now["scene"], "Lead");
        let switches = now["switches"].as_array().unwrap();
        let lit =
            |label: &str| switches.iter().find(|s| s["label"] == label).unwrap()["lit"] == true;
        assert!(lit("LEAD") && lit("DRIVE") && !lit("CEILING") && !lit("WAH"));

        let load = |u: &mut Unit| {
            for (song, preset) in [("Second", 2), ("First", 1)] {
                u.command("addSong", &fields(json!({ "songName": song })), None)?;
                let assigned = json!({
                    "songSlot": 1,
                    "songPresetSlot": 1,
                    "userPresetSlot": preset,
                    "footswitchLabel": "",
                    "footswitchColor": 9,
                    "footswitchColorInactive": 0,
                    "presetSceneSlot": 8,
                });
                u.command("assignSongPreset", &fields(assigned), None)?;
            }
            u.load_song(1, 1, true)
        };
        stage.device.run(load).unwrap();
        let now = again(&stage);
        assert_eq!(now["song"]["name"], "First");
        assert_eq!(now["next"]["name"], "Second");
        assert_eq!(now["next"]["note"]["tuning"], "Drop D");

        stage.device.run(|u| u.load_song(2, 1, true)).unwrap();
        let now = again(&stage);
        assert_eq!(now["song"]["name"], "Second");
        assert_eq!(now["note"]["tuning"], "Drop D");
        assert!(now["next"].is_null());

        let alone = Location {
            bank: Bank::User,
            slot: 3,
        };
        stage.device.run(move |u| u.load(alone, true)).unwrap();
        assert!(again(&stage)["song"].is_null());
        fs::remove_dir_all(stage.notes.parent().unwrap()).unwrap();
    }

    #[test]
    fn it_answers_a_browser_and_only_what_it_has() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || stage("served").listen(&listener));
        let ask = |line: &str| {
            let mut stream = TcpStream::connect(address).unwrap();
            write!(stream, "{line} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        };
        assert!(ask("GET /now").contains("\"preset\":\"E2E Rig\""));
        assert!(ask("GET /").contains("<!doctype html>"));
        assert!(ask("GET /../notes.json").starts_with("HTTP/1.1 404"));
        assert!(ask("POST /now").starts_with("HTTP/1.1 404"));
    }
}
