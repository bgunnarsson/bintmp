# Setting up a client

bintmp is a local MCP server that speaks over stdin and stdout. Any client that
can start one can use it. [Install it](../README.md#install) first.

The examples use a Mac and the folder that the install commands make. Put your
own name in the path. Clients need the whole of it, and most do not expand `~`.

| | Path |
| --- | --- |
| Mac | `/Users/you/bintmp/bintmp` |
| Windows | `C:\Users\you\bintmp\bintmp.exe` |
| Linux | `/home/you/bintmp/bintmp` |

## Claude Code

```sh
claude mcp add --scope user bintmp -- /Users/you/bintmp/bintmp
```

## Claude Desktop

Open **Settings**, then **Developer**, then **Edit Config**. That opens
`~/Library/Application Support/Claude/claude_desktop_config.json`. Add bintmp
beside any servers already there:

```json
{
  "mcpServers": {
    "bintmp": {
      "command": "/Users/you/bintmp/bintmp"
    }
  }
}
```

On Windows, write every `\` in the path twice:
`"C:\\Users\\you\\bintmp\\bintmp.exe"`.

Quit Claude Desktop completely and open it again. On a Mac its MCP logs are in
`~/Library/Logs/Claude`.

## Codex

```sh
codex mcp add bintmp -- /Users/you/bintmp/bintmp
```

## opencode

```sh
opencode mcp add --global bintmp -- /Users/you/bintmp/bintmp
```

## Any other client

Give it the full path as the command, no arguments, and stdio as the transport.

## On Linux

Linux keeps the unit to the administrator until a rule says otherwise. Add it
once. It gives the unit to whoever is logged in at the computer:

```sh
echo 'SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1ed8", ATTRS{idProduct}=="0044", TAG+="uaccess"' |
  sudo tee /etc/udev/rules.d/70-fender-tone-master-pro.rules
sudo udevadm control --reload-rules
sudo udevadm trigger
```

## Without a unit

Add `--simulate` as an argument to serve a unit that is not there. Use another
name, so that both can be set up:

```sh
claude mcp add --scope user bintmp-simulated -- /Users/you/bintmp/bintmp --simulate
```

Its presets are made up, its backups are kept apart from the real ones, and it
starts over each time it is started.

## Which tools to allow without asking

Clients can ask before each call. The tools that only read are `status`,
`list_presets`, `get_preset`, `check_presets`, `compare_presets`, `list_models`,
`read_unit`, `find_commands`, `list_guitars` and `list_backups`, and they are marked read-only for clients that look. Keep the
question on for `save_preset`, `clear_preset`, `import_preset`, `move_preset` and
`send_command`, which can change what is stored on the unit.

## When it does not work

Run `~/bintmp/bintmp check` in a terminal. It connects, prints what the unit says and
changes nothing, so it tells a problem with the unit from one with the client.

| It says | Do this |
| --- | --- |
| No Tone Master Pro found over USB | Check that it is on, and that the cable carries data |
| Linux does not let you use the Tone Master Pro yet | [Add the rule](#on-linux) |
| macOS says bintmp cannot be opened, or that Apple could not check it | Download it with the [commands in the README](../README.md#install) instead of a browser |
| Another app is holding the Tone Master Pro | Quit Pro Control and TMP Companion. Another client may be using bintmp: it lets go a minute after its last call, or at once when asked to release the unit |
| The Tone Master Pro is still starting up | Wait about 20 seconds |
| Sound: only silence came back | On a Mac, let the app that runs bintmp use the microphone, in System Settings under Privacy & Security, and restart it. Otherwise look for a mute on USB 1/2 or a solo elsewhere in the unit's mixer |
| Sound: the computer does not offer the Tone Master Pro with 4 channels | Set the unit to 4 channels and 48000 Hz in the computer's sound settings. On Linux, quit what else is using its sound |
| bintmp knows firmware …, as a warning in `status` | See [Firmware](hardware.md#firmware) |

When `check` works and the client shows no tools, look at the path in its
configuration, then restart it.
