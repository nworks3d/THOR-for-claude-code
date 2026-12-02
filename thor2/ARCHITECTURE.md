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

## The serve crate, capture to work_folders

Each module here is a root file `serve/src/<name>.rs` that keeps the module docs, the imports and
the re-exports of its parts, so every public path stays what it was. A part starts with
`use super::*;`, and an item two parts share is `pub(crate)`. The unit tests of a module sit
beside it in `<name>/tests.rs` (or a named test file); a test file that outgrew one file is split
into `<name>/tests/` the same way.

- `serve/src/capture/mode.rs`: the capture tier and mode, the mode config and how the mode is resolved.
- `serve/src/capture/rulebook.rs`: the capture rulebook, its phrase rules, the decision for a prompt and the judge verdict path.
- `serve/src/capture/marker.rs`: the flag marker of an owner decision, its file, pruning and the debt check.
- `serve/src/capture/stop.rs`: the Stop and sink verdicts on a marker, the self-adjudication message and the block texts.
- `serve/src/copy_eval/attestation.rs`: the copy attestation record, its digest, check and verification.
- `serve/src/copy_eval/session.rs`: finding the connector and the filing of a report in a session transcript.
- `serve/src/copy_eval/stop.rs`: the copy's weekly-check state and `copy_stop`, the ask and the proof it holds a turn for.
- `serve/src/copy_eval/settle.rs`: the pending queue of a copy's report and proof at the main machine, and `settle`.
- `serve/src/corpus/rows.rs`: the size limits, the call and reply rows and how a row is clipped and scrubbed.
- `serve/src/corpus/store.rs`: appending, pruning and reading the call and reply files.
- `serve/src/corpus/slice.rs`: the read cursor of a transcript file and `read_slice`, which turns it into call rows.
- `serve/src/corpus/record.rs`: `read_replies`, the backfill and the recording of the transcripts into the corpus.
- `serve/src/guard_verdict/entry.rs`: the entry points of the guard: `pre_tool`, `file_write`, `command` and `requires`.
- `serve/src/guard_verdict/projects.rs`: the project a command segment works in and the scratch folder it made.
- `serve/src/guard_verdict/live_pool.rs`: `Live`, the live items and candidate pools one guard call reads.
- `serve/src/guard_verdict/paths.rs`: reading a path, a working folder and the fields of a tool input.
- `serve/src/guard_verdict/judged_path_tests.rs`, `serve/src/guard_verdict/tool_input_values_tests.rs`, `serve/src/guard_verdict/field_token_shape_tests.rs`: the unit tests of the path and tool-input readers.
- `serve/src/input/clamp.rs`: the limits on a hook payload and how an over-long text is cut.
- `serve/src/input/shell_writes.rs`: what files a shell command writes, read from its segments.
- `serve/src/input/extreme_input_tests.rs`: the tests of the payload limits.
- `serve/src/inventory/places.rs`: which folders are broad, system or scratch places, and the folder-name comparison.
- `serve/src/inventory/sessions.rs`: reading the earlier sessions and building the `Inventory`.
- `serve/src/inventory/snapshot.rs`: the snapshot of loose files and what has vanished since.
- `serve/src/inventory/render.rs`: the inventory as text and the digest of one session.
- `serve/src/prove/reality.rs`: what the log and the file history say about a rule (`Reality`, `bitten`).
- `serve/src/prove/proof.rs`: the trial of a rule's check, per check kind (`prove`, `prove_clean`).
- `serve/src/prove/teeth_box.rs`: the teeth label of a rule and the hint that goes with it.
- `serve/src/rank/route_tests.rs`, `serve/src/rank/tests/`: the ranking tests, one file per behaviour (projects, moments, targets, read-only calls, ordering).
- `serve/src/route_probe/rows.rs`: the literals of a rule, what one recorded call reached, and its example and missing binding.
- `serve/src/route_probe/gaps.rs`: probing the rules against the calls and the gaps found.
- `serve/src/route_probe/disk.rs`: the scripts a call runs, read from disk, and `probe_with`.
- `serve/src/route_probe/lines.rs`: the gaps as text and the lines the evaluation shows.
- `serve/src/said/collect.rs`: finding the owner's messages in the transcripts of one project.
- `serve/src/said/resume.rs`: the time-boxed, resumable collection and its progress.
- `serve/src/said/cursor.rs`: the cursor, the freeze at the start of an evaluation and the printed list.
- `serve/src/said/evidence.rs`: recognising that a command printed the list and recording that evidence.
- `serve/src/session_start/render.rs`: the pinned-note block, its byte budget and the note for what does not fit.
- `serve/src/session_start/extras.rs`: the lines the start adds after the notes (recent facts, shared and project extras, open points).
- `serve/src/session_start/headless.rs`: attended and headless sessions, what a headless start leaves out and the compact reminder.
- `serve/src/shell/tests/`: the shell reader's tests (compound shapes, boundaries, the scanner, folders, PowerShell, requires answers, exemptions).
- `serve/src/sweep/state.rs`: the sweep's kept state, `Judge` and the fingerprint of a rule.
- `serve/src/sweep/rows.rs`: excerpts of a call, the options, the report types and the times a rule changed.
- `serve/src/sweep/calls.rs`: `run` and the replay of the recorded calls through the guard.
- `serve/src/sweep/replies.rs`: the replay of the recorded replies through the answer rulebook.
- `serve/src/sweep/report.rs`: building the report, its doctor and detail lines and `would_refuse_note`.
- `serve/src/thor_bugs/findings.rs`: the signals, the findings and the text of each one.
- `serve/src/thor_bugs/book.rs`: the candidate book, the mode file, the hook panics and the upsert of a finding.
- `serve/src/vectors/split_tests.rs`: the tests of the splitting of a text for embedding.
- `serve/src/work_folders/settings.rs`: the work-folders settings file, folder checks and the time-boxed reader.
- `serve/src/work_folders/temp.rs`: the temp-until-live folder and what is judged old or live there.
- `serve/src/work_folders/tools.rs`: the tools folder, its README summaries and the overview text.
- `serve/src/work_folders/cache_lines.rs`: the overview cache, and the session-start and doctor lines built from both folders.
- `serve/examples/guard_acceptance/`: the write-guard acceptance run; `fixtures.rs` builds the rules and files, `cases.rs` holds the cases.
- `serve/examples/check_lint/` and `serve/examples/redundancy_gate/`: each example is a `main.rs` with its tests in `tests.rs`.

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
