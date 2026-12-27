//! `bintmp` serves the Tone Master Pro over MCP on stdin and stdout.

mod check;
mod notes;
mod server;
mod sheet;
mod stage;

use std::path::PathBuf;

use anyhow::{Context, bail};
use bintmp_core::{Device, audio::UsbAudio, message::Bank, sim::Simulator, transport::Usb};
use rmcp::ServiceExt;

use crate::{
    server::{Folders, Server, bank_name, describe},
    stage::Stage,
};

const USAGE: &str = "\
bintmp              serve the Tone Master Pro over MCP on stdin and stdout
bintmp --simulate   the same, for a unit that is not there
bintmp check        connect, print what the unit says, and change nothing
bintmp stage        show what the unit plays on a page, for a screen on stage
    --lan           let other devices on the network see it, like a tablet
    --port 8128     serve it on another port
    --simulate      show a unit that is not there
bintmp --version    print the version";

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let data = dirs::home_dir()
        .context("There is no home folder to keep backups in.")?
        .join(".local/share/bintmp");
    let usb = |backups| Device::new(|| Ok(Box::new(Usb::open()?)), UsbAudio, backups);

    let server = match args[..] {
        [] => {
            let folders = Folders::new(&data, false);
            Server::new(usb(folders.backups.clone()), folders, false)
        }
        ["--simulate"] => {
            let folders = Folders::new(&data, true);
            Server::new(simulated(folders.backups.clone()), folders, true)
        }
        ["stage", ref options @ ..] => {
            let (mut lan, mut port, mut simulate) = (false, stage::PORT, false);
            let mut options = options.iter();
            while let Some(option) = options.next() {
                match *option {
                    "--lan" => lan = true,
                    "--simulate" => simulate = true,
                    "--port" => {
                        let given = options.next().and_then(|port| port.parse().ok());
                        port = given.context("--port takes a number up to 65535.")?;
                    }
                    _ => bail!("{USAGE}"),
                }
            }
            let folders = Folders::new(&data, simulate);
            let device = if simulate {
                simulated(folders.backups)
            } else {
                usb(folders.backups)
            };
            return Stage::new(device, folders.notes).serve(lan, port);
        }
        ["check"] => return check(&usb(data.join("backups"))),
        ["--help" | "-h"] => {
            println!("{USAGE}");
            return Ok(());
        }
        ["--version" | "-V"] => {
            println!("bintmp {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => bail!("{USAGE}"),
    };
    server
        .serve(rmcp::transport::stdio())
        .await?
        .waiting()
        .await?;
    Ok(())
}

fn simulated(backups: PathBuf) -> Device {
    let simulator = Simulator::default();
    let audio = simulator.audio();
    Device::new(move || simulator.connect(), audio, backups)
}

fn check(device: &Device) -> anyhow::Result<()> {
    device.run(|unit| {
        let state = unit.state()?;
        println!(
            "firmware  {}",
            state.firmware.as_deref().unwrap_or("unknown")
        );
        if let Some(loaded) = state.loaded {
            println!("loaded    {} {}", bank_name(loaded.bank), loaded.slot);
        }
        println!("unsaved   {}", state.dirty == Some(true));
        for bank in [Bank::User, Bank::Factory] {
            let slots = unit.list(bank)?.len();
            println!("{:<9} {slots} slots", bank_name(bank));
        }
        println!("scenes discard edits  {}", unit.scenes_discard_edits()?);
        println!("{}", describe(&unit.playing()?));
        Ok(())
    })?;
    Ok(())
}
