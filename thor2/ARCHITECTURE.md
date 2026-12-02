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

## The serve crate: attest, respond, teeth and write_guard, file by file

Each of these four modules is a file that holds the module docs, the imports every
child shares, the `mod` declarations and the `pub use` re-exports that keep the
public path (`serve::attest::...`) the same. Each child starts with `use super::*;`,
and an item shared between children is `pub(crate)`.

- `serve/src/attest.rs` (children in `serve/src/attest/`): was this refusal or this write a real tool call of this session, answered from its transcript.
  - `attest/transcript.rs`: which files belong to a session, and finding a tool call and its result by id.
  - `attest/refusals.rs`: the verdict of a refusal, self proof, and which refusals count as field evidence.
  - `attest/writes.rs`: the marker a write carries, checking one write call, and recording the verdicts.
  - `attest/hook_faults.rs`: hook faults and note reads found in a transcript, recorded once.
  - `attest/timeline.rs`: the session timeline, the work clock cross-check and the transcript files they read.
  - `attest/routine_reread.rs`: whether the evaluation routine file changed after the session read it.
  - `attest/owner_words.rs`: the owner's typed messages and the text that counts as his.
  - `attest/fixture.rs`: transcript fixtures other crates' tests use to make a refusal count.
  - `attest/tests.rs`, `write_tests.rs`, `clock_tests.rs`, `step_26_tests.rs`: the unit tests.
- `serve/src/respond.rs` (children in `serve/src/respond/`): the response guard that watches the assistant's replies.
  - `respond/rulebook.rs`: a rule, the rulebook beside the store, parsing and the text a rule reads.
  - `respond/turn.rs`: the owner's last prompt and the commands and reads of the turn, from a transcript.
  - `respond/matching.rs`: matching a plain rule against a reply and the reason a block gives.
  - `respond/opt_in.rs`: the opt-in rules: fields, tiers, parsing, and the escapes by position and pattern.
  - `respond/evidence.rs`: checked evidence, a claimed check must name a real commit or line.
  - `respond/reported_speech.rs`: another party's words and negated claims.
  - `respond/language.rs`: the reply language checks and the language the owner chose.
  - `respond/lists.rs`: the list exemption and the first-session list.
  - `respond/verdict.rs`: the reader scope, the reminders, evaluating the opt-in rules and the guard verdict.
  - `respond/tests/`: the unit tests, one file per behaviour; `mod.rs` holds the fixtures more than one file uses.
- `serve/src/teeth.rs` (children in `serve/src/teeth/`): the trial of a rule, is it a rule with a tooth or a note.
  - `teeth/pipeline.rs`: trying a call through the hook's own pipeline.
  - `teeth/forms.rs`: the calls built from a check and trying them.
  - `teeth/replay.rs`: replaying a check over the real calls in the log.
  - `teeth/derivation.rs`: teeth derived from a rule's own text.
  - `teeth/outcome.rs`: the trial history and the types a trial answers with.
  - `teeth/work.rs`: the state of one trial, its small helpers and the entry point `trial`.
  - `teeth/work_forcing.rs`, `work_decide.rs`, `work_steps.rs`: the three parts of the trial's `impl Work`: forcing teeth, the decision, and the smaller steps.
  - `teeth/matcher.rs`: the matcher revision a verdict is recorded under and comparing two verdicts.
  - `teeth/retest.rs`: trying a stored rule again and applying the result.
  - `teeth/at_write.rs`: the trial at the write gate and the refused-write record.
  - `teeth/fixture.rs`: the helper other crates' tests use to settle a rule.
  - `teeth/tests/`: the unit tests, one file per outcome; `mod.rs` holds the fixtures more than one file uses.
- `serve/src/write_guard.rs` (children in `serve/src/write_guard/`): the files only Claude Code and THOR write. The file keeps the entry points `refusal` and `writes_protected`.
  - `write_guard/protected.rs`: what is protected, the other spellings of a path and when a path names one.
  - `write_guard/tokenizer.rs`: reading a shell command into segments and words.
  - `write_guard/command.rs`: judging a whole command: substitutions, heredocs and script blocks.
  - `write_guard/listing.rs`: commands that feed a listing or a shell into a remover, and copies onto a protected path.
  - `write_guard/segment.rs`: judging one simple command.
  - `write_guard/tools.rs`: .NET and PowerShell method calls, sed scripts and the version control tool.
  - `write_guard/forms.rs`, `write_guard/interp.rs`: the pure path and interpreter helpers.
  - `write_guard/tests/`: the unit tests; `mod.rs` holds the fixtures more than one file uses.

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
