//! The USB pipe under a session.

use std::time::Duration;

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

pub struct Usb(HidDevice);

impl Usb {
    /// Takes the unit for this process alone, until it is dropped.
    pub fn open() -> Result<Self> {
        let api = HidApi::new().map_err(usb)?;
        if !api
            .device_list()
            .any(|d| (d.vendor_id(), d.product_id()) == (VENDOR, PRODUCT))
        {
            return Err(Error::NotFound);
        }
        api.open(VENDOR, PRODUCT).map(Self).map_err(usb)
    }
}

impl Transport for Usb {
    fn write(&mut self, report: &Report) -> Result<()> {
        let mut bytes = [0; 64];
        bytes[1..].copy_from_slice(report);
        self.0.write(&bytes).map(drop).map_err(usb)
    }

    fn read(&mut self, timeout: Duration) -> Result<Option<Vec<u8>>> {
        let mut bytes = [0; 64];
        let len = self
            .0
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
