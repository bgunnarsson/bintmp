//! Recording the guitar in the unit's input, to measure presets with it later.

use super::Unit;
use crate::{Error, Result, audio::RATE, invalid};

/// How long a recording can take, in seconds. A shorter one says too little about
/// loudness, and a longer one is played again for every scene.
pub const SECONDS: std::ops::RangeInclusive<u32> = 4..=30;

/// The least that has to be left once the silence around the playing is gone.
const LEAST: usize = RATE as usize * 3;

/// Quieter than this, about -46 dBFS, is not someone playing.
const PLAYING: f32 = 0.005;

/// What is kept before the first note, so that its attack is whole.
const LEAD_IN: usize = RATE as usize / 50;

impl Unit {
    /// Record the guitar before the preset, and cut the silence at either end.
    pub fn record_guitar(&mut self, seconds: u32) -> Result<Vec<f32>> {
        if !SECONDS.contains(&seconds) {
            return invalid(format!(
                "A recording takes {} to {} seconds.",
                SECONDS.start(),
                SECONDS.end()
            ));
        }
        // The unit does not send its input while it takes that from the computer.
        self.reamp(false)?;
        let samples = (seconds * RATE) as usize;
        trim(self.with_audio(move |audio| audio.record(samples))?)
    }
}

fn trim(mut heard: Vec<f32>) -> Result<Vec<f32>> {
    if heard.iter().all(|sample| *sample == 0.0) {
        return Err(Error::Sound(
            "only silence came back. On a Mac, let the app that runs bintmp use the microphone, in System Settings under Privacy & Security. Otherwise, check that the guitar is in the instrument input and turned up".into(),
        ));
    }
    let played = |sample: &f32| sample.abs() > PLAYING;
    let (Some(first), Some(last)) = (
        heard.iter().position(played),
        heard.iter().rposition(played),
    ) else {
        return Err(Error::Sound(
            "nobody played, or the guitar is turned down".into(),
        ));
    };
    heard.truncate(last + 1);
    heard.drain(..first.saturating_sub(LEAD_IN));
    if heard.len() < LEAST {
        return Err(Error::Sound(
            "there are less than 3 seconds of playing in it. Record again, and play all the way through".into(),
        ));
    }
    Ok(heard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_silence_around_the_playing_is_cut() {
        let second = RATE as usize;
        let mut heard = vec![0.0001; second];
        heard.extend(vec![0.3; second * 4]);
        heard.extend(vec![0.0001; second * 2]);
        assert_eq!(trim(heard).unwrap().len(), second * 4 + LEAD_IN);
    }

    #[test]
    fn silence_hiss_and_a_single_note_are_no_recording() {
        let second = RATE as usize;
        for (heard, why) in [
            (vec![0.0; second * 5], "only silence"),
            (vec![0.0001; second * 5], "nobody played"),
            (
                [vec![0.3; second], vec![0.0; second * 4]].concat(),
                "less than 3",
            ),
        ] {
            assert!(matches!(trim(heard), Err(Error::Sound(m)) if m.contains(why)));
        }
    }
}
