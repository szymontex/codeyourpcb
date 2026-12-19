# The language server

`cypcb-lsp` is a Language Server Protocol server for `.cypcb` files. It reads
the language with the same parser the command line uses, checks the board with
the same design rules, and answers over stdio - so an editor shows what
`cypcb check` would say, while the file is being written.

This page is checked by a test. `crates/cypcb-lsp/tests/the_manual_matches_the_server.rs`
starts the binary, asks it what it can do, and fails if this page and the answer
disagree in either direction - a capability claimed here and missing, or added
to the server and not written down.

## Build and run

```bash
cargo build -p cypcb-lsp --release
./target/release/cypcb-lsp
```

The server talks on stdin and stdout. It takes no options: `--stdio` is
accepted and ignored, because that is what editors habitually pass.

The `server` feature is on by default. It was off for months, and the crate
stopped compiling without anybody being told, so the flag now has to be turned
*off* deliberately (`--no-default-features`) if you want the diagnostics and
hover modules without the binary.

## What it answers

| Request | Capability | What it gives |
|---|---|---|
| Hover | `hoverProvider` | The part, net, footprint, board, zone or trace under the cursor, with its value, its pins and the nets they reach |
| Completion | `completionProvider` | Footprint names, net names, part names, property keys, layer names and top-level keywords. Trigger characters: `.`, space and `"`. Footprint names are the built-ins, the design's own `footprint` blocks and every `source::name` in the nearest `cypcb-library.db`, written the way `cypcb library search` prints them. The index is read once and read again when the file changes, so a `cypcb library import` shows up on the next request |
| Go to definition | `definitionProvider` | From a pin reference or a net name to where that part or net is declared, in the same file |
| Document sync | `textDocumentSync` | Full text on open and on change, and the text again on save |
| Position encoding | `positionEncoding` | What a column counts: `utf-8` when the client offers it in `general.positionEncodings`, otherwise `utf-16`, the protocol's default. Diagnostics, hover, completion and go to definition all convert through one function |

Diagnostics are published on open, on change and on save, without being asked.
They carry two sources:

- `cypcb-parser` - syntax errors, unknown units, unknown component types, each
  on the span that caused it.
- `cypcb-drc` - design rule violations against the fab table `cypcb check`
  uses for the same board, on the line where the part or trace is written. The
  choice of table is described once, under `fab` in `docs/SYNTAX.md`: the
  board's `fab`, else JLCPCB, for the board's layer count. `unconnected-pin` and
  `unrouted-pin` come back as warnings rather than errors: a part exists before
  its net does, and a board being written is not a broken board.
- `cypcb` - a `fab` name this tool does not have, as a warning with the code
  `cypcb::unknown-fab` on the name. The board is still checked, against the
  JLCPCB table for its layer count, and the message names that table.
- `cypcb` - on an `accept` statement: a note with the code `cypcb::accepted`
  for each finding it puts aside, and a warning with the code
  `cypcb::accepts-nothing` when it matches none.

The list is capped at 100 diagnostics per file, with a final entry saying how
many were dropped.

## What it does not answer

None of these is implemented, and none is advertised, so an editor will not
offer them: `semanticTokensProvider`, `referencesProvider`, `renameProvider`,
`documentFormattingProvider`, `codeActionProvider`, `documentSymbolProvider`,
`workspaceSymbolProvider`, `signatureHelpProvider`.

Syntax highlighting therefore does not come from this server. The browser
editor highlights `.cypcb` with its own Monaco grammar, which is a separate
piece of work in `viewer/src/editor/`.

## Connecting an editor

**Neovim**, using the built-in client. Written from the LSP interface above,
not executed - there is no Neovim in this project's build container, so treat
it as a starting point rather than a tested recipe:

```lua
vim.filetype.add({ extension = { cypcb = 'cypcb' } })

vim.api.nvim_create_autocmd('FileType', {
  pattern = 'cypcb',
  callback = function(args)
    vim.lsp.start({
      name = 'cypcb-lsp',
      cmd = { '/path/to/codeyourpcb/target/release/cypcb-lsp' },
      root_dir = vim.fs.dirname(vim.fs.find({ '.git' }, { upward = true })[1]),
    }, { bufnr = args.buf })
  end,
})
```

**VS Code**: no extension ships in this repository. A client has to be written -
a `LanguageClient` with `ServerOptions` pointing at the binary and
`documentSelector: [{ scheme: 'file', language: 'cypcb' }]` - and nobody has
written one. The browser application is not that client: it talks to the engine
through WASM, which `docs/api/lsp-server.md` describes.

**Anything else**: the server is an ordinary stdio LSP server. Point the client
at the binary and give it the `cypcb` language id.

## Verification

```bash
# The binary builds and the protocol tests drive it end to end.
cargo test -p cypcb-lsp

# What the server actually advertises, which the table above has to match.
cargo test -p cypcb-lsp --test the_manual_matches_the_server

# Completion against 10,000 generated index names offers every one, in under
# 85 bytes of answer a name. The size, not a time: it is what serialising and
# parsing the answer cost, and it is the same on every host.
cargo test -p cypcb-lsp --test the_language_server_answers -- completion_over_ten_thousand --nocapture
```

Last verified: 2026-09-27.
