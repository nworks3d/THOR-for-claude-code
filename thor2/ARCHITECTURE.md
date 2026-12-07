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
- `core/src/process.rs`: `without_console_window`, `spawn_detached_without_console_window` - start every program through these so Windows shows no console window; a program that outlives its hook is started by the second, which also keeps the hook's pipes from leaking into it. `output_within` runs a program under a time limit (stdin fed, both pipes read) so a hung git cannot hold a hook.
- `core/src/sidecar.rs`: `beside`, `named_after` - the path of a file kept next to the memory file (a fixed name, or one named after the memory file).
- `core/src/event_store/heads.rs`: `kept_heads_fingerprint` - the key a list derived from the live items is kept under; `None` means work it out and keep nothing.
- `core/src/json_config.rs`: `strip_bom` - read a JSON file that may start with a byte-order mark.
- `model/src/claude_dirs.rs`: `home_dir`, `config_dir_var`, `settings_file`, `state_file`, `projects_dir`, `eval_command_file` - where Claude Code keeps its files. The only place the home folder and `CLAUDE_CONFIG_DIR` are read.
- `model/src/shell/entry.rs`: `segments` - read a shell or PowerShell command into the simple commands it runs, nested ones included. Do not hand-roll a command scanner.
- `model/src/secrets.rs`: `find` - recognise a real secret token in a text.
- `serve/src/deliver.rs`: `redact_secrets` - blank the secrets of a text before it is stored.
- `serve/src/store_dir.rs`: `write`, `write_always`, `write_durable`, `lock`, `lock_path_of`, `read_json_for_update`, `update_json` - the state files beside the memory: write them, lock a read-modify-write (`update_json` does the whole locked update of one JSON file), and read one that may be damaged.
- `serve/src/trace.rs`: `point` - the one stderr tracer (`THOR_HOOK_TRACE`); add a point, not a second tracer.
- `serve/src/failing_run.rs`: `read_state`, `still_tried`, `quoted_reason`, `date` - what the session-start and doctor lines about a failing scheduled run share.
- `mcp/src/secret.rs`: `refuse_a_secret` - the first step of every writing tool; refuses a call that carries a real secret.
- `ops/tests/common/mod.rs`: `InHome` - run a program in a test's own home folder with `CLAUDE_CONFIG_DIR` removed.

## The core crate: the event store and the backup, file by file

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
- `core/src/backup/lock.rs`: the run lock (an operating-system lock on a file in `.git`) that keeps two backups apart.
- `core/src/backup/export.rs`: the log as JSONL segments.
- `core/src/backup/restore.rs`: replaying a backup into an empty store.
- `core/src/backup/tests/`: the unit tests, one file per behaviour.
- `core/src/time.rs`: `now_unix`, `iso8601_from_unix`, `unix_from_iso8601` - the clock and its text form; `serve::time` and `model::served` re-export it.
- `core/src/event_store/reads.rs`: `log_tip` - the log's highest seq (0 when empty), with the read error kept; never compute it as `get_next_seq() - 1`.

## The codeindex and library crates, file by file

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

## The model crate: gate, shell, check, checkout and item

Each of these five files is a hub that holds the module docs, the imports its
parts share, the module declarations and the re-exports that keep every public
path as it was. A part starts with `use super::*;`, and an item shared between
parts is `pub(crate)`.

- `model/src/gate.rs`: the write gate's docs, the module list and the re-exports of `model::gate`.
- `model/src/gate/refusal.rs`: the `Refusal` type and `MAX_TEXT_CHARS`.
- `model/src/gate/target_binding.rs`: the shape of a binding: bare role names, hosts, paths, routes, moments, unbound and project-only items.
- `model/src/gate/check_shape.rs`: the shape of a check: literal lists, the `requires` trigger and its answers.
- `model/src/gate/source_refs.rs`: a text that names a source file or a line number, and `candidate_literal`.
- `model/src/gate/teeth_text.rs`: what a text and a reason say about their own teeth: `teeth_triggers`, `reason_names_its_subject`, the last-sentence cut.
- `model/src/gate/shape.rs`: the secret ground, `shape_problems` and how several problems become one refusal.
- `model/src/gate/declare.rs`: `declare`, `declare_carried`, `declare_inner` and the teeth-answer grounds.
- `model/src/gate/machine_section.rs`: the machine section of an evaluation report: its markers, revisions and the ground that keeps it unedited.
- `model/src/gate/revise.rs`: `revise`, `retract` and the refusal of a dropped field.
- `model/src/gate/weakening.rs`: `ClearedFields`, `Weakening`, `weakenings`, `revise_weakening`, `revise_refusals`, the widened weakenings and the owner-rule loosening.
- `model/src/gate/opposition.rs`: two checks that contradict each other: `opposing_literals`, `check_opposition`.
- `model/src/gate/build_check.rs`: `build_check` and `build_check_exempt`, the flat arguments turned into one `Check`.
- `model/src/gate/warnings.rs`: `Warning` and the observations that never block a write.
- `model/src/gate/naming.rs`: a check names its literals in the text: `check_names_its_literals`, `a4_ground`, `shorter_literal`.
- `model/src/gate/candidates.rs`: the literals a text offers as teeth: `teeth_candidates`, `aside_tokens`, `Candidate`, `TWO_TRACK_GROUND_CODES`.
- `model/src/gate/tests/`: the gate's unit tests, one file per behaviour; `mod.rs` holds the fixtures more than one file uses.
- `model/src/shell.rs`: the command reader's docs, the module list and the re-exports of `model::shell`.
- `model/src/shell/segment.rs`: `Dialect`, `Segment`, `Redirect`, `Masked`, the limits and `call_segments`.
- `model/src/shell/entry.rs`: `segments`, `tool_segment` and `tool_segment_with_fields`.
- `model/src/shell/cd_effect.rs`: how `cd`, `pushd`, `popd`, the PowerShell location commands and `git -C` change the folder a command runs in.
- `model/src/shell/groups.rs`: the folder stack and the brace, loop and `if` groups the reader keeps while it walks a command.
- `model/src/shell/collect.rs`: `collect`, which turns the scanned commands into segments, and the compound openers.
- `model/src/shell/head.rs`: which words are the program: wrappers, assignments, `skip_wrapper`, `head_and_program`.
- `model/src/shell/search_patterns.rs`: the patterns a grep-like command searches for, so they are not read as calls.
- `model/src/shell/wrapped.rs`: masked readings and the commands inside `bash -c`, `docker exec` and `ssh`.
- `model/src/shell/scanner.rs`: `Raw`, `Pending`, `Scanner`, `Memo` and the scanner's character methods.
- `model/src/shell/scan_ends.rs`: the scanner methods that find where a nested construct closes.
- `model/src/shell/scan_constructs.rs`: the scanner methods for quotes, substitutions, arithmetic, here-strings and heredocs.
- `model/src/shell/scan_loop.rs`: the scanner's `run` and `scan`.
- `model/src/shell/anchors.rs`: whether an anchor reaches a segment: `anchor_reaches`, `reaches_any`, `ReachIndex`.
- `model/src/shell/calls.rs`: `reaches_call`, `names_a_tool`, `bounds_a_loop` and the help, dry-run and what-if calls that do nothing.
- `model/src/shell/env.rs`: `env_before` and `expand_vars`, the variables set earlier in a command.
- `model/src/shell/literals.rs`: finding a literal in a text at a word boundary, with its case rules and flag clusters.
- `model/src/shell/input_fields.rs`: the `key=value` fields of a tool call, `exempt_call` and the absolute-path answer.
- `model/src/shell/sites.rs`: where a literal or a trigger sits in a segment: `literal_site`, `literal_in`, `trigger_in`.
- `model/src/check.rs`: the check runner, `run` and `run_absolute`, with its bounded file reads; `model/src/check/tests.rs` holds its unit tests.
- `model/src/checkout.rs`: the project and working-copy resolver's docs, the module list and the re-exports of `model::checkout`.
- `model/src/checkout/project.rs`: which project a folder is in: marker files, `resolve_project`, scope matching.
- `model/src/checkout/roots.rs`: git roots, plain roots, too-broad folders, linked worktrees, `registered_checkout`, `validate_checkout`.
- `model/src/checkout/git_read.rs`: remote URLs in their one normal form and the small git reads (`git`, `head_commit`, `in_blob`, `default_branch`).
- `model/src/checkout/file_places.rs`: the places a file-check rule is anchored at: `crowded_file_anchor`, `full_file_place`, `check_root`, `read_time_blocker`.
- `model/src/checkout/tests/`: the unit tests, one file per behaviour.
- `model/src/item.rs`: the item kinds, bindings, checks and the standing-block limits; `model/src/item/tests.rs` holds its unit tests.

## The model crate: the store files that were split

- `model/src/store/filing.rs`: the live-item reads, `FilingContext` and the refusal texts of an evaluation filing.
- `model/src/store/frozen_writes.rs`: the writes frozen by an open evaluation: `write_door`, `FrozenWrites` and who is credited.
- `model/src/store/filing_report.rs`: `check_evaluation_report_filing` and the typed-header and filed-report reads.
- `model/src/store/machine_facts.rs`: the facts the machine section of a report states: summary, log-at-a-seq, hook faults and health.
- `model/src/store/false_blocks.rs`: the false-block sweep: refusal outcomes, the ranking and the lines it prints.
- `model/src/store/tests/`: the store tests, one file per behaviour; `mod.rs` holds the fixtures more than one file uses.

## The serve crate: the serve binary, file by file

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

## The serve crate: the absent guard, file by file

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
  - `attest/tests.rs`, `write_tests.rs`, `clock_tests.rs`, `owner_words_tests.rs`: the unit tests.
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
- `serve/src/input/clamp.rs`: the limits on a hook payload: a too long working folder or prompt is cut, the text of a tool call never.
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
- `serve/src/pin_sync.rs`: the record of which pinned notes a session was handed, and what a typed prompt hands over when one changed (`current`, `record_start`, `at_prompt`).
- `serve/src/instruction_sync.rs`: the record of which instruction files (CLAUDE.md and the like) a session saw, with snapshots of their text, and what a typed prompt hands over when one changed (`instruction_files`, `record_start`, `at_prompt`, `changed_lines`).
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
- `serve/src/work_folders/copies.rs`: the `Copied into repos:` marker of a tool's README and `outdated_copy_lines`, which names a repo-root file that differs from the shared tool's.
- `serve/src/work_folders/cache_lines.rs`: the overview cache, and the session-start and doctor lines built from both folders.
- `serve/examples/guard_acceptance/`: the write-guard acceptance run; `fixtures.rs` builds the rules and files, `cases.rs` holds the cases.
- `serve/examples/check_lint/` and `serve/examples/redundancy_gate/`: each example is a `main.rs` with its tests in `tests.rs`.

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
