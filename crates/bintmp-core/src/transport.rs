//! The USB pipe under a session.

use std::{ffi::CStr, fs::File, time::Duration};

use hidapi::{HidApi, HidDevice};

use crate::{Error, Result, wire::Report};

const VENDOR: u16 = 0x1ed8;
/// The unit shows a second interface, 0x0047, which does not speak this protocol.
const PRODUCT: u16 = 0x0044;

/// Moves whole reports. A session is the only thing that reads what is in them.
pub trait Transport: Send {
    fn write(&mut self, report: &Report) -> Result<()>;
    /// The next report, or `None` when `timeout` passes without one.
    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>>;
}

pub struct Usb {
    device: HidDevice,
    /// Keeps a second bintmp out, where opening the unit does not.
    _lock: Option<File>,
}

impl Usb {
    /// Takes the unit for this process alone, until it is dropped.
    pub fn open() -> Result<Self> {
        let api = HidApi::new().map_err(usb)?;
        let unit = api
            .device_list()
            .find(|d| (d.vendor_id(), d.product_id()) == (VENDOR, PRODUCT))
            .ok_or(Error::NotFound)?;
        let lock = claim(unit.path())?;
        let device = unit.open_device(&api).map_err(usb)?;
        Ok(Self {
            device,
            _lock: lock,
        })
    }
}

/// macOS gives the unit to one process at a time by itself.
#[cfg(target_os = "macos")]
fn claim(_unit: &CStr) -> Result<Option<File>> {
    Ok(None)
}

/// Linux lets anyone open it, so take the lock that TMP Companion takes too.
#[cfg(target_os = "linux")]
fn claim(unit: &CStr) -> Result<Option<File>> {
    use std::{ffi::OsStr, io::ErrorKind, os::unix::ffi::OsStrExt};

    let path = OsStr::from_bytes(unit.to_bytes());
    let node = File::options().read(true).write(true).open(path);
    let node = node.map_err(|e| match e.kind() {
        ErrorKind::PermissionDenied => Error::NoPermission,
        _ => Error::Usb(e.to_string()),
    })?;
    lock(node)
}

/// hidapi shares the unit, and would open it beside an app that has it. Asking for it
/// alone first tells whether one does.
#[cfg(windows)]
fn claim(unit: &CStr) -> Result<Option<File>> {
    use std::os::windows::fs::OpenOptionsExt;

    const SHARING_VIOLATION: i32 = 32;

    let path = unit.to_string_lossy();
    let alone = File::options()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&*path);
    if alone.is_err_and(|e| e.raw_os_error() == Some(SHARING_VIOLATION)) {
        return Err(Error::Busy);
    }
    lock(File::create(std::env::temp_dir().join("bintmp.lock"))?)
}

#[cfg(not(target_os = "macos"))]
fn lock(file: File) -> Result<Option<File>> {
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Err(Error::Busy),
        Err(std::fs::TryLockError::Error(e)) => Err(Error::Usb(e.to_string())),
    }
}

impl Transport for Usb {
    fn write(&mut self, report: &Report) -> Result<()> {
        let mut bytes = [0; 64];
        bytes[1..].copy_from_slice(report);
        self.device.write(&bytes).map(drop).map_err(usb)
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let mut bytes = [0; 64];
        let len = self
            .device
            .read_timeout(&mut bytes, timeout.as_millis() as i32)
            .map_err(usb)?;
        Ok((len > 0).then(|| bytes[..len].to_vec()))
    }
}

fn usb(error: hidapi::HidError) -> Error {
    let message = error.to_string();
    let lower = message.to_lowercase();
    if lower.contains("e00002c5") {
        Error::Busy
    } else if lower.contains("e00002d6") {
        Error::NotReady
    } else {
        Error::Usb(message)
    }
}
