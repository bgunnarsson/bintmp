//! The unit's sound over USB, which lets a recorded guitar play through a preset.

use std::{
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use cpal::{
    ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig, SupportedStreamConfigRange,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

use crate::{Error, Result};

pub const RATE: u32 = 48_000;

const NAME: &str = "tone master pro";
const CHANNELS: u16 = 4;
/// What the preset makes of the guitar comes on USB 1 and 2.
const PRESET: [usize; 2] = [0, 1];
/// USB 3 is the instrument input. It comes from the unit, and with re-amping on goes to it.
const INSTRUMENT: usize = 2;
/// How much longer than the guitar is recorded, because sound takes time to come back.
const ROUND_TRIP: usize = RATE as usize / 10;
/// How long the sound may take to start, on top of the time it plays for.
const PATIENCE: Duration = Duration::from_secs(5);

/// The unit as a sound card.
pub trait Audio: Send + Sync {
    /// Play a guitar in one channel, and give back what the unit made of it, as the left
    /// and right samples in turn. It takes as long as the guitar does.
    fn play(&self, guitar: &[f32]) -> Result<Vec<f32>>;

    /// Record the guitar in the instrument input as it comes in, before the preset, in one
    /// channel. The unit sends it only while re-amping is off.
    fn record(&self, samples: usize) -> Result<Vec<f32>>;
}

pub struct UsbAudio;

impl Audio for UsbAudio {
    fn play(&self, guitar: &[f32]) -> Result<Vec<f32>> {
        listen(guitar.len() + ROUND_TRIP, &PRESET, Some(guitar))
    }

    fn record(&self, samples: usize) -> Result<Vec<f32>> {
        listen(samples, &[INSTRUMENT], None)
    }
}

/// Record `wanted` samples of some channels, while a guitar plays into the unit.
fn listen(wanted: usize, channels: &'static [usize], guitar: Option<&[f32]>) -> Result<Vec<f32>> {
    let host = cpal::default_host();
    let named = |device: &cpal::Device| {
        device
            .description()
            .is_ok_and(|d| d.name().to_lowercase().contains(NAME))
    };
    let devices: Vec<_> = host.devices().map_err(sound)?.filter(named).collect();
    let input = devices.iter().find_map(|device| {
        let format = best(device.supported_input_configs().ok()?)?;
        Some((device, format))
    });
    let output = devices.iter().find_map(|device| {
        let format = best(device.supported_output_configs().ok()?)?;
        Some((device, format))
    });
    let (Some(input), Some(output)) = (input, output) else {
        return Err(Error::Sound(format!(
            "the computer does not offer the Tone Master Pro with {CHANNELS} channels in and out at {RATE} Hz. Check its format in the computer's sound settings"
        )));
    };

    let wanted = wanted * channels.len();
    let heard = Arc::new(Mutex::new(Vec::with_capacity(wanted)));
    let failed = Arc::new(Mutex::new(None));
    let recording = match input.1 {
        SampleFormat::F32 => record::<f32>(input.0, wanted, channels, &heard, &failed),
        SampleFormat::I32 => record::<i32>(input.0, wanted, channels, &heard, &failed),
        _ => record::<i16>(input.0, wanted, channels, &heard, &failed),
    }?;
    let playing = guitar
        .map(|guitar| match output.1 {
            SampleFormat::F32 => send::<f32>(output.0, guitar.to_vec(), &failed),
            SampleFormat::I32 => send::<i32>(output.0, guitar.to_vec(), &failed),
            _ => send::<i16>(output.0, guitar.to_vec(), &failed),
        })
        .transpose()?;
    recording.play().map_err(sound)?;
    if let Some(playing) = &playing {
        playing.play().map_err(sound)?;
    }

    let frames = wanted / channels.len();
    let length = Duration::from_secs_f64(frames as f64 / f64::from(RATE));
    let end = Instant::now() + length + PATIENCE;
    while lock(&heard).len() < wanted {
        if let Some(error) = lock(&failed).take() {
            return Err(sound(error));
        }
        if Instant::now() > end {
            return Err(Error::Sound("the unit sent no sound in time".into()));
        }
        thread::sleep(Duration::from_millis(20));
    }
    drop((playing, recording));
    Ok(std::mem::take(&mut *lock(&heard)))
}

/// The format to use, of those that fit the unit's channels one to one.
fn best(formats: impl Iterator<Item = SupportedStreamConfigRange>) -> Option<SampleFormat> {
    let fits: Vec<_> = formats
        .filter(|f| {
            f.channels() == CHANNELS && (f.min_sample_rate()..=f.max_sample_rate()).contains(&RATE)
        })
        .map(|f| f.sample_format())
        .collect();
    [SampleFormat::F32, SampleFormat::I32, SampleFormat::I16]
        .into_iter()
        .find(|format| fits.contains(format))
}

fn record<T: SizedSample>(
    device: &cpal::Device,
    wanted: usize,
    channels: &'static [usize],
    heard: &Arc<Mutex<Vec<f32>>>,
    failed: &Arc<Mutex<Option<cpal::Error>>>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let heard = heard.clone();
    let take = move |samples: &[T], _: &_| {
        let mut heard = lock(&heard);
        for frame in samples.chunks_exact(CHANNELS.into()) {
            if heard.len() < wanted {
                heard.extend(channels.iter().map(|c| f32::from_sample_(frame[*c])));
            }
        }
    };
    device
        .build_input_stream(config(), take, on_error(failed), Some(PATIENCE))
        .map_err(sound)
}

fn send<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    guitar: Vec<f32>,
    failed: &Arc<Mutex<Option<cpal::Error>>>,
) -> Result<cpal::Stream> {
    let mut guitar = guitar.into_iter();
    let give = move |samples: &mut [T], _: &_| {
        for frame in samples.chunks_exact_mut(CHANNELS.into()) {
            frame.fill(T::from_sample_(0.0));
            frame[INSTRUMENT] = T::from_sample_(guitar.next().unwrap_or_default());
        }
    };
    device
        .build_output_stream(config(), give, on_error(failed), Some(PATIENCE))
        .map_err(sound)
}

fn config() -> StreamConfig {
    StreamConfig {
        channels: CHANNELS,
        sample_rate: RATE,
        buffer_size: cpal::BufferSize::Default,
    }
}

fn on_error(failed: &Arc<Mutex<Option<cpal::Error>>>) -> impl FnMut(cpal::Error) + Send + 'static {
    let failed = failed.clone();
    move |error| {
        // The sound still plays without a real-time thread. A gap in it is reported apart.
        if error.kind() != ErrorKind::RealtimeDenied {
            lock(&failed).get_or_insert(error);
        }
    }
}

fn lock<T>(shared: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn sound(error: cpal::Error) -> Error {
    Error::Sound(error.to_string())
}
