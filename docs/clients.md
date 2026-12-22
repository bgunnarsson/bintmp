# Setting up a client

bintmp is a local MCP server that speaks over stdin and stdout. Any client that
can start one can use it. [Install it](../README.md#install) first, then find
its full path:

```sh
which bintmp
```

The examples use `/Users/you/.cargo/bin/bintmp`. Put your own path there: apps
started from the Dock do not see your shell's `PATH`, and most configuration
files do not expand `~`.

## Claude Code

```sh
claude mcp add --scope user bintmp -- /Users/you/.cargo/bin/bintmp
```

## Claude Desktop

Open **Settings**, then **Developer**, then **Edit Config**. That opens
`~/Library/Application Support/Claude/claude_desktop_config.json`. Add bintmp
beside any servers already there:

```json
{
  "mcpServers": {
    "bintmp": {
      "command": "/Users/you/.cargo/bin/bintmp"
    }
  }
}
```

Quit Claude Desktop completely and open it again. Its MCP logs are in
`~/Library/Logs/Claude`.

## Codex

```sh
codex mcp add bintmp -- /Users/you/.cargo/bin/bintmp
```

## opencode

```sh
opencode mcp add --global bintmp -- /Users/you/.cargo/bin/bintmp
```

## Any other client

Give it the full path as the command, no arguments, and stdio as the transport.

## Without a unit

Add `--simulate` as an argument to serve a unit that is not there. Use another
name, so that both can be set up:

```sh
claude mcp add --scope user bintmp-simulated -- /Users/you/.cargo/bin/bintmp --simulate
```

Its presets are made up, its backups are kept apart from the real ones, and it
starts over each time it is started.

## Which tools to allow without asking

Clients can ask before each call. The tools that only read are `status`,
`list_presets`, `get_preset`, `list_models` and `list_backups`, and they are
marked read-only for clients that look. Keep the question on for `save_preset`,
`clear_preset` and `import_preset`, which change what is stored on the unit.

## When it does not work

Run `bintmp check` in a terminal. It connects, prints what the unit says and
changes nothing, so it tells a problem with the unit from one with the client.

| It says | Do this |
| --- | --- |
| No Tone Master Pro found over USB | Check that it is on, and that the cable carries data |
| Another app is holding the Tone Master Pro | Quit Pro Control and TMP Companion. Another client may be using bintmp: it lets go a minute after its last call, or at once when asked to release the unit |
| The Tone Master Pro is still starting up | Wait about 20 seconds |
| bintmp knows firmware …, as a warning in `status` | See [Firmware](hardware.md#firmware) |

When `check` works and the client shows no tools, look at the path in its
configuration, then restart it.
