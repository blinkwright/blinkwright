# Connect an assistant over MCP

MCP gives an assistant the tools of Blinkwright directly. The command line works without it, but over MCP the session stays open, long builds tell their progress, and Blinkwright can ask the user.

## Set it up

The program of the assistant starts this command, with the folder of the project:

```text
blinkwright -C /path/to/project mcp --allow control
```

In Claude Code: `claude mcp add blinkwright -- blinkwright -C /path/to/project mcp --allow control`. Most other programs have a file with `command` and `args`:

```json
{ "mcpServers": { "blinkwright": {
  "command": "blinkwright",
  "args": ["-C", "/path/to/project", "mcp", "--allow", "control"] } } }
```

If the program does not find the command, give the whole path. On a Mac it is `/Applications/Blinkwright.app/Contents/Helpers/blinkwright`.

## What it may do

| `--allow` | Means |
| --- | --- |
| `observe` | Only read. This is the default |
| `control` | Also build, halt, step, reset, set breakpoints, use the serial port |
| `modify` | Also write the chip and files of the project, create projects, install tools |

Erasing a chip and changing option bytes need `modify` and, each time, the yes of the user in a dialog. The assistant cannot answer it.

The user chooses the level. If a tool is refused, say which level it needs and why, and do not look for a way around it.

## Several projects

The server works in the folder where it was started. If that folder holds several projects, `open_project` changes between them, also to one that was just created. Nothing outside of it can be opened.
