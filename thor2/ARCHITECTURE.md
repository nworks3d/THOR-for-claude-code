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
- `model/src/shell/entry.rs`: `segments` - read a shell or PowerShell command into the simple commands it runs, nested ones included. Do not hand-roll a command scanner.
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
