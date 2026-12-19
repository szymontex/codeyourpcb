# The MCP server

`cypcb mcp` lets an AI agent use this tool directly. It speaks the Model
Context Protocol over stdio: the agent's program starts it, sends JSON-RPC
messages on stdin, one per line, and reads the answers on stdout.

Every tool runs the command of the same binary that does the work, so an agent
and a person asking about one board read one answer.

`crates/cypcb-cli/tests/the_mcp_server_answers.rs` starts the server, asks for
its tools, and fails if the table below and the answer disagree in either
direction.

## Point a client at it

Build the binary, then give the client its path:

```bash
cargo build -p cypcb-cli --release
```

Claude Code, run in the directory that holds your boards:

```text
claude mcp add cypcb -- /path/to/target/release/cypcb mcp
```

Any client that reads the common JSON configuration, such as Claude Desktop or
Cursor:

```json
{
  "mcpServers": {
    "cypcb": {
      "command": "/path/to/target/release/cypcb",
      "args": ["mcp"]
    }
  }
}
```

A relative path in a call starts from the directory the client started the
server in. A client with no project directory of its own needs full paths.

## The tools

An argument with a question mark may be left out.

| Tool | Arguments | What it does |
|---|---|---|
| `language` | `section?` | The language reference. Without `section`, the list of sections and one whole board |
| `describe` | `file` | Size, layers, components with their places, nets with their pins, and how much copper there is. A `.kicad_pcb` file gives its counts and what could not be read from it |
| `check` | `file` `kind?` `limit?` `preset?` | The design rule check: `ok`, a `summary` by kind, and the violations worst first, 50 of them unless `limit` says otherwise |
| `route` | `fast?` `file` `output?` `preset?` | Routes the board and writes it to a new file. `fast` routes once instead of ranking many cost models |
| `score` | `file` `preset?` | Trace length, vias, violations, shorts, unrouted pins and split nets as numbers |
| `export` | `file` `force?` `house?` `output?` | Writes the Gerber, drill, bill of materials and placement files. A board with copper touching copper is refused unless `force` is set |
| `from_kicad` | `file` `output?` | Writes a `.kicad_pcb` board out as a `.cypcb` design |

`route`, `export` and `from_kicad` write files, and replace files of the same
name. They are announced to the client as tools that do, so a client that asks
before such a call will ask.

An agent edits the `.cypcb` file with whatever its program gives it for editing
files. There is no tool for that here.

## What it does with a call

- **A fault in the board is an answer.** `check` on a board with violations
  succeeds and lists them. A file that cannot be read comes back as a tool
  error carrying the line and the reason, which the model can read and mend.
- **Cancelling stops the work.** A cancelled route is killed, not left to
  finish unseen. So is whatever still runs a second after the client closes
  stdin.
- **Four calls at once.** A fifth is turned away with a message saying so.
- **Long output is cut in the middle** and says how much was left out.

## Protocol versions

Two generations of the protocol are answered, each request in its own:

- **2026-07-28**, where every request states its version in `_meta` and
  `server/discover` lists what the server speaks.
- **2025-11-25, 2025-06-18 and 2024-11-05**, which open with `initialize`.

2025-03-26 is not spoken, because it alone obliges a server to take batches. A
client asking for it is offered 2024-11-05.

The server offers tools. It has no resources, no prompts and no HTTP transport.

## Verification

```bash
# The protocol, every tool, cancelling, leaving, and the table above.
cargo test -p cypcb-cli --test the_mcp_server_answers

# The help, which names the same tools.
cargo run -q -p cypcb-cli -- mcp --help
```

Last verified: 2026-12-19.
