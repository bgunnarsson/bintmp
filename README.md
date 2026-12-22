# bintmp

An MCP server for the Fender Tone Master Pro. It lets Claude, or any other MCP
client, read and change presets over USB while you play.

It has not met real hardware yet. Everything below works against a simulated
unit, which behaves the way
[TMP Companion](https://github.com/pcavadas/tmp-companion) documents firmware
1.8.58. Remove this paragraph when the list under
[First connection](#first-connection) has passed.

It knows firmware 1.8.58 and 1.8.87, and `status` warns on any other. For 1.8.87
the block costs, the blocks and the USB messages were compared with Fender's
image and are the same. How that version behaves has not been tested.

## Install

With Rust 1.90 or newer:

```sh
cargo install --path crates/bintmp
claude mcp add --scope user bintmp -- ~/.cargo/bin/bintmp
```

`bintmp --simulate` serves a unit that is not there, to try it without one.

The unit takes one editor at a time. Quit Pro Control before using bintmp.
bintmp lets go of the unit after a minute without a call, or when asked to.

## What it can do

| | |
| --- | --- |
| Presets | list, load, read, rename, save, clear, export, import |
| Blocks | add, replace, remove, change any setting, bypass |
| Scenes | create, change scene, give a block its own settings in one |
| Preset | output level, tempo |
| Controls, over MIDI | footswitches, tuner, tap tempo, looper, master volume, expression, next and previous song |

It cannot yet assign footswitches, edit songs and setlists, move a preset
between slots, change the routing template, load user IRs, or change the unit's
global settings. `get_preset` with `raw` shows the footswitches and routing.

## What it is careful about

Edits are live and unsaved until `save_preset`.

- Every edit is checked against the preset first, and read back after.
- A save names the preset it replaces, and is refused when the slot holds
  another. The slot is read back to prove what it holds.
- What a save or a clear removes is kept in `~/.local/share/bintmp/backups`, as
  `.preset` files that Pro Control can import too.
- The unit's audio server crashes on a block that does not fit, so bintmp adds
  up the processing and refuses to send one.
- Blocks are only added, replaced or removed in the base scene. The unit can
  lose such an edit when it is saved from another scene.
- After an edit the unit refused or did not confirm, saving is refused until the
  preset is loaded again.

The unit does not limit setting values, and neither does bintmp. Turn down
before trying big changes.

## First connection

1. Back up the unit with Pro Control, then quit it.
2. `bintmp check` connects, prints what the unit says and changes nothing.
   Compare it with the screen.
3. Read a preset, load another one, and change a scene.
4. Change a setting you can hear, then load the preset again to discard it.
5. Add, replace and remove a block on a preset you do not mind losing.
6. Save it to an empty slot. Then save over that slot, clear it, and import the
   backup.
7. Press a footswitch and open the tuner with `use_control`.

## Development

```sh
cargo test
cargo clippy --all-targets -- -D warnings
scripts/check-firmware.py path/to/ToneMasterPro_x.y.z.img   # when Fender releases one
scripts/import-catalog.py path/to/tmp-companion   # when TMP Companion covers it
```

`check-firmware.py` needs `unsquashfs` (`brew install squashfs`). It lists what
differs between the image and bintmp. When nothing does, add the version to
`firmware` in `crates/bintmp-core/data/limits.json`. It cannot see the rules
compiled into the unit's programs, such as how many cabinets a preset can hold.
`import-catalog.py` starts that list again from TMP Companion's version.

`crates/bintmp-core` holds the protocol, the presets and the simulator.
`crates/bintmp` is the MCP server.

## Credits

The protocol, the block catalog and the limits come from
[TMP Companion](https://github.com/pcavadas/tmp-companion) by Pedro Cavadas,
under the MIT licence. See [NOTICE](NOTICE). bintmp is not made or endorsed by
Fender.
