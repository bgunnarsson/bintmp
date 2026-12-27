//! The user's own guitars, recorded once and kept as WAV files.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{Error, Result, audio::RATE, invalid};

const HEADER: usize = 44;

/// The folder they are in.
#[derive(Debug, Clone)]
pub struct Guitars(PathBuf);

impl Guitars {
    pub fn new(folder: PathBuf) -> Self {
        Self(folder)
    }

    /// Their names, in alphabetical order.
    pub fn list(&self) -> Result<Vec<String>> {
        let mut names = Vec::new();
        if self.0.exists() {
            for entry in fs::read_dir(&self.0)? {
                let path = entry?.path();
                if path.extension().is_some_and(|e| e == "wav") {
                    names.extend(path.file_stem().map(|n| n.to_string_lossy().into_owned()));
                }
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn path(&self, name: &str) -> Result<PathBuf> {
        let name = name.trim();
        let plain = |c: char| c.is_alphanumeric() || " -_".contains(c);
        if name.is_empty() || !name.chars().all(plain) {
            return invalid("A guitar's name takes letters, numbers, spaces, - and _.");
        }
        Ok(self.0.join(format!("{name}.wav")))
    }

    pub fn read(&self, name: &str) -> Result<Vec<f32>> {
        let path = self.path(name)?;
        if !path.exists() {
            let names = self.list()?;
            return invalid(if names.is_empty() {
                format!("There is no recording of {name}. Make one with record_guitar.")
            } else {
                format!(
                    "There is no recording of {name}. There are: {}.",
                    names.join(", ")
                )
            });
        }
        samples(&fs::read(&path)?).ok_or_else(|| {
            Error::Invalid(format!(
                "{} is not a recording that bintmp made.",
                path.display()
            ))
        })
    }

    /// Keep a recording. One of the same name is only written over when told to.
    pub fn write(&self, name: &str, samples: &[f32], replace: bool) -> Result<PathBuf> {
        let path = self.path(name)?;
        if !replace {
            self.refuse_taken(name)?;
        }
        fs::create_dir_all(&self.0)?;
        replace_file(&path, &wav(samples))?;
        Ok(path)
    }

    pub fn refuse_taken(&self, name: &str) -> Result<()> {
        if self.path(name)?.exists() {
            return invalid(format!(
                "There is a recording of {name} already. Pick another name, or say to replace it."
            ));
        }
        Ok(())
    }
}

/// Write a file whole, so that one cut short does not take the place of the old one.
pub fn replace_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let part = path.with_extension("part");
    fs::write(&part, bytes)?;
    fs::rename(&part, path)?;
    Ok(())
}

/// The start of a WAV file with one channel of 32-bit floats.
fn header(bytes: u32) -> Vec<u8> {
    let mut header = Vec::with_capacity(HEADER);
    header.extend(b"RIFF");
    header.extend((bytes + 36).to_le_bytes());
    header.extend(b"WAVEfmt ");
    header.extend(16_u32.to_le_bytes());
    header.extend(3_u16.to_le_bytes());
    header.extend(1_u16.to_le_bytes());
    header.extend(RATE.to_le_bytes());
    header.extend((RATE * 4).to_le_bytes());
    header.extend(4_u16.to_le_bytes());
    header.extend(32_u16.to_le_bytes());
    header.extend(b"data");
    header.extend(bytes.to_le_bytes());
    header
}

fn wav(samples: &[f32]) -> Vec<u8> {
    let mut file = header(samples.len() as u32 * 4);
    file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    file
}

fn samples(file: &[u8]) -> Option<Vec<f32>> {
    let (start, data) = file.split_at_checked(HEADER)?;
    if start != header(data.len() as u32) {
        return None;
    }
    let samples = data.as_chunks().0.iter().map(|s| f32::from_le_bytes(*s));
    Some(samples.collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_reads_back_and_anything_else_does_not() {
        let guitar = [0.0, 0.5, -1.0];
        let file = wav(&guitar);
        assert_eq!(samples(&file).unwrap(), guitar);
        assert!(samples(&file[..HEADER + 4]).is_none());
        assert!(samples(b"RIFF").is_none());
    }

    #[test]
    fn a_name_stays_in_the_folder() {
        let guitars = Guitars::new("/guitars".into());
        assert!(guitars.path("KKV drop D").is_ok());
        for name in ["", "../other", "a/b", "C:\\x", "a.b"] {
            assert!(guitars.path(name).is_err(), "{name}");
        }
    }
}
