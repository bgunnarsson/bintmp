//! How loud a preset's scenes are, measured by playing a recorded guitar through them.

use std::{thread, time::Duration};

use ebur128::{EbuR128, Mode};
use serde::Serialize;
use serde_json::{Map, json};

use super::{Change, Unit};
use crate::{
    Error, Result,
    audio::{Audio, RATE},
    invalid,
    message::{BASE_SCENE, Bank},
    preset::{Landing, Preset},
    protocol,
    session::Location,
};

/// The preset level while it is measured, so that what the unit plays stays quiet.
const QUIET: f64 = 0.1;

/// What is recorded after the guitar stops, for delays and reverbs to ring out.
const TAIL: usize = RATE as usize * 4 / 5;

/// The least that loudness moves while a guitar plays, in LU. When the guitar does not
/// reach the preset, what comes back is its noise, which holds still.
const MOVES: f64 = 0.4;

/// Which recorded guitar plays, in one channel.
#[derive(Debug, Clone, PartialEq)]
pub enum Guitar {
    /// Synthetic and six seconds long, like the next.
    SingleCoil,
    Humbucker,
    /// The user's own.
    Own(Vec<f32>),
}

impl Guitar {
    /// The same guitar turned down, which shows what a weaker one gets from the preset.
    pub fn quieter(self, db: f64) -> Self {
        let gain = 10_f64.powf(-db / 20.0) as f32;
        Self::Own(self.samples().iter().map(|sample| sample * gain).collect())
    }

    pub fn samples(&self) -> Vec<f32> {
        const HEADER: usize = 44;
        let file: &[u8] = match self {
            Self::Own(samples) => return samples.clone(),
            Self::SingleCoil => include_bytes!("../../data/guitar-singlecoil.wav"),
            Self::Humbucker => include_bytes!("../../data/guitar-humbucker.wav"),
        };
        file[HEADER..]
            .as_chunks()
            .0
            .iter()
            .map(|sample| f32::from(i16::from_le_bytes(*sample)) / 32768.0)
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Loudness {
    /// Integrated loudness at the preset's own level.
    pub lufs: f64,
    pub peak_dbfs: f64,
}

/// A stored preset that was measured.
#[derive(Debug, Clone)]
pub struct Measured {
    pub slot: u32,
    pub name: String,
    /// The base scene first.
    pub scenes: Vec<String>,
    /// One for each scene, or why there is none.
    pub loudness: Result<Vec<Loudness>, String>,
}

/// A scene that was brought to a loudness, or as near as it goes.
#[derive(Debug, Clone)]
pub struct Matched {
    pub scene: u32,
    pub wanted: f64,
    pub before: Loudness,
    pub after: Loudness,
    pub changes: Vec<Change>,
    pub held_back: Option<Limit>,
}

/// What keeps a scene from getting louder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// The amp's output level is all the way up.
    Amp,
    /// The peaks would clip.
    Peak,
}

/// What every amp calls its output level. It goes from 0 to 1 and does not change the
/// tone, and half of it is 6 dB less.
const OUTPUT: &str = "outputLevel";

/// How near is near enough, in LU.
const CLOSE: f64 = 0.3;

/// How often a scene is turned up or down. A compressor or a limiter after the amp takes
/// more than one.
const ROUNDS: usize = 4;

/// The highest that peaks may get, in dBFS.
const HEADROOM: f64 = -1.0;

impl Unit {
    /// Measure scenes one after another, about two seconds more than the guitar each, and put the scene and
    /// the preset level back.
    pub fn measure(&mut self, scenes: &[u32], guitar: &Guitar) -> Result<Vec<Loudness>> {
        let before = self.playing()?;
        let count = before.scenes().len();
        if scenes
            .iter()
            .any(|s| *s != BASE_SCENE && *s as usize >= count)
        {
            return invalid(format!("This preset has {count} scenes."));
        }
        let Some(level) = before.level().filter(|level| *level > 0.0) else {
            return invalid("The preset level is 0, so there is nothing to hear.");
        };
        if self.scenes_discard_edits()? {
            self.keep_edits(false)?;
        }
        let loaded = self.session()?.state.loaded;

        let mut guitar = guitar.samples();
        guitar.resize(guitar.len() + TAIL, 0.0);
        let mut measured = Vec::new();
        let mut outcome = Ok(());
        for scene in scenes {
            match self.measure_scene(*scene, level, loaded, &guitar) {
                Ok(loudness) => measured.push(loudness),
                Err(error) => {
                    outcome = Err(error);
                    break;
                }
            }
        }
        if matches!(
            outcome,
            Err(Error::Closed | Error::Usb(_) | Error::NoAnswer(_))
        ) {
            self.release();
        }
        self.put_back(before.scene(), level, loaded)?;
        outcome.map(|()| measured)
    }

    /// Measure every scene of stored presets, one preset after another, and load the one
    /// that was playing again. A preset that cannot be measured says why in its place.
    pub fn measure_slots(&mut self, slots: &[u32], guitar: &Guitar) -> Result<Vec<Measured>> {
        self.keep_edits(false)?;
        let scene = self.playing()?.scene();
        let loaded = self.session()?.state.loaded;
        let mut measured = Vec::new();
        let mut outcome = Ok(());
        for slot in slots {
            match self.measure_slot(*slot, guitar) {
                Ok(preset) => measured.push(preset),
                Err(error) => {
                    outcome = Err(error);
                    break;
                }
            }
        }
        // Measuring counts as an edit, and there is nothing in it to keep.
        let back = match loaded {
            Some(loaded) => self
                .load(loaded, true)
                .and_then(|_| self.load_scene(scene, true)),
            None => self.playing(),
        };
        outcome?;
        back?;
        Ok(measured)
    }

    fn measure_slot(&mut self, slot: u32, guitar: &Guitar) -> Result<Measured> {
        let target = Location {
            bank: Bank::User,
            slot,
        };
        let preset = self.load(target, true)?;
        let names = preset.scenes();
        let scenes: Vec<u32> = [BASE_SCENE]
            .into_iter()
            .chain(0..names.len() as u32)
            .collect();
        let loudness = match self.measure(&scenes, guitar) {
            Ok(loudness) => Ok(loudness),
            Err(why @ (Error::Sound(_) | Error::Invalid(_))) => Err(why.to_string()),
            Err(error) => return Err(error),
        };
        Ok(Measured {
            slot,
            name: preset.name().to_owned(),
            scenes: ["base"]
                .iter()
                .chain(&names)
                .map(|name| (*name).to_owned())
                .collect(),
            loudness,
        })
    }

    /// Bring scenes to a loudness with the output level of the amps that play in them,
    /// measuring until they are there. Nothing is saved.
    pub fn match_loudness(
        &mut self,
        mut targets: Vec<(u32, f64)>,
        guitar: &Guitar,
    ) -> Result<Vec<Matched>> {
        if self.scenes_discard_edits()? {
            return invalid(
                "The unit is set to throw unsaved edits away when the scene changes, which would undo this. Change that setting first.",
            );
        }
        if targets
            .iter()
            .any(|(_, lufs)| !(-60.0..=0.0).contains(lufs))
        {
            return invalid("A loudness goes from -60 to 0 LUFS.");
        }
        let at = self.playing()?.scene();
        // The base scene first, because scenes can follow its settings.
        targets.sort_by_key(|(scene, _)| *scene != BASE_SCENE);
        let mut matched = Vec::new();
        for (scene, lufs) in targets {
            match self.match_scene(scene, lufs, guitar) {
                Ok(scene) => matched.push(scene),
                Err(error) => {
                    self.load_scene(at, true)?;
                    return Err(error);
                }
            }
        }
        self.load_scene(at, true)?;
        Ok(matched)
    }

    fn match_scene(&mut self, scene: u32, wanted: f64, guitar: &Guitar) -> Result<Matched> {
        let before = self.measure(&[scene], guitar)?[0];
        let playing = self.load_scene(scene, true)?;
        let amps = amps(&playing);
        if amps.is_empty() {
            return invalid(format!(
                "No amp with an output level plays in {}.",
                playing.scene_name()
            ));
        }
        let started = amps.clone();
        let mut levels = amps;
        let mut after = before;
        let mut held_back = None;
        for _ in 0..ROUNDS {
            let short = wanted - after.lufs;
            if short.abs() <= CLOSE {
                held_back = None;
                break;
            }
            let loudest = levels.iter().map(|(_, level)| *level).fold(0.0, f64::max);
            let (gain, limit) = step(short, after.peak_dbfs, loudest);
            held_back = limit;
            if gain.abs() < 0.05 {
                break;
            }
            for (_, level) in &mut levels {
                *level = (*level * 10_f64.powf(gain / 20.0)).min(1.0);
            }
            self.set_amps(scene, &levels)?;
            after = self.measure(&[scene], guitar)?[0];
        }
        let changes = started
            .into_iter()
            .zip(levels)
            .filter(|((_, before), (_, after))| before != after)
            .map(|((block, before), (_, after))| Change {
                block,
                parameter: OUTPUT.into(),
                before: before.into(),
                after: after.into(),
            })
            .collect();
        Ok(Matched {
            scene,
            wanted,
            before,
            after,
            changes,
            held_back,
        })
    }

    fn set_amps(&mut self, scene: u32, levels: &[(String, f64)]) -> Result<()> {
        let playing = self.load_scene(scene, true)?;
        for (address, _) in levels {
            let block = playing.block(address)?;
            if scene != BASE_SCENE && playing.landing(&block, OUTPUT) != Landing::Scene {
                self.edit_in_scene(address)?;
            }
        }
        let wanted = levels
            .iter()
            .map(|(address, level)| (address.clone(), OUTPUT.to_owned(), json!(level)))
            .collect();
        self.set(wanted)?;
        Ok(())
    }

    fn measure_scene(
        &mut self,
        scene: u32,
        level: f64,
        loaded: Option<Location>,
        guitar: &[f32],
    ) -> Result<Loudness> {
        let quiet = level.min(QUIET);
        self.load_scene(scene, true)?;
        if self.session()?.state.loaded != loaded {
            return invalid("Another preset was loaded while this one was measured.");
        }
        self.set_level(quiet)?;
        // Once for each scene: what is recorded later on the same one reads lower.
        self.reamp(true)?;
        let guitar = guitar.to_vec();
        let heard = self.with_audio(move |audio| audio.play(&guitar));
        self.reamp(false)?;
        read(&heard?, 20.0 * (level / quiet).log10())
    }

    /// Play or record, and keep the connection alive meanwhile.
    pub(super) fn with_audio(
        &mut self,
        work: impl FnOnce(&dyn Audio) -> Result<Vec<f32>> + Send,
    ) -> Result<Vec<f32>> {
        let audio = self.audio.clone();
        thread::scope(|scope| {
            let working = scope.spawn(move || work(&*audio));
            while !working.is_finished() {
                self.session()?.pump(Duration::from_millis(20))?;
            }
            working
                .join()
                .unwrap_or_else(|_| Err(Error::Sound("it stopped halfway".into())))
        })
    }

    /// Take the instrument input from the computer, or from the guitar again.
    pub(super) fn reamp(&mut self, on: bool) -> Result<()> {
        let values = Map::from_iter([("value".to_owned(), json!(on))]);
        let sent = protocol::encode("reampModeActive", &values)?;
        let session = self.session()?;
        session.send(&sent)?;
        // The unit repeats the setting whether or not it took. The mixer knows.
        let now = session.ask("reAmpModeRequest", &Map::new(), "reAmpModeChanged")?;
        if now["isActive"] != on {
            return Err(Error::Unproven(format!(
                "Re-amping did not turn {}.",
                if on { "on" } else { "off" }
            )));
        }
        Ok(())
    }

    fn put_back(&mut self, scene: u32, level: f64, loaded: Option<Location>) -> Result<()> {
        let mut off = self.reamp(false);
        if off.is_err() {
            self.release();
            off = self.reamp(false);
        }
        let restored = self.restore(scene, level, loaded);
        if restored.is_err() {
            let reason = "Measuring may have left the preset at a low level.";
            self.spoiled.push((loaded, reason.to_owned()));
        }
        if let Err(error) = off {
            return Err(Error::Unproven(format!(
                "The unit may still take its sound from the computer, which leaves the guitar silent. Restart the unit. ({error})"
            )));
        }
        if let Err(error) = restored {
            return Err(Error::Unproven(format!(
                "The scene and the preset level may not be what they were. Load the preset again before saving. ({error})"
            )));
        }
        Ok(())
    }

    fn restore(&mut self, scene: u32, level: f64, loaded: Option<Location>) -> Result<()> {
        self.session()?.refresh()?;
        if self.session()?.state.loaded != loaded {
            // Someone loaded another preset, which is not this one's to change.
            return Ok(());
        }
        self.load_scene(scene, true)?;
        self.set_level(level)?;
        Ok(())
    }
}

/// The amps that play, by address, and their output levels.
fn amps(playing: &Preset) -> Vec<(String, f64)> {
    let blocks = playing.blocks().into_iter();
    blocks
        .filter(|b| b.parameters.get("bypass") != Some(&json!(true)))
        .filter_map(|b| {
            let level = b.parameters.get(OUTPUT)?.as_f64()?;
            Some((format!("{}/{}", b.group, b.node), level))
        })
        .filter(|(_, level)| *level > 0.0)
        .collect()
}

/// How many dB to turn amps up that are `short` of a loudness, and what stops them from
/// going all the way.
fn step(short: f64, peak: f64, loudest: f64) -> (f64, Option<Limit>) {
    let room = [
        (-20.0 * loudest.log10(), Limit::Amp),
        ((HEADROOM - peak).max(0.0), Limit::Peak),
    ];
    let (most, limit) = if room[0].0 < room[1].0 {
        room[0]
    } else {
        room[1]
    };
    if short > most {
        (most, Some(limit))
    } else {
        (short, None)
    }
}

/// How loud a recording is, once `quieter` dB are added back.
fn read(stereo: &[f32], quieter: f64) -> Result<Loudness> {
    let step = RATE as usize / 5 * 2;
    let mut meter = EbuR128::new(2, RATE, Mode::I | Mode::SAMPLE_PEAK).map_err(meter_error)?;
    let mut moments = Vec::new();
    for (i, chunk) in stereo.chunks(step).enumerate() {
        meter.add_frames_f32(chunk).map_err(meter_error)?;
        let moment = meter.loudness_momentary().map_err(meter_error)?;
        // From half a second in, until the guitar stops.
        if i >= 3 && (i + 1) * step <= stereo.len().saturating_sub(TAIL * 2) && moment.is_finite() {
            moments.push(moment);
        }
    }
    let left = meter.sample_peak(0).map_err(meter_error)?;
    let peak = left.max(meter.sample_peak(1).map_err(meter_error)?);
    let lufs = meter.loudness_global().map_err(meter_error)?;
    if peak == 0.0 {
        return Err(Error::Sound(
            "only silence came back. On a Mac, let the app that runs bintmp use the microphone, in System Settings under Privacy & Security. Otherwise, look for an amp turned down to 0, or a mute on USB 1/2 or a solo elsewhere in the unit's mixer".into(),
        ));
    }
    let most = moments.iter().copied().fold(f64::MIN, f64::max);
    let least = moments.iter().copied().fold(f64::MAX, f64::min);
    if !lufs.is_finite() || most - least < MOVES {
        return Err(Error::Sound(
            "the guitar did not reach the preset, and only its noise came back. A preset for the mic/line input cannot be measured".into(),
        ));
    }
    Ok(Loudness {
        lufs: lufs + quieter,
        peak_dbfs: 20.0 * peak.log10() + quieter,
    })
}

fn meter_error(error: ebur128::Error) -> Error {
    Error::Sound(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amplitude: impl Fn(usize) -> f32) -> Vec<f32> {
        (0..RATE as usize * 6)
            .flat_map(|i| {
                let turns = 997.0 * i as f64 / f64::from(RATE);
                let sample = (turns * std::f64::consts::TAU).sin() as f32 * amplitude(i);
                [sample, sample]
            })
            .collect()
    }

    #[test]
    fn a_tone_reads_as_the_standard_says() {
        // 997 Hz at -20 dBFS in both channels is -20 LUFS, and a pause is not counted.
        let pauses = |i: usize| if i % 96_000 < 72_000 { 0.1 } else { 0.0001 };
        let read = read(&tone(pauses), 0.0).unwrap();
        assert!((read.peak_dbfs + 20.0).abs() < 0.1, "{read:?}");
        assert!((-21.0..-19.9).contains(&read.lufs), "{read:?}");
    }

    #[test]
    fn an_amp_is_turned_up_only_as_far_as_it_and_the_peaks_allow() {
        assert_eq!(step(-4.0, -0.5, 1.0), (-4.0, None));
        assert_eq!(step(3.0, -10.0, 0.5), (3.0, None));
        assert_eq!(step(3.0, -2.0, 0.1), (1.0, Some(Limit::Peak)));
        let (gain, limit) = step(9.0, -20.0, 0.5);
        assert!((gain - 6.02).abs() < 0.01);
        assert_eq!(limit, Some(Limit::Amp));
    }

    #[test]
    fn silence_and_a_steady_noise_are_not_measured() {
        assert!(matches!(read(&tone(|_| 0.0), 0.0), Err(Error::Sound(m)) if m.contains("silence")));
        assert!(matches!(read(&tone(|_| 0.01), 0.0), Err(Error::Sound(m)) if m.contains("noise")));
    }
}
