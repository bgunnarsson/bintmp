#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("No Tone Master Pro found over USB. Check that it is on and plugged in.")]
    NotFound,
    #[error(
        "Another app is holding the Tone Master Pro. Quit Fender's Pro Control (or TMP Companion) and try again."
    )]
    Busy,
    #[error(
        "Linux does not let you use the Tone Master Pro yet. It needs a rule, once: https://github.com/bgunnarsson/bintmp/blob/main/docs/clients.md#on-linux"
    )]
    NoPermission,
    #[error("The Tone Master Pro is still starting up. Try again in about 20 seconds.")]
    NotReady,
    #[error("USB: {0}")]
    Usb(String),
    #[error("MIDI: {0}")]
    Midi(String),
    #[error("Sound: {0}.")]
    Sound(String),
    #[error("The Tone Master Pro closed the connection.")]
    Closed,
    #[error("The Tone Master Pro did not answer: {0}.")]
    NoAnswer(&'static str),
    #[error("The Tone Master Pro refused it: {0}")]
    Refused(String),
    /// The request was wrong, and nothing was sent.
    #[error("{0}")]
    Invalid(String),
    /// Something was sent, and what the unit holds now is not what was asked for.
    #[error("{0}")]
    Unproven(String),
    #[error("File: {0}")]
    File(#[from] std::io::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

pub(crate) fn invalid<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Invalid(message.into()))
}
