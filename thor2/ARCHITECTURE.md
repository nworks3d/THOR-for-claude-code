# Architecture

A map of the workspace, for anyone (person or assistant) who is about to write
code here. Read it before adding a helper: most of what a change needs already
exists, and a second copy of it is how a codebase gets messy.

## The crates, and what each may depend on

The workspace is a stack. A crate may use the crates above it in this list and
never one below it; Cargo refuses a cycle, and the order below is the one the
`Cargo.toml` files give.

| Crate | What it is for | May depend on |
| --- | --- | --- |
| `core` (`thor-core`) | The append-only event log (SQLite), its hash chain, the backup and the copy mode, and the small file and process helpers every other crate shares. | nothing in the workspace |
| `intent` | The closed vocabulary of actions (commit, push, publish, ...) and how a command or a path is read as one. | nothing in the workspace |
| `library` | The second lane: everyday knowledge, apart from the code lane. | nothing in the workspace |
| `model` | Items (rules, orientations, reports), the write gate, checks, the shell lexer and the places Claude Code keeps its files. | `core`, `intent` |
| `codeindex` | A git-derived index of the code: search, who uses a symbol, what a file declares. | `core` |
| `serve` | Everything that runs at a hook: session start, the moment of action, the Stop, the guards, the evaluation, the `serve` program. | `core`, `intent`, `model`, `codeindex` |
| `mcp` | The tool server an assistant writes and reads the memory through. | `core`, `model`, `serve`, `library` |
| `ops` | Install, uninstall, doctor, the backup and the sync between machines. | `core`, `intent`, `model`, `codeindex`, `serve`, `mcp`, `library` |

A helper belongs in the lowest crate that every one of its users depends on.

## Shared helpers - use these, never write your own

One line each. If you are about to write something that looks like one of them,
call it instead; if it almost fits, extend it. The test `ops/tests/structure_gate.rs`
checks that every path and name below exists.

- `core/src/file_write.rs`: `write_in_one_piece`, `write_in_one_piece_durably` - replace a whole file so a reader never sees half of it (temporary file, then a rename that is retried). Never `std::fs::write` over a file other programs read.
- `core/src/process.rs`: `without_console_window`, `spawn_detached_without_console_window` - start every program through these so Windows shows no console window; a program that outlives its hook is started by the second, which also keeps the hook's pipes from leaking into it.
- `core/src/sidecar.rs`: `beside`, `named_after` - the path of a file kept next to the memory file (a fixed name, or one named after the memory file).
- `core/src/event_store.rs`: `kept_heads_fingerprint` - the key a list derived from the live items is kept under; `None` means work it out and keep nothing.
- `core/src/json_config.rs`: `strip_bom` - read a JSON file that may start with a byte-order mark.
- `model/src/claude_dirs.rs`: `home_dir`, `config_dir_var`, `settings_file`, `state_file`, `projects_dir`, `eval_command_file` - where Claude Code keeps its files. The only place the home folder and `CLAUDE_CONFIG_DIR` are read.
- `model/src/shell.rs`: `segments` - read a shell or PowerShell command into the simple commands it runs, nested ones included. Do not hand-roll a command scanner.
- `model/src/secrets.rs`: `find` - recognise a real secret token in a text.
- `serve/src/deliver.rs`: `redact_secrets` - blank the secrets of a text before it is stored.
- `serve/src/store_dir.rs`: `write`, `write_always`, `write_durable`, `lock`, `lock_path_of`, `read_json_for_update` - the state files beside the memory: write them, lock a read-modify-write, and read one that may be damaged.
- `serve/src/time.rs`: `now_unix`, `iso8601_from_unix` - the clock and its text form.
- `serve/src/trace.rs`: `point` - the one stderr tracer (`THOR_HOOK_TRACE`); add a point, not a second tracer.
- `serve/src/failing_run.rs`: `read_state`, `still_tried`, `quoted_reason`, `date` - what the session-start and doctor lines about a failing scheduled run share.
- `mcp/src/lib.rs`: `refuse_a_secret` - the first step of every writing tool; refuses a call that carries a real secret.
- `ops/tests/common/mod.rs`: `InHome` - run a program in a test's own home folder with `CLAUDE_CONFIG_DIR` removed.

## How code is written here

- A comment says what the code does and why, in the present tense. Never a date,
  an audit label, a step number, "used to", or the story of how a defect was
  found; that belongs in the commit message and the changelog.
- Search this map and the workspace before adding a helper. A third copy of
  something is extracted; a first or second copy is a reason to look again.
- No `TODO`, `FIXME`, "for now" or "known limitation": fix it, or do not ship it.
- No literal em dash, en dash, minus sign, curly quote or ellipsis character in
  any file; use a hyphen, straight quotes and three dots.
- A change is tested on the crates it touches (`cargo test -p <crate>`) plus
  `cargo clippy --workspace --all-targets -- -D warnings`. The full suite runs in CI.
- `ops/tests/structure_gate.rs` runs with the tests and fails on a history
  comment, a forbidden character, a second copy of a shared helper's job, and a
  map that has gone stale. Fix what it names; do not widen it.
