//! Talks to a Fender Tone Master Pro over USB: the wire protocol, the session it needs
//! kept alive, and what a preset holds.

pub mod audio;
pub mod catalog;
pub mod commands;
pub mod compare;
pub mod device;
pub mod error;
pub mod guitars;
pub mod message;
pub mod midi;
pub mod preset;
pub mod protocol;
pub mod session;
pub mod sim;
pub mod transport;
pub mod wire;

pub use device::Device;
pub(crate) use error::invalid;
pub use error::{Error, Result};
