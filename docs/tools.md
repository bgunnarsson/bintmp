# Tools

The 48 tools bintmp serves, as an MCP client sees them. You do not call these
yourself: you say what you want, and the client picks. This is for knowing what
it can do, and for reading what it did.

"Unsaved" means the change is heard at once and is gone when another preset is
loaded, unless `save_preset` stores it. Outside presets, everything is stored at
once.

## Looking

| Tool | What it does | Takes |
| --- | --- | --- |
| `status` | Whether the unit is connected, its firmware, the preset playing, and whether it has unsaved edits | |
| `list_presets` | The presets in a bank, with their slots, and the first empty slot | `bank` (`user` or `factory`), `query` |
| `get_preset` | A preset's blocks in signal order, every setting, its scenes, footswitches, expression, level, tempo and processing | `slot`, or none for the one playing; `raw` for the unit's own JSON |
| `check_presets` | Look for mistakes in stored presets, without loading them | `slots`, or none for all |
| `save_preset_notes` | Note the guitar, tuning and pickup a preset is for | `notes`: `preset`, `guitar`, `tuning`, `pickups`, `note` |
| `gig_sheet` | Write a page to print, with the presets and footswitches of a setlist | `path`, and `setlist` or none for every preset |
| `list_models` | Amps, cabinets, pedals and effects, by name, the gear they are modelled on, category or type | `query` |
| `compare_presets` | What differs between two presets, scene by scene | `first` and `second`: `playing`, a `slot` or a `file` |
| `list_backups` | The backups and snapshots bintmp has kept, newest first | |
| `measure_loudness` | How loud each scene of the preset playing now is, by playing a recorded guitar through it over USB | `scenes`, or none for all; `slots` for stored presets; `guitar`, or `pickups` (`single_coil` or `humbucker`); `quieter_db` |
| `record_guitar` | Record your guitar before the preset, to measure with it | `name`, `seconds`, `replace` |
| `list_guitars` | The guitars you have recorded | |

`get_preset` gives each block an address such as `G1/ACD_TubeScreamer`: the
signal path, then the block. The editing tools take that address.

`copy_blocks` gives a scene the settings that a scene of the same name has in the other
preset. It leaves out a footswitch or a pedal that already does something here, or that
also uses blocks that were not copied, and says which.

`check_presets` reads settings and hears nothing. It finds:

- footswitches and pedals for a block or a scene that is not in the preset
- a combo or half stack that plays into another cabinet, and an amp head without one
- a noise gate with its threshold at -50 dB or higher
- scenes that no footswitch loads, or that sound the same as the base scene
- a footswitch that loads the base scene
- more blocks than the unit has processing for

Notes are kept by the preset's name in `~/.local/share/bintmp/notes.json`, so they stay
with a preset that moves to another slot, and not with one that is renamed. `gig_sheet`
writes one HTML file that needs nothing else. Open it in a browser to print it.

An edit, and a change of scene, answers with what is no longer as it was: new blocks
with their settings, settings that differ, and the footswitches and pedals that changed.

`measure_loudness` answers with each scene's LUFS and peak, and how much louder it is
than the first one. A scene takes about eight seconds, and the guitar in the unit's
input is silent meanwhile. Ask for a few scenes at a time if the client gives up
waiting. The preset level goes down to 0.1 while the recording plays and back up
afterwards, so the unit counts the preset as edited, with nothing changed. The
recording is not your guitar: trust the difference between scenes more than the
numbers themselves.

To measure with your own, let `record_guitar` record you once for each guitar and tuning.
It starts at once and cuts the silence before and after. The recordings are WAV files in
`~/.local/share/bintmp/guitars`. `quieter_db` turns the guitar down, which shows whether
a preset loses its level with weaker pickups or a lighter hand.

## Changing the preset that is playing

All of these are unsaved.

| Tool | What it does | Takes |
| --- | --- | --- |
| `set_parameters` | Change settings, or bypass blocks. All are checked before the first is sent | `changes`: `block`, `parameter`, `value` |
| `add_block` | Add a block with its default settings | `model`, `group`, `before` |
| `copy_blocks` | Copy blocks from another preset with their settings, footswitches and pedals | `from`: a `slot` or a `file`; `blocks`, `scene`, `group`, `before`, `only_in_scenes` |
| `replace_block` | Swap a block for another model. Footswitches and scenes that used the old one may lose track of it, and it lists the footswitches and pedals that did | `block`, `model` |
| `remove_block` | Take a block out, and list the footswitches and pedals that still use it | `block` |
| `move_block` | Move a block along its signal path, or to another one | `block`, `group`, `before` |
| `use_saved_block` | Swap a block for one saved on the unit, settings and all | `block`, `model`, `index` |
| `set_routing` | Run the signal paths in series, in parallel or split. Says which blocks did not survive | `routing` |
| `set_preset_level` | Set the preset's output level | `level`, 0 to 1 |
| `match_loudness` | Bring scenes to a loudness with their amps' output level, measuring until they are there | `targets`: `scene`, `lufs`; `guitar`, `pickups`, `quieter_db` |
| `set_tempo` | Set the tempo that delays and modulation follow | `bpm`, 20 to 300 |
| `rename_preset` | Rename the preset | `name` |
| `restore_snapshot` | Turn the preset back into a snapshot, a backup or an export of it | `path` |

Blocks are added, replaced, moved and removed in the base scene only, and so is
the routing.

`match_loudness` stops where the peaks would clip or the amp's output level is all the way
up, and says so. A noise gate that closes on the recording makes a scene read too quiet, so
turn it off while you match.

## Footswitches and pedals

These are part of the preset too, and unsaved.

| Tool | What it does | Takes |
| --- | --- | --- |
| `assign_footswitch` | Put a scene, blocks, a setting, the looper, MIDI or an amp control on a footswitch | `footswitch` (1 to 8), `page`, `position`, `function`, `label`, `color`, `color_off`, `momentary` |
| `clear_footswitch` | Take one function off a footswitch, or all of them | `footswitch`, `page`, `position` |
| `assign_expression` | Let a pedal move a setting, or the toe switch turn a block on and off | `pedal`, `block`, `parameter`, `heel`, `toe`, `off_at` |
| `clear_expression` | Take one thing off a pedal, or everything | `pedal`, `position` |

A footswitch or pedal does five things at most. One that does something already
is only changed when `position` says which of them to replace.

## Scenes

| Tool | What it does | Takes |
| --- | --- | --- |
| `load_scene` | Change scene, or go back to the base scene | `scene` (a name, a number from 1, or `base`), `discard_edits` |
| `create_scene` | Add a scene made from how the preset sounds now, or from another scene. Unsaved | `name`, `copy` |
| `rename_scene` | Rename a scene. Unsaved | `scene`, `name` |
| `move_scene` | Change the order of the scenes. Footswitches stay on the scenes they were on. Unsaved | `scene`, `to` |
| `delete_scene` | Delete a scene, and take it off its footswitches. Unsaved | `scene` |
| `edit_block_in_scene` | Give a block settings of its own in the current scene, or take them away. Unsaved | `block`, `own` |

A scene made with `create_scene` has its own copy of every block's settings, so
what you change in the base scene afterwards does not reach it. A block that is
added or replaced later is turned on in every scene.

In other presets a scene can have a block without settings of its own, which
follows the base scene. bintmp refuses to change one from inside the scene until
`edit_block_in_scene` is on.

## Presets and files

| Tool | What it does | Takes |
| --- | --- | --- |
| `load_preset` | Load a preset. Refused when it would lose unsaved edits, unless told to discard them | `slot`, `bank`, `discard_edits` |
| `save_preset` | Store what is playing in a user slot, and keep a backup of what was there | `slot`, `replaces` |
| `clear_preset` | Empty a user slot, and keep a backup | `slot`, `name` |
| `export_preset` | Write a stored preset to a new `.preset` file. Never overwrites one | `slot`, `path` |
| `take_snapshot` | Keep the preset playing now in a file, unsaved edits and all, to go back to | `label` |
| `import_preset` | Store a `.preset` file in the first empty user slot | `path` |
| `move_preset` | Move a preset to another user slot. Those between shift by one | `slot`, `name`, `to` |
| `load_song` | Load a preset from a song, which makes the song the current one | `song`, `position`, `discard_edits` |

Snapshots are `.preset` files in `~/.local/share/bintmp/snapshots`. `restore_snapshot`
puts back settings, scenes, footswitches and pedals, and takes out blocks and scenes that
were added since. It cannot put back a block or a scene that was removed, replaced or
moved. It then changes nothing, and the file can be imported as a preset of its own.

`replaces` and `name` are the name of the preset in the slot. When it is not
what the slot holds, nothing is written. The preset that is loaded cannot be
cleared.

## The unit itself

| Tool | What it does | Takes |
| --- | --- | --- |
| `read_unit` | Read the settings, mixer, songs, setlists, saved blocks, impulse responses, SD card or versions | `area`, `slot`, `query` |
| `find_commands` | Find the commands that have no tool of their own | `query` |
| `send_command` | Send one of them, and say what it changed | `command`, `fields`, `confirm` |
| `use_control` | Press a footswitch, open the tuner, tap the tempo, run the looper, or move the master volume or an expression pedal, over MIDI. The unit does not confirm it | `control`, `value` (0 to 127) |
| `release` | Let go of the unit so that Pro Control can use it | |

`control` is one of `footswitch_1` to `footswitch_8`, `expression_1`,
`expression_2`, `master_volume`, `tap_tempo`, `tuner`, `next_song`,
`previous_song`, `looper_record_overdub`, `looper_play_stop`,
`looper_one_shot`, `looper_undo`, `looper_half_speed` and `looper_reverse`. It
does not work with `--simulate`.

`send_command` covers the global settings, the mixer and global EQ, the tuner
and looper, songs, setlists, favorites, saved blocks, FX loops, amp control,
MIDI and backups to the SD card. It reads that part of the unit before and after, and
answers with the difference. A command that removes, restores or resets
something is refused until `confirm` holds the name or the words it asks for.

## What it leaves out

| | Why |
| --- | --- |
| Adding an impulse response | How the unit wants the file packed is not known. bintmp can list, move and remove them. |
| Joining a Wi-Fi network | The password would end up in the conversation. |
| Updating the firmware | Fender's updater does it, and a failed one can leave the unit unusable. |
| A full backup over USB | Back up to the SD card with `sdBackupRequest`, or use Pro Control. |
| Fender's factory tests | They are for testing hardware. |
