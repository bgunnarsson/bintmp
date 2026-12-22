# Tools

The 22 tools bintmp serves, as an MCP client sees them. You do not call these
yourself: you say what you want, and the client picks. This is for knowing what
it can do, and for reading what it did.

"Unsaved" means the change is heard at once and is gone when another preset is
loaded, unless `save_preset` stores it.

## Looking

| Tool | What it does | Takes |
| --- | --- | --- |
| `status` | Whether the unit is connected, its firmware, the preset playing, and whether it has unsaved edits | |
| `list_presets` | The presets in a bank, with their slots, and the first empty slot | `bank` (`user` or `factory`), `query` |
| `get_preset` | A preset's blocks in signal order, every setting, its scenes, level, tempo and processing | `slot`, or none for the one playing; `raw` for the unit's own JSON |
| `list_models` | Amps, cabinets, pedals and effects, by name, the gear they are modelled on, category or type | `query` |
| `list_backups` | The backups bintmp has kept, newest first | |

`get_preset` gives each block an address such as `G1/ACD_TubeScreamer`: the
signal path, then the block. The editing tools take that address.

## Changing the preset that is playing

All of these are unsaved.

| Tool | What it does | Takes |
| --- | --- | --- |
| `set_parameters` | Change settings, or bypass blocks. All are checked before the first is sent | `changes`: `block`, `parameter`, `value` |
| `add_block` | Add a block with its default settings | `model`, `group`, `before` |
| `replace_block` | Swap a block for another model. Footswitches and scenes that used the old one may lose track of it | `block`, `model` |
| `remove_block` | Take a block out | `block` |
| `set_preset_level` | Set the preset's output level | `level`, 0 to 1 |
| `set_tempo` | Set the tempo that delays and modulation follow | `bpm`, 20 to 300 |
| `rename_preset` | Rename the preset | `name` |

Blocks are added, replaced and removed in the base scene only.

## Scenes

| Tool | What it does | Takes |
| --- | --- | --- |
| `load_scene` | Change scene, or go back to the base scene | `scene` (a name, a number from 1, or `base`), `discard_edits` |
| `create_scene` | Add a scene made from how the preset sounds now. Unsaved, and not put on a footswitch | `name` |
| `edit_block_in_scene` | Give a block settings of its own in the current scene. Unsaved | `block` |

A block without settings of its own shares them with every scene, so bintmp
refuses to change one from inside a scene until `edit_block_in_scene` is on.

## Presets and files

| Tool | What it does | Takes |
| --- | --- | --- |
| `load_preset` | Load a preset. Refused when it would lose unsaved edits, unless told to discard them | `slot`, `bank`, `discard_edits` |
| `save_preset` | Store what is playing in a user slot, and keep a backup of what was there | `slot`, `replaces` |
| `clear_preset` | Empty a user slot, and keep a backup | `slot`, `name` |
| `export_preset` | Write a stored preset to a new `.preset` file. Never overwrites one | `slot`, `path` |
| `import_preset` | Store a `.preset` file in the first empty user slot | `path` |

`replaces` and `name` are the name of the preset in the slot. When it is not
what the slot holds, nothing is written. The preset that is loaded cannot be
cleared.

## The unit itself

| Tool | What it does | Takes |
| --- | --- | --- |
| `use_control` | Press a footswitch, open the tuner, tap the tempo, run the looper, or move the master volume or an expression pedal, over MIDI. The unit does not confirm it | `control`, `value` (0 to 127) |
| `release` | Let go of the unit so that Pro Control can use it | |

`control` is one of `footswitch_1` to `footswitch_8`, `expression_1`,
`expression_2`, `master_volume`, `tap_tempo`, `tuner`, `next_song`,
`previous_song`, `looper_record_overdub`, `looper_play_stop`,
`looper_one_shot`, `looper_undo`, `looper_half_speed` and `looper_reverse`. It
does not work with `--simulate`.
