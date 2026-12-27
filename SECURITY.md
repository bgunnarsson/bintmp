# Security

## Reporting a problem

Report it privately, through
[GitHub's form](https://github.com/bgunnarsson/bintmp/security/advisories/new),
and not in a public issue. bintmp is maintained by one person in their own time,
so an answer can take a while. Only the latest version gets fixes.

A bug that can crash the unit, lose a preset or cause a sudden jump in volume is
not a secret. Open an ordinary issue for it.

## What bintmp can reach

- **The unit**, over USB and USB MIDI.
- **Files.** `export_preset` writes a new file at any path you could write to,
  and never over one that exists. `import_preset` reads any path you could read,
  and stores it on the unit only when it is a preset. `restore_snapshot`,
  `compare_presets` and `copy_blocks` read presets the same way, and `gig_sheet`
  writes a new file as an export does. Backups, snapshots, recordings and notes
  go to `~/.local/share/bintmp`.
- **A page, when you ask for it.** `bintmp stage` serves a page on this computer
  only, and with `--lan` to anyone on your network, without a password. It shows
  names of songs and presets and your notes about them, and takes no commands.
- **Nothing else on the network.** bintmp opens no connections and collects
  nothing. Your MCP
  client does send what the tools return, such as preset names and settings, to
  the model it uses.

It runs as you, with no sandbox of its own, and does what the client asks. The
instruction to ask you before saving, clearing or importing is a request to the
model and not a lock. Your client's permission prompts are the lock, so keep
them on for those tools.

A preset is text that someone else may have written. A name in a downloaded
preset reaches the model along with everything else, so treat files from
strangers with the usual care.

## Most worth looking at

The places that parse what comes from outside: `wire.rs` and `preset.rs` in
`crates/bintmp-core/src`, which read replies from the unit and `.preset` files, and
`stage.rs` in `crates/bintmp/src`, which answers browsers.
