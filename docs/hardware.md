# On a real unit

## What has been tested

On one unit with firmware 1.8.87, connected to a Mac with Apple silicon:

| | Works on the unit | Only simulated so far |
| --- | --- | --- |
| Presets | status, list, load, read, rename, save, save over, clear, export | import, move, `check_presets`, `compare_presets`, `take_snapshot`, `restore_snapshot` |
| Blocks | add, replace, remove, change settings | move, use a saved one, `copy_blocks` |
| Scenes | create, load, delete, change settings in one | copy, rename, move, `edit_block_in_scene` |
| Footswitches | assign a scene, clear | everything else they can do |
| Pedals | | assign, clear |
| Preset | output level, tempo, `measure_loudness` with the pickups | routing, `match_loudness`, `record_guitar`, and measuring with a recording or stored presets |
| The rest of the unit | everything `read_unit` reads, and the commands `assignSongPreset` and `reampModeActive` | every other command, `load_song`, `gig_sheet` and `bintmp stage` |
| Controls | | everything `use_control` does |

The simulator behaves the way
[TMP Companion](https://github.com/pcavadas/tmp-companion) documents firmware
1.8.58. For what Companion does not cover, it follows the names and types in the
1.8.87 image. If you
try something from the right-hand column, please
[say how it went](https://github.com/bgunnarsson/bintmp/issues/new/choose),
whether it worked or not.

## Trying it on yours

Go in this order. Each step risks a little more than the one before.

1. Back up the unit with Pro Control, then quit it.
2. Run `bintmp check`. It connects, prints what the unit says and changes
   nothing. Compare it with the screen.
3. Turn the volume down.
4. Read a preset, load another one, and change a scene.
5. Change a setting you can hear, then load the preset again to discard it.
6. Add, replace and remove a block on a preset you do not mind losing.
7. Save it to an empty slot. Then save over that slot, clear it, and import the
   backup.
8. Press a footswitch and open the tuner with `use_control`.

## Firmware

bintmp knows 1.8.58 and 1.8.87, and `status` warns on any other. On a version it
does not know, model ids, processing costs and messages can differ. Reading is
the safest thing to try there. Avoid adding or replacing blocks: a wrong
processing cost could let through a block that crashes the unit's audio.

For 1.8.87 the processing costs, the blocks and the USB messages were compared
with Fender's image and are the same as for 1.8.58. The
[contributing guide](../CONTRIBUTING.md#a-new-firmware) says how to check a new
one.

## Computers

macOS is the only system bintmp has been run on with a unit. On Windows and
Linux it is built and tested against the simulated one, and follows what TMP
Companion measured on units there.

On macOS bintmp takes the unit for itself, which keeps Pro Control out while it
works. On Windows it will not start beside an app that holds the unit, but an
app opened later may get in. Keep Pro Control closed there.

## Getting a preset back

Whatever a save or a clear removes is kept in `~/.local/share/bintmp/backups` as
`slot-name-time.preset`. bintmp never deletes from there.

To put one back, ask for it to be imported, which puts it in the first empty
slot. Then load it and save it over the slot it came from. Pro Control can
import the same files.

These backups cover only what bintmp overwrites. They do not replace a full
backup made with Pro Control.
