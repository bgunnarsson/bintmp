# bintmp

A companion for the Fender Tone Master Pro that you talk to. bintmp is an
[MCP](https://modelcontextprotocol.io) server: it lets Claude, Codex, or any
other MCP client read and change the presets on your unit over USB while you
play.

> What is in the preset that's playing?
>
> The lead scene is too dark. Bring up the treble a little.
>
> Build me an edge-of-breakup Deluxe with a slapback delay, in an empty slot.
>
> Which of my presets have a Tube Screamer in them?

It runs on your computer, talks to the unit over USB and to your client, and
connects to nothing else.

**This is early software.** It has been used on one unit, with firmware 1.8.87
and a Mac. Reading, editing, saving and clearing presets work there. Everything
else, scenes and footswitches included, has only run against a simulated unit,
and nobody has tried it with a unit on Windows or Linux yet.
[What has been tested](docs/hardware.md#what-has-been-tested) has the whole list. Back up the unit with Pro Control before you start.

bintmp is not made, endorsed or supported by Fender.

## Install

bintmp is one program, and there is nothing to install beside it. You need a
Tone Master Pro, a USB cable, and one of these:

| | Download | Works on |
| --- | --- | --- |
| Mac | [bintmp-macos.zip](https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-macos.zip) | Apple silicon and Intel |
| Windows | [bintmp-windows.zip](https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-windows.zip) | 64-bit Windows 10 and 11 |
| Linux | [bintmp-linux.tar.gz](https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-linux.tar.gz) | 64-bit Intel and AMD, Ubuntu 22.04, Debian 12 or newer |

The commands below download it and put it in a `bintmp` folder in your home
folder.

**Mac**, in Terminal. macOS blocks bintmp when a browser downloaded it, because
it is not signed by Apple. This way it does not.

```sh
cd ~
curl -fLO https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-macos.zip
unzip -o bintmp-macos.zip
```

**Windows**, in PowerShell:

```powershell
cd ~
curl.exe -fLO https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-windows.zip
tar -xf bintmp-windows.zip
```

**Linux**. It also needs [one rule](docs/clients.md#on-linux) before it can use
the unit.

```sh
cd ~
curl -fL https://github.com/bgunnarsson/bintmp/releases/latest/download/bintmp-linux.tar.gz | tar -xz
```

Quit Pro Control, then see that bintmp can reach the unit. This changes nothing:

```sh
~/bintmp/bintmp check
```

Then add it to your client. For Claude Code:

```sh
claude mcp add --scope user bintmp -- ~/bintmp/bintmp
```

[Setting up a client](docs/clients.md) covers Claude Desktop, Codex, opencode
and others, and what to do when it does not connect.

No unit at hand? `~/bintmp/bintmp --simulate` serves one that is not there.

## What it can do

| | |
| --- | --- |
| Presets | list, load, read, rename, save, clear, export, import |
| Blocks | add, replace, move, remove, change any setting, bypass, use saved ones |
| Scenes | create, copy, rename, move, delete, change scene, give a block its own settings in one |
| Preset | output level, tempo, routing, FX loops, amp control |
| Footswitches and pedals | assign scenes, blocks, settings, the looper and MIDI, with labels and colors |
| Songs and setlists | make, fill, order, load, remove |
| The unit | global settings, mixer, global EQ, tuner, looper, saved blocks, favorites, backups to the SD card |
| Controls, over MIDI | footswitches, tuner, tap tempo, looper, master volume, expression, next and previous song |

[Tools](docs/tools.md) describes each one.

It cannot add an impulse response, join a Wi-Fi network or update the firmware.
[What it leaves out](docs/tools.md#what-it-leaves-out) says why.

It also cannot hear. It knows the settings and the gear they stand for, and you
are the one listening.

## What it is careful about

Edits to a preset are live, and unsaved until you save. Songs, setlists, the
order of presets and the unit's settings are stored at once.

- Every edit is checked against the preset first, and read back after.
- A save names the preset it replaces, and is refused when the slot holds
  another. The slot is read back to prove what it holds.
- What a save or a clear removes is kept in `~/.local/share/bintmp/backups`, as
  `.preset` files that Pro Control can import too.
- The unit's audio server crashes on a block that does not fit, so bintmp adds
  up the processing and refuses to send one.
- Blocks are only added, replaced, moved or removed in the base scene. The unit can
  lose such an edit when it is saved from another scene.
- After an edit to the blocks or scenes that the unit refused or did not
  confirm, saving is refused until the preset is loaded again.

**Turn down before big changes.** The unit does not limit setting values, and
neither does bintmp. A wrong value can be very loud.

The unit takes one editor at a time. Quit Pro Control before using bintmp.
bintmp lets go of the unit after a minute without a call, or when asked to.

## More

- [Setting up a client](docs/clients.md), and troubleshooting
- [Tools](docs/tools.md)
- [On a real unit](docs/hardware.md): what has been tested, firmware, backups
- [Contributing](CONTRIBUTING.md)
- [Security](SECURITY.md)
- [Changes](CHANGELOG.md)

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
