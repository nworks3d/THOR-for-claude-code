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
- `core/src/event_store/heads.rs`: `kept_heads_fingerprint` - the key a list derived from the live items is kept under; `None` means work it out and keep nothing.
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

## The event store and the backup, file by file

`core/src/event_store/mod.rs` holds the imports every file shares, the `EventStore`
struct and the module declarations; each file starts with `use super::*;` and an item
shared between files is `pub(crate)`. The public API is re-exported from `mod.rs`.

- `core/src/event_store/event.rs`: `Event`, `ShippedEvent`, `EventKind`, the conflict types and `IngestOutcome`.
- `core/src/event_store/canonical.rs`: the canonical text of an event and its hash.
- `core/src/event_store/rows.rs`: the column list, the row-to-event reader, the binding rows read out of an item body, the seq and hash helpers and `insert_event`.
- `core/src/event_store/open.rs`: `new`, `open_existing`, `open_read_only`, `in_memory`, and the WAL size cap.
- `core/src/event_store/schema.rs`: the schema, the heads projection upkeep, the item-binding projection and the full-text index sync.
- `core/src/event_store/heads.rs`: the reads and checks of the heads projection (`projected_*`, `kept_heads_fingerprint`, `verify_heads_projection`).
- `core/src/event_store/append.rs`: `append_event`, `append_resolve*`, `append_mutate_checked`, `append_created_unique`, `append_created_unless_live`.
- `core/src/event_store/reads.rs`: the reads of the log: by uuid, entity, kind, session and seq, the per-session memo, the verdict and firing reads.
- `core/src/event_store/ingest.rs`: `truncated_copy`, `ingest_batch`, `heal_fts_in_full` and the raw connection accessors.
- `core/src/event_store/fts.rs`: `verify_fts_projection`, `verify_fts_integrity`, `rebuild_fts`.
- `core/src/event_store/tests/`: the unit tests, one file per behaviour.
- `core/src/backup/mod.rs`: the size limits and `Sizes`; the files below do the work.
- `core/src/backup/git.rs`: starting git (`command`, the run limits, `run_git`), the failure text and the media-gate exemption.
- `core/src/backup/target.rs`: where a backup goes: the remotes, the upstream, `resolve_target` and the commit-age reads.
- `core/src/backup/run.rs`: `backup_to_repo`, `backup_to_remote`, `backup_to_repo_sized` and the push of unpushable commits.
- `core/src/backup/lock.rs`: the run lock that keeps two backups apart.
- `core/src/backup/export.rs`: the log as JSONL segments.
- `core/src/backup/restore.rs`: replaying a backup into an empty store.
- `core/src/backup/tests/`: the unit tests, one file per behaviour.

## The code index and the library, file by file

- `codeindex/src/store/mod.rs`: `CodeIndexError`, the `Store` and its open and write methods.
- `codeindex/src/store/build.rs`: `build_full`, `refresh` and the per-file reread.
- `codeindex/src/store/provenance.rs`: the commit and checkout an index was read at, and `human_status`.
- `codeindex/src/store/search.rs`: `search` and the excerpt around a match.
- `codeindex/src/store/tests/`: the unit tests, one file per behaviour.
- `library/src/lib.rs`: the crate docs, the limits, the `Library` struct and the module declarations.
- `library/src/types.rs`: `Refusal`, `Shelf`, `Entry`, `Reached`, `Found` and `default_path`.
- `library/src/shelves.rs`: opening the library, listing and creating shelves, the label counts.
- `library/src/entries.rs`: adding, reading, retiring, revising and moving an entry, the near-duplicate check.
- `library/src/search.rs`: `search` and the word helpers it uses.
- `library/src/health.rs`: the health lines of the library.
- `library/src/transfer.rs`: export to and import from JSONL.
- `library/src/render.rs`: the text of a listing, a shelf, an entry and a search answer.
- `library/src/tests/`: the unit tests, one file per behaviour.

## The model store: the files that were split

- `model/src/store/filing.rs`: the live-item reads, `FilingContext` and the refusal texts of an evaluation filing.
- `model/src/store/frozen_writes.rs`: the writes frozen by an open evaluation: `write_door`, `FrozenWrites` and who is credited.
- `model/src/store/filing_report.rs`: `check_evaluation_report_filing` and the typed-header and filed-report reads.
- `model/src/store/machine_facts.rs`: the facts the machine section of a report states: summary, log-at-a-seq, hook faults and health.
- `model/src/store/false_blocks.rs`: the false-block sweep: refusal outcomes, the ranking and the lines it prints.
- `model/src/store/tests/`: the store tests, one file per behaviour; `mod.rs` holds the fixtures more than one file uses.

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
