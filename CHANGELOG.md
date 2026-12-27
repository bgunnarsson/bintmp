# Changes

What someone using bintmp would notice, newest first. Versions follow
[semantic versioning](https://semver.org): before 1.0, a minor version can change
how a tool is called.

## 0.3.0 (2026-12-27)

What is new here has only been tried with the simulated unit so far. Back up the unit with
Pro Control before you use it on yours.

- `record_guitar` records your own guitar before the preset, and `measure_loudness` plays
  it instead of the recording bintmp comes with when `guitar` names it. `list_guitars`
  lists them.
- `measure_loudness` takes `quieter_db`, to try a preset with a weaker guitar, and
  `slots`, to measure stored presets one after another.
- `check_presets` looks for mistakes in stored presets, such as a combo amp that plays into
  another cabinet, or a footswitch for a block that is gone.
- `take_snapshot` keeps the preset as it plays, unsaved edits and all, and
  `restore_snapshot` goes back to it. `compare_presets` says what differs between two
  presets, whether they play, are stored or are files.
- `copy_blocks` copies blocks from another preset, with their settings in each scene and
  their footswitches and pedals.
- `gig_sheet` writes a page to print for a setlist, with the presets of each song and what
  the footswitches do. `save_preset_notes` adds the guitar, tuning and pickup.
- `bintmp stage` shows the song, the scene, the tuning, the footswitches and the next song
  on a page, for a tablet or a laptop on stage.
- `match_loudness` brings scenes to the loudness you ask for, with the output level of
  their amps.

## 0.2.2 (2026-12-26)

- Every tool tells clients whether it only reads, whether it can destroy something,
  whether it is safe to repeat, and that it reaches nothing beyond the unit and this
  computer. Clients assumed the worst where a tool did not say.

## 0.2.1 (2026-12-25)

- `set_parameters` can change settings that are whole numbers, like the semitones of the
  VIRTUAL CAPO. The unit ignored them, and the edit answered that not everything took.

## 0.2.0 (2026-12-23)

- `save_preset` keeps refusing after an edit that failed, until the preset is loaded
  again. Another edit that worked used to lift that.
- `load_song` says so when the unit could not load the preset and plays an empty one.
- Edits to blocks, scenes, footswitches and pedals, and `load_scene`, answer with what
  changed instead of the whole preset. `get_preset` still gives all of it.
- `replace_block`, `remove_block` and `get_preset` list the footswitches and pedals whose
  block is not in the preset anymore, as `assignments_without_a_block`.
- `status` answers `connected: false` and says why when there is no unit to talk to,
  instead of failing.
- `move_preset` is marked as destructive, so that clients can ask before it.
- `measure_loudness` says how loud each scene is, by playing a recorded guitar through
  the preset over USB. It has only been tried on the simulated unit.

## 0.1.1 (2026-12-23)

- `assign_footswitch` without a color no longer gives a footswitch one that the
  unit cannot show. It could restart the unit when its effects footswitches came
  up.
- `create_scene`, `edit_block_in_scene`, `add_block` and `replace_block` say what
  the unit does: a new scene has its own copy of every block's settings, and a
  new block is turned on in every scene. The simulated unit does the same.

## 0.1.0 (2026-12-22)

The first version.

- 37 tools over MCP to read, edit, save, back up, export, import and move
  presets, work with scenes, footswitches, expression pedals and songs, change the
  unit's settings, and use its controls over MIDI.
- `bintmp check` connects to a unit and changes nothing.
- `bintmp --simulate` serves a simulated unit.
- One program each for Mac, Windows and Linux, with nothing to install beside it.
- Firmware 1.8.58 and 1.8.87 are known.
