//! One open conversation with the unit.
//!
//! The unit drops a host that has sent nothing for 750 ms, and with it every reply still
//! on its way, so everything that waits here keeps sending heartbeats.

use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use crate::{
    Error, Result,
    message::{self, Bank, Event, SongPlace},
    protocol,
    transport::Transport,
    wire::{Reassembler, frame},
};

/// How long the unit has to hear nothing before it forgets a host and what it owed it.
pub const LAPSE: Duration = Duration::from_millis(850);

const HEARTBEAT: Duration = Duration::from_millis(250);
const READ: Duration = Duration::from_millis(10);
const ANSWER: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location {
    pub bank: Bank,
    pub slot: u32,
}

/// What the unit has said about itself, kept current by what it broadcasts.
#[derive(Default)]
pub struct State {
    pub firmware: Option<String>,
    pub user: Option<Vec<String>>,
    pub factory: Option<Vec<String>>,
    pub loaded: Option<Location>,
    /// The song it was loaded from, if it was.
    pub song: Option<SongPlace>,
    /// How many presets and scenes have loaded, on the unit itself too.
    pub loads: u64,
    pub name: String,
    pub dirty: Option<bool>,
    /// The last edit or load the unit refused, by its code.
    pub preset_error: Option<u64>,
}

pub struct Session {
    transport: Box<dyn Transport>,
    reassembler: Reassembler,
    written: Instant,
    /// Everything the unit says, by name, while someone is listening.
    heard: Option<Vec<(&'static str, Value)>>,
    pub state: State,
}

impl Session {
    pub fn open(transport: Box<dyn Transport>) -> Result<Self> {
        let mut session = Self {
            transport,
            reassembler: Reassembler::default(),
            written: Instant::now(),
            heard: None,
            state: State::default(),
        };
        session.send(&message::connect())?;
        session.wait("the connection request", |event, _| {
            // 1 is a connection the unit still holds open, which serves as well.
            matches!(event, Event::Connected | Event::ConnectionError(1)).then_some(())
        })?;
        for request in message::opening_requests() {
            session.send(&request)?;
            session.pump(Duration::from_millis(20))?;
        }
        session.send(&message::working_copy())?;
        // The preset has to be taken in here, or the next read would be given it as its own.
        let (mut playing, mut located) = (false, false);
        session.wait("the opening requests", |event, state| {
            playing |= matches!(event, Event::WorkingCopy(_));
            located |= matches!(event, Event::PresetLoaded { .. });
            let ready = playing
                && state.user.is_some()
                && state.factory.is_some()
                && located
                && state.dirty.is_some();
            ready.then_some(())
        })?;
        Ok(session)
    }

    pub fn last_write(&self) -> Instant {
        self.written
    }

    pub fn send(&mut self, body: &[u8]) -> Result<()> {
        for report in frame(body) {
            self.transport.write(&report)?;
        }
        self.written = Instant::now();
        Ok(())
    }

    /// Take in whatever arrives for `time`.
    pub fn pump(&mut self, time: Duration) -> Result<()> {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.next()?;
        }
        Ok(())
    }

    /// Take events in until `pick` finds what it wants in one, or in the state after it.
    pub fn wait<T>(
        &mut self,
        what: &'static str,
        mut pick: impl FnMut(&Event, &State) -> Option<T>,
    ) -> Result<T> {
        let end = Instant::now() + ANSWER;
        while Instant::now() < end {
            if let Some(event) = self.next()?
                && let Some(found) = pick(&event, &self.state)
            {
                return Ok(found);
            }
        }
        Err(Error::NoAnswer(what))
    }

    /// Send a request by name, and give back what its answer holds.
    pub fn ask(
        &mut self,
        request: &str,
        values: &Map<String, Value>,
        reply: &'static str,
    ) -> Result<Value> {
        self.send(&protocol::encode(request, values)?)?;
        let end = Instant::now() + ANSWER;
        while Instant::now() < end {
            if let Some(body) = self.receive()?
                && let Some((name, value)) = protocol::decode(&body)
                && name == reply
            {
                return Ok(value);
            }
        }
        Err(Error::NoAnswer(reply))
    }

    /// Keep what the unit says from here on, until [`Session::heard`].
    pub fn listen(&mut self) {
        self.heard = Some(Vec::new());
    }

    pub fn heard(&mut self) -> Vec<(&'static str, Value)> {
        self.heard.take().unwrap_or_default()
    }

    pub fn working_copy(&mut self) -> Result<Value> {
        self.send(&message::working_copy())?;
        self.wait("the preset being played", |event, _| match event {
            Event::WorkingCopy(preset) => Some(preset.clone()),
            _ => None,
        })
    }

    /// The exact JSON a user slot stores.
    pub fn stored_preset(&mut self, slot: u32) -> Result<Vec<u8>> {
        self.send(&message::stored_preset(slot))?;
        self.wait("the stored preset", |event, _| match event {
            Event::StoredPreset { slot: got, json } if *got == slot => Some(json.clone()),
            _ => None,
        })
    }

    /// Ask again which preset is loaded and whether it has unsaved edits.
    pub fn refresh(&mut self) -> Result<()> {
        self.send(&message::current_preset())?;
        self.wait("which preset is loaded", |event, _| {
            matches!(event, Event::PresetInfo { .. }).then_some(())
        })
    }

    pub fn scenes_discard_edits(&mut self) -> Result<bool> {
        self.send(&message::footswitch_settings())?;
        self.wait("the scene change setting", |event, _| match event {
            Event::ScenesDiscardEdits(discard) => Some(*discard),
            _ => None,
        })
    }

    fn next(&mut self) -> Result<Option<Event>> {
        Ok(self.receive()?.and_then(|body| Event::decode(&body)))
    }

    /// The next whole message, once the state has taken it in.
    fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        if self.written.elapsed() >= HEARTBEAT {
            self.send(&message::heartbeat())?;
        }
        let Some(report) = self.transport.read(READ)? else {
            return Ok(None);
        };
        let Some(body) = self.reassembler.push(&report) else {
            return Ok(None);
        };
        if let Some(event) = Event::decode(&body) {
            self.absorb(&event)?;
        }
        if let Some(heard) = &mut self.heard {
            heard.extend(protocol::decode(&body));
        }
        Ok(Some(body))
    }

    fn absorb(&mut self, event: &Event) -> Result<()> {
        let state = &mut self.state;
        match event {
            Event::ConnectionError(0) => return Err(Error::Closed),
            Event::Firmware(version) => state.firmware = Some(version.clone()),
            Event::PresetList(Bank::User, names) => state.user = Some(names.clone()),
            Event::PresetList(Bank::Factory, names) => state.factory = Some(names.clone()),
            Event::SceneLoaded(_) => state.loads += 1,
            Event::PresetLoaded { bank, slot, song } => {
                state.loaded = bank.map(|bank| Location { bank, slot: *slot });
                state.song = *song;
                state.loads += 1;
            }
            Event::PresetInfo { name, dirty } => {
                state.name.clone_from(name);
                state.dirty = Some(*dirty);
            }
            Event::PresetError(code) => state.preset_error = Some(*code),
            _ => {}
        }
        Ok(())
    }
}
