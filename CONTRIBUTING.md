# Contributing

Reports from other units are as useful as code. bintmp has met one unit, so
knowing that something works on yours, or does not, helps. Use the
[issue forms](https://github.com/bgunnarsson/bintmp/issues/new/choose).

Open an issue before starting on anything larger than a fix, so that we agree on
it before you spend the time.

## Building

You need Rust 1.90 or newer. On Linux, install the USB and MIDI headers first:
`apt install libudev-dev libasound2-dev pkg-config`.

```sh
cargo build
cargo test
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
```

`cargo install --locked --path crates/bintmp` puts it in `~/.cargo/bin`.

The tests use a simulated unit and need no hardware. CI runs the same commands on
Linux and Windows, and [not on a Mac](docs/ci.md).

## Where things are

`crates/bintmp-core` knows the unit:

| File | Holds |
| --- | --- |
| `transport.rs` | The USB connection |
| `wire.rs` | Framing, protobuf fields, and how a preset is packed |
| `message.rs` | The messages sent and the events that come back |
| `session.rs` | One conversation with the unit, kept alive with heartbeats |
| `preset.rs` | What a preset holds |
| `compare.rs` | What differs between two presets |
| `catalog.rs` | The models, their processing costs, and whether a block fits |
| `device.rs` | Every operation, with its checks before and after |
| `sim.rs` | The simulated unit |
| `midi.rs` | Control changes over USB MIDI |
| `audio.rs` | Sound to and from the unit over USB |
| `guitars.rs` | The guitars someone has recorded |

`crates/bintmp` is the MCP server: `server.rs` has the tools and `main.rs` the
command line. `check.rs` looks for mistakes in presets, `notes.rs` keeps what the
user notes about them, `sheet.rs` writes the gig sheet, and `stage.rs` serves the
page for a screen on stage.

## Changing how it talks to the unit

These hold for every change, because the other end is somebody's instrument:

- Check before sending. The unit does not refuse everything that crashes it.
- Read back after writing, and return an error when the unit does not hold what
  was asked for.
- Never overwrite or clear a stored preset without a backup.
- Teach the simulator what the unit really does, including where it misbehaves,
  and add a test.
- Say in the pull request whether you tried it on a unit, and with which
  firmware. Then update the table in
  [docs/hardware.md](docs/hardware.md#what-has-been-tested).

A new tool also needs a row in [docs/tools.md](docs/tools.md), and a test fails
without one.

## A new firmware

```sh
scripts/check-firmware.py path/to/ToneMasterPro_x.y.z.img
```

It needs `unsquashfs` (`brew install squashfs`) and lists what differs between
the image and bintmp. When nothing does, add the version to `firmware` in
`crates/bintmp-core/data/limits.json`. It cannot see the rules compiled into the
unit's programs, such as how many cabinets a preset can hold.

```sh
scripts/import-catalog.py path/to/tmp-companion
```

This rebuilds the catalog from a checkout of TMP Companion when that covers a
new version. It starts the `firmware` list again from TMP Companion's version.

## What not to send

Do not put Fender's firmware, its factory presets, or presets you bought or
downloaded in an issue, a pull request or the repository.

## Pull requests

- One change each, with a test where the simulator can show it.
- Write the commit subject as a statement of what is now true, like the ones in
  `git log`.
- Add a line to [CHANGELOG.md](CHANGELOG.md) when someone using bintmp would
  notice.

Contributions are under the [MIT licence](LICENSE), like the rest.
