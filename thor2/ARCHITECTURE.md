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

## The serve binary, file by file

`serve/src/bin/serve.rs` holds the program's docs, the imports every file shares, the
`Cli` and `Command` definitions, the argument parsing, `main` and `open_store_or_die`.
Its modules sit in `serve/src/bin/serve/` and are declared there with a `#[path]`
attribute; each starts with `use super::*;`, and an item shared between files is `pub(crate)`.
- `serve/src/bin/serve/hook_entry.rs`: `cmd_hook`, `hook_once`, the preflight and the actor flag, and the panic place.
- `serve/src/bin/serve/hook_inner.rs`: `hook_inner`, which reads the payload and the session and hands each event to one of the three files below.
- `serve/src/bin/serve/hook_stop.rs`: the Stop event: the response guard, the capture check, the debts, the stale-rule guard, the evaluation hold.
- `serve/src/bin/serve/hook_session.rs`: the SessionStart event and the UserPromptSubmit event.
- `serve/src/bin/serve/hook_pre_tool.rs`: the PreToolUse event (also the default for an unknown event name): the guards, then the notes bound to the call.
- `serve/src/bin/serve/hook_output.rs`: `HookOutput` and its JSON form.
- `serve/src/bin/serve/payload.rs`: reading a hook payload: subagent and owner-reads-the-answer checks, the turn view, the session id and the session kind.
- `serve/src/bin/serve/person_line.rs`: the plain line for the person that rides on a hook answer.
- `serve/src/bin/serve/startup_notices.rs`: the project of the working folder, the sibling programs, the stale tool server lines and the decay notice.
- `serve/src/bin/serve/pre_tool_guard.rs`: the PreToolUse guard block, the owner's words that let a refused call through, and the guard staleness records.
- `serve/src/bin/serve/stop_guards.rs`: the Stop checks of the stale-rule guard and the turn-violation guard.
- `serve/src/bin/serve/stop_debts.rs`: the changelog line and the setup and tidy-step debts.
- `serve/src/bin/serve/capture_hooks.rs`: the capture flag, the capture Stop check, the capture mode and the capture sink.
- `serve/src/bin/serve/crowding.rs`: the crowding debt, the session watermark and the check whether a write reached a block.
- `serve/src/bin/serve/eval_ask.rs`: the evaluation debt, the skill-call answer and the evaluation ask text.
- `serve/src/bin/serve/eval_stop.rs`: the evaluation at a Stop: the hold after an ask, the worker hand-over and the Stop decision.
- `serve/src/bin/serve/turn_marks.rs`: the per-turn marks, the once-per-session lines and the no-project line and hold.
- `serve/src/bin/serve/moments.rs`: the remember moment: which tool calls count as one.
- `serve/src/bin/serve/check_rows.rs`: the rows of `check --json`.
- `serve/src/bin/serve/cmd_serving.rs`: `check`, `why`, `session-start` and `prompt`.
- `serve/src/bin/serve/cmd_search.rs`: `search` and `lookup-key`, and the reply text of a search.
- `serve/src/bin/serve/cmd_code.rs`: `search-code`, `where-used` and `outline`.
- `serve/src/bin/serve/cmd_status.rs`: `status` and the vector sidecar commands.
- `serve/src/bin/serve/cmd_reports.rs`: `inventory`, `said`, `thor-changes` and `audit`.
- `serve/src/bin/serve/cmd_rules.rs`: `sweep`, `mark` and `retest`.
- `serve/src/bin/serve/tests/`: the unit tests, one file per behaviour.

## The absent guard, file by file

`serve/src/absent_guard.rs` holds the module docs, the shared imports, the module
declarations and the `pub use` re-exports that keep the public API in one place.
Each file starts with `use super::*;`, and an item shared between files is `pub(crate)`.
- `serve/src/absent_guard/block_marker.rs`: the per-session marker of what was already refused, and the key of an attempt.
- `serve/src/absent_guard/proposal.rs`: what a call is about to write or run: the content, the content after an edit, the command.
- `serve/src/absent_guard/content_guard.rs`: the file-content guard: a forbidden or missing literal in a write, with the quoted context and the refusal text.
- `serve/src/absent_guard/requires.rs`: the `requires` check: a trigger in a call that needs an answer, and the owner's go.
- `serve/src/absent_guard/forbidden.rs`: the forbidden-literal check that needs no file, and the shell comments and profile handling it reads.
- `serve/src/absent_guard/location_guard.rs`: the guard of a protected path or directory.
- `serve/src/absent_guard/dir_guard.rs`: the guard of a directory-anchored content rule and of a check path that is a directory.
- `serve/src/absent_guard/command_guard.rs`: the guard of a command-anchored rule.
- `serve/src/absent_guard/classify.rs`: `Verdict` and the classifiers that decide whether a fact is a prohibition or advice.
- `serve/src/absent_guard/staleness.rs`: the records of a rule whose check could not run, and the readers of them.
- `serve/src/absent_guard/tests/`: the unit tests, one file per guard.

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
