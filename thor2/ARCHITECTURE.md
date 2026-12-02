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
- `mcp/src/secret.rs`: `refuse_a_secret` - the first step of every writing tool; refuses a call that carries a real secret.
- `ops/tests/common/mod.rs`: `InHome` - run a program in a test's own home folder with `CLAUDE_CONFIG_DIR` removed.

## The mcp crate, file by file

`mcp/src/lib.rs` holds the crate docs, the imports every file shares, the module
declarations and the re-exports that keep the public API in one place. Each file
starts with `use super::*;`, and an item shared between files is `pub(crate)`.

- `mcp/src/server.rs`: the `ThorMcpServer` struct, its constructors and `with_*` builders, the capture and read-only-copy helpers, and `tool_router()`, which joins the tool routers below.
- `mcp/src/handler.rs`: the server instructions text and the `ServerHandler` impl.
- `mcp/src/run.rs`: `run`, `run_in` and `run_http`, the ways the server is started.
- `mcp/src/tools_declare.rs`: the `remember` and `revise` tools.
- `mcp/src/tools_standing.rs`: the `pin`, `unpin`, `retract` and `resolve` tools.
- `mcp/src/tools_mark.rs`: the `mark` tool.
- `mcp/src/tools_read.rs`: the `get`, `lookup`, `history` and `status` tools.
- `mcp/src/tools_library.rs`: the `library` and `shelve` tools of the second lane.
- `mcp/src/tools_code.rs`: the `where_used`, `outline` and `search_code` tools.
- `mcp/src/args.rs`: the argument struct of every tool.
- `mcp/src/arg_shapes.rs`: the readers that turn a loosely shaped argument (targets, string lists, `always`) into the typed one, with the shape named when it is wrong.
- `mcp/src/secret.rs`: `RawArgs`, the secret scan of a call, and the `refuse_a_secret!` macro.
- `mcp/src/stamp.rs`: the `Stamp` a write call carries and the identity constants of its writes.
- `mcp/src/failed_call.rs`: the failed-call flag and `is_refusal_text`, so a refusal reaches the client as an error.
- `mcp/src/capture.rs`: what a replica says instead of writing, `CapturedOutcome`, and `apply_captured`, which replays a captured call at the main machine.
- `mcp/src/checker.rs`: the check that a filed evaluation report would be counted, and the notes of when the server started and which build it is.
- `mcp/src/collections.rs`: the refusal of a write that would open a collection nobody named, and the scope menu it offers.
- `mcp/src/shelf.rs`: the library refusals (a long entry, an unknown shelf, a new shelf only the owner may name).
- `mcp/src/refusals.rs`: the other refusals of a write (reserved tags, a dispute without a reason, a loosening resolve, a check that holds only in a worktree).
- `mcp/src/filing.rs`: the trial of a write, its receipt, the filing context and the refusal text of the gate.
- `mcp/src/pins.rs`: the owner's-message refusals for a pin and the writes that change a pin or a binding.
- `mcp/src/revise_plan.rs`: how a revise call becomes the item it writes (the edit modes, the clear flags, the bindings).
- `mcp/src/warnings.rs`: the notes appended to a successful write and the check suggested for a rule.
- `mcp/src/render.rs`: the text of an answer: the lookup list and its size cap, the history lines, and the code-answer drift line.
- `mcp/src/verdicts.rs`: the mark reply, what the server remembers of each verdict it wrote, and when a revise sets a verdict aside.
- `mcp/src/tests/`: the unit tests, one file per behaviour; `mod.rs` holds the fixtures more than one file uses.
- `mcp/tests/common/mod.rs`, `mcp/tests/evaluation_support/mod.rs`, `mcp/tests/two_tracks_support/mod.rs`: the fixtures the integration tests share (the session and its hooks, the evaluation fixtures, the two-tracks helpers); each large behaviour is split over a pair of test files that mount them.

## The ops crate, file by file

Each parent file below (`health.rs`, `install.rs`, `githooks.rs`, `pull.rs`,
`transport.rs`, `uninstall.rs`) holds its imports, its module declarations and
its re-exports, so the public paths (`ops::health::...`, `ops::install::...`)
are unchanged. A file in its folder starts with `use super::*;`, and an item
shared between files is `pub(crate)`.

`ops/src/health.rs` (the health check; one plain line per component):

- `ops/src/health/summary.rs`: the version line, the short plain summary, the state files set aside, the search-by-meaning line and the work-folder notes.
- `ops/src/health/hook_failures.rs`: the scan of hooks that could not start and the line it becomes, plus the Stop upkeep line.
- `ops/src/health/store_read.rs`: reading the memory file (held-file patience, the shared reading of the log), the store, code index and replica lines, and the write-ahead file line.
- `ops/src/health/program_versions.rs`: tool servers older than the installed programs, programs built from different sources, and the program lines.
- `ops/src/health/backup_ship.rs`: the backup and ship lines and the scheduled-task checks.
- `ops/src/health/maintenance_lines.rs`: the drain refusals, stale left-alone, owner-asked and falsifier lines.
- `ops/src/health/proof.rs`: the proof line (which rules can really refuse).
- `ops/src/health/checkouts.rs`: finding the working copies root and its line.
- `ops/src/health/decay.rs`: the decay check (anchors that no longer exist) and its line.
- `ops/src/health/judgement.rs`: the unjudged line and the judgement debt line.
- `ops/src/health/evaluations.rs`: the evaluation, cadence, work clock, owner queue, batch, open points and answer guard lines.
- `ops/src/health/projects.rs`: the semantic line, split scopes, orphan projects, working copies, standing-rule overflow and contradictions.
- `ops/src/health/teeth.rs`: the teeth line and what it counts (refusals apart, rules taken off the track, rewords after a refusal).
- `ops/src/health/pinned.rs`: the pinned line, the pinned block and the pin exceptions.
- `ops/src/health/gate.rs`: the gate line, the refusal outcomes and the false-block sweep.
- `ops/src/health/crowding.rs`: the crowding probes and lines.
- `ops/src/health/note_hygiene.rs`: dead moment bindings, secrets in notes, command anchors that never fired and the volume lines.
- `ops/src/health/report.rs`: the whole report, the evaluation form of it, the routine-gap note and the gate verdict.
- `ops/src/health/tests/`: the unit tests, one file per area beside the code above; `mod.rs` holds the fixtures more than one file uses.

`ops/src/install.rs` (the installer library):

- `ops/src/install/paths.rs`: where the data folder, the settings file and the tool-server file are by default.
- `ops/src/install/store_and_rulebook.rs`: creating the store and seeding the reply rulebook.
- `ops/src/install/eval_command.rs`: the `/thor-eval` command: rendering, seeding, its record and the copy kept aside.
- `ops/src/install/hooks.rs`: the four hook entries: building, recognising, repointing and writing them in Claude Code's settings.
- `ops/src/install/contract_notes.rs`: the starting notes (`working_contract`) and the setup note.
- `ops/src/install/starter_pack.rs`: the work-habit starter pack and its changelog flow notes.
- `ops/src/install/note_switches.rs`: the switches that store or retract the changelog, helper and starter notes.
- `ops/src/install/seeding.rs`: seeding the notes into a new store and retrying a seeding that was cut off.
- `ops/src/install/tool_server.rs`: registering the tool server in `~/.claude.json`.
- `ops/src/install/project_marker.rs`: the project marker file and the record that a project was opened.
- `ops/src/install/registration.rs`: registering a checkout as a project's working copy, and its refusals.
- `ops/src/install/tests/`: the unit tests, one file per area.

`ops/src/bin/install.rs` is the `install` program: its `main` and the module declarations.

- `ops/src/bin/install/cli.rs`: the command line (`Cli`) and the environment readers.
- `ops/src/bin/install/copy_and_hooks.rs`: the second-machine copy install and the machine-wide git hooks.
- `ops/src/bin/install/switches.rs`: the on and off commands for connections, git hooks, reply rules, helpers, starter rules and the changelog flow.
- `ops/src/bin/install/settings.rs`: the commands for work folders, language, recording, backup, weekly check, plan and mode.
- `ops/src/bin/install/register.rs`: reading a project's code, registering a checkout and the closing lines.
- `ops/src/bin/install/commands.rs`: the tidy and uninstall commands and the switch a run records.
- `ops/src/bin/install/dispatch.rs`: `run`, which reads the command line and does the whole setup.
- `ops/src/bin/install/tests/`: the unit tests.

The other split files keep their code in the parent file and move only the tests:

- `ops/src/githooks/tests/`, `ops/src/pull/tests/`, `ops/src/transport/tests/`, `ops/src/uninstall/tests/`: the unit tests of the file of the same name, one file per area.
- `ops/tests/release_smoke.rs`: the fresh-install smoke test; `ops/tests/release_smoke/support.rs` holds the harness and `install_steps.rs`, `mcp_steps.rs` and `topic_steps.rs` hold its steps.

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
