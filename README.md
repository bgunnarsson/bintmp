# bintmp: talk to your Fender Tone Master Pro

Ask for a tone, a scene or a fix in plain words, and hear it on your unit.
bintmp lets Claude, Codex or any other [MCP](https://modelcontextprotocol.io)
client read and change your presets over USB, while you play.

> What is in the preset that's playing?
>
> The lead scene is too dark. Bring up the treble a little.
>
> Build me an edge-of-breakup Deluxe with a slapback delay, in an empty slot.
>
> Which of my presets have a Tube Screamer in them?

It is one program that runs on your computer. It talks to the unit and to your
client, and connects to nothing else.

> [!IMPORTANT]
> This is early software, used so far on one unit, with firmware 1.8.87 and a
> Mac. Nobody has tried it with a unit on Windows or Linux yet. See
> [what has been tested](docs/hardware.md#what-has-been-tested), and back up the
> unit with Pro Control before you start.

bintmp is not made, endorsed or supported by Fender.

## Contents

- [Install](#install)
  - [Mac](#mac)
  - [Windows](#windows)
  - [Linux](#linux)
- [Connect your client](#connect-your-client)
- [What it can do](#what-it-can-do)
- [What it cannot do](#what-it-cannot-do)
- [Staying safe](#staying-safe)
- [More documentation](#more-documentation)
- [Credits and licence](#credits-and-licence)

## Install

You need a Tone Master Pro, a USB cable and one of these computers:

| System | Works on | Download |
| --- | --- | --- |
| Mac | Apple silicon and Intel | [bintmp-macos.zip](https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-macos.zip) |
| Windows | 64-bit Windows 10 and 11 | [bintmp-windows.zip](https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-windows.zip) |
| Linux | 64-bit Intel and AMD, with Ubuntu 22.04, Debian 12 or newer | [bintmp-linux.tar.gz](https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-linux.tar.gz) |

The commands below download bintmp into a `bintmp` folder in your home folder,
then check that it can reach the unit. The check changes nothing. **Quit Pro
Control first**, because the unit takes one editor at a time.

### Mac

In Terminal:

```sh
cd ~
curl -fLO https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-macos.zip
unzip -o bintmp-macos.zip
~/bintmp/bintmp check
```

Use these commands rather than your browser. bintmp is not signed by Apple, and
macOS blocks it when a browser downloaded it.

### Windows

In PowerShell:

```powershell
cd ~
curl.exe -fLO https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-windows.zip
tar -xf bintmp-windows.zip
& "$HOME\bintmp\bintmp.exe" check
```

### Linux

Add [one rule](docs/clients.md#on-linux) first, so that you are allowed to use
the unit. Then:

```sh
cd ~
curl -fL https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-linux.tar.gz | tar -xz
~/bintmp/bintmp check
```

## Connect your client

For Claude Code on a Mac or Linux:

```sh
claude mcp add --scope user bintmp -- ~/bintmp/bintmp
```

On Windows, in PowerShell:

```powershell
claude mcp add --scope user bintmp -- "$HOME\bintmp\bintmp.exe"
```

[Setting up a client](docs/clients.md) covers Claude Desktop, Codex, opencode
and others, and [what to do when it does not
work](docs/clients.md#when-it-does-not-work).

No unit at hand? [Try it with a simulated one](docs/clients.md#without-a-unit).

## What it can do

| Area | What you can ask for |
| --- | --- |
| Presets | list, load, read, rename, save, clear, export, import, compare, check for mistakes, go back to a snapshot |
| Blocks | add, copy from another preset, replace, move, remove, bypass, change any setting, use saved ones |
| Scenes | create, copy, rename, move, delete, switch, change a block in one scene |
| Sound of a preset | output level, loudness of each scene with your own guitar, matching scenes, tempo, routing, FX loops, amp control |
| Footswitches and pedals | assign scenes, blocks, settings, the looper and MIDI, with labels and colors |
| Songs and setlists | make, fill, order, load, remove, print a sheet for the gig |
| The unit | global settings, mixer, global EQ, tuner, looper, saved blocks, favorites, backups to the SD card |
| Controls, over MIDI | footswitches, tuner, tap tempo, looper, master volume, expression, next and previous song |

[Tools](docs/tools.md) describes each one.

### On stage

`bintmp stage` shows the song, the scene, the tuning, the footswitches and the
next song in a browser. It follows what you do on the unit, and changes nothing.
With `--lan`, a tablet on the same network can open it too:

```sh
~/bintmp/bintmp stage --lan
```

It needs the unit to itself while the page is open, so your client cannot use
bintmp at the same time. The guitar and tuning come from `save_preset_notes`.

## What it cannot do

- **Hear.** It can measure how loud a scene is, and otherwise knows only the settings
  and the gear they stand for. You are the one listening.
- **Add an impulse response, join a Wi-Fi network or update the firmware.**
  [What it leaves out](docs/tools.md#what-it-leaves-out) says why.

## Staying safe

> [!WARNING]
> Turn down before big changes. Neither the unit nor bintmp limits setting
> values, and a wrong one can be very loud.

**What is saved when.** Edits to a preset are heard at once, but stay unsaved
until you save. Songs, setlists, the order of presets and the unit's settings
are stored at once.

**What bintmp does to protect your presets:**

- It checks every edit against the preset first, and reads it back after.
- A save names the preset it replaces, and is refused when the slot holds
  another. The slot is read back to prove what it holds.
- What a save or a clear removes is kept in `~/.local/share/bintmp/backups`, as
  `.preset` files that Pro Control can import too.
- It refuses a block that needs more processing than the unit has left, because
  that crashes the unit's audio.
- It adds, replaces, moves and removes blocks only in the base scene, because
  the unit can lose such an edit when it is saved from another scene.
- When the unit refused or did not confirm an edit to the blocks or scenes, it
  refuses to save until the preset is loaded again.

**Sharing the unit.** bintmp lets go of the unit after a minute without a call,
or when asked to. Pro Control can use it then.

## More documentation

| | |
| --- | --- |
| [Setting up a client](docs/clients.md) | Every client, the Linux rule and troubleshooting |
| [Tools](docs/tools.md) | Everything bintmp can do, tool by tool |
| [On a real unit](docs/hardware.md) | What has been tested, firmware, getting a preset back |
| [Changes](CHANGELOG.md) | What is new in each version |
| [Contributing](CONTRIBUTING.md) | Building it and working on it |
| [Security](SECURITY.md) | Reporting a vulnerability |

Tried something on your unit? [Say how it
went](https://github.com/bgunnarsson/bintmp/issues/new/choose), whether it
worked or not.

## Credits and licence

bintmp is under the [MIT licence](LICENSE).

The protocol, the block catalog and the limits come from
[TMP Companion](https://github.com/pcavadas/tmp-companion) by Pedro Cavadas,
also under the MIT licence. It is a desktop app that levels presets, copies
blocks between them and edits songs and setlists, and is well worth a look. See
[NOTICE](NOTICE).

Fender and Tone Master Pro are trademarks of Fender Musical Instruments
Corporation. Those and the other product names here are used only to say what
works with what, and what a block is modelled on.
