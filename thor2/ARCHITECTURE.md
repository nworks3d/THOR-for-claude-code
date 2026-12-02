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

## The serve crate: evaluation session, filing, usefulness and lookup, file by file

`serve/src/eval_session.rs`, `serve/src/eval_filing.rs`, `serve/src/usefulness.rs`
and `serve/src/lookup.rs` each hold the module docs, the shared imports, the
module declarations and the `pub use` lines that keep the public paths
(`serve::eval_session::...`) as they were. Each file below starts with
`use super::*;`, and an item shared between files is `pub(crate)`. Unit tests sit
in files of their own (first line `#![cfg(test)]`), one file per behaviour.

- `serve/src/eval_session/commands.rs`: the evaluation command names, the owner's extra names, the retired handover sidecar, and the readers of a prompt or tool call that starts an evaluation.
- `serve/src/eval_session/start.rs`: `open_evaluation`, the time boxes, `start`, `try_begin`, `decide` and `resume` - how an evaluation starts and how its pass is bounded.
- `serve/src/eval_session/candidates.rs`: the rules the machine pass looks at, the call each one hands to the agent, and `try_one`, which decides one rule.
- `serve/src/eval_session/points.rs`: the open points the machine writes for what only the owner can lift, and the refresh of the old full-place points.
- `serve/src/eval_session/machine_pass.rs`: `machine_pass`, its time-boxed body and the sweep it freezes.
- `serve/src/eval_session/fired.rs`: where an item fired (the prompt excerpts and the per-item fired lines).
- `serve/src/eval_session/note_budget.rs`: the start note's size budget, the caps per list, the fit-to-budget loop and the short-evaluation lines.
- `serve/src/eval_session/note_sections.rs`: `render_note` and one function per section of the start note.
- `serve/src/eval_session/ask.rs`: the start note as handed out, the ask that carries it, `short_ask`, `continue_note` and `void`.
- `serve/src/eval_session/tests.rs`: the command, start, note and filing-id tests; `pass_tests.rs` holds the fixtures of the machine pass tests and `pass_tests/` one file per behaviour.
- `serve/src/eval_filing/transcript.rs`: what the validator reads from a session transcript (format drift, the filing call, the start note shown).
- `serve/src/eval_filing/validate.rs`: `validate`, `check` and `judge`, the verdict on one filed report, and the report THOR files itself for an empty evaluation.
- `serve/src/eval_filing/machine_filed.rs`: the judgement of a report THOR filed itself, the verdict shares and the carry of open points.
- `serve/src/eval_filing/records.rs`: recording a validation, the live evaluation reports and which of them count.
- `serve/src/eval_filing/skew.rs`: the tool server build notes, the checker version and the restart the session is told to make.
- `serve/src/eval_filing/rot.rs`: what an evaluation left open and the rot that keeps a project on the daily rhythm.
- `serve/src/eval_filing/fixture.rs`: the test support other crates use to file an evaluation that counts.
- `serve/src/eval_filing/tests.rs`: the fixtures of the validator tests; `tests/` holds one file per behaviour.
- `serve/src/usefulness/marks.rs`: the useful and noise folds over the log, and the noise tally since the last useful mark.
- `serve/src/usefulness/judgement_debt.rs`: judgement debt - what was served and still owes a verdict, and the counts and names of it.
- `serve/src/usefulness/eval_cadence.rs`: the evaluation debt rules - the cadence, the rot clause, the weekly floor and when a project is due.
- `serve/src/usefulness/eval_clock.rs`: the project clock, the Stop decision, the minutes a session worked and the plain-words date helpers.
- `serve/src/usefulness/session_work.rs`: the hook events a session's work is counted from and how the work accrues and resets.
- `serve/src/usefulness/eval_state.rs`: the evaluation debt sidecar - its state types, the locked read and every writer.
- `serve/src/usefulness/` also holds the unit tests of those parts, one `*_tests.rs` file each.
- `serve/src/lookup/search.rs`: `LookupHit`, `search` and `search_with_expired`, the plain text search.
- `serve/src/lookup/literal.rs`: the literal leg - stem and id matching and `literal_leg`.
- `serve/src/lookup/catalog.rs`: the scope catalog, the scope menu and the scope filters.
- `serve/src/lookup/filters.rs`: the kind and scope filters of a lookup, the evaluation reports left out, and the kind name parsing.
- `serve/src/lookup/by_key.rs`: the door that serves a Lookup item by its key.
- `serve/src/lookup/ranking.rs`: the meaning-search ranking: BM25, the fused scores and `rank_literal_and_extras` (feature `semantic`).
- `serve/src/lookup/meaning.rs`: `search_best_effort`, its cached form and the meaning setup.
- `serve/src/lookup/explain.rs`: `explain_best_effort` and the answer types that say why a hit came.
- `serve/src/lookup/code_lookup.rs`: the code-index answers: `search_code`, `where_used`, `outline` and the provenance lines.
- `serve/src/lookup/` also holds the unit tests of those parts, one `*tests.rs` file each.
- `serve/tests/evaluation_debt_stop_hook/`: the end-to-end tests of the evaluation debt Stop hook; `main.rs` declares the files and `fixtures.rs` holds the sandbox and payload helpers.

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
