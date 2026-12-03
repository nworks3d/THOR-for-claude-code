//! The four channels over the one serving path (`serve` crate's `lib.rs`):
//!
//!   hook Claude Code PreToolUse: JSON on stdin, JSON on stdout, ALWAYS
//!          exit 0, silent on any failure (R5's "read and inject" policy).
//!   check human-facing: what would fire for a given command/file/target.
//!   why everything that applies, including what the block would withhold.
//!   audit declared items vs. their ItemServed history - "declared, never
//!          delivered" as a query, not a thing read off a report by eye.
//!
//! check/why/audit are diagnostic tools for a person and are allowed to
//! report a real error (R5's "write and declare" policy does not apply here
//! either, but "never silent" is still the right instinct for a human-facing
//! tool - only `hook` is required to stay quiet).

use clap::{Parser, Subcommand};
use intent::Action;
use model::item::{Kind, TargetKind};
use serde_json::Value;
use serve::ask_cache::verdict_list_words;
use serve::decay::DecayContext;
use serve::input::ServeInput;
use serve::rank::RankedItem;
use serve::{
    absent_guard, capture, deliver, guard_verdict, judge, lookup, mark, project, prompt, render, respond, session_start,
    stale_guard, status, time, usefulness,
};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use thor_core::event_store::EventStore;

#[path = "serve/capture_hooks.rs"]
mod capture_hooks;
#[path = "serve/check_rows.rs"]
mod check_rows;
#[path = "serve/cmd_code.rs"]
mod cmd_code;
#[path = "serve/cmd_reports.rs"]
mod cmd_reports;
#[path = "serve/cmd_rules.rs"]
mod cmd_rules;
#[path = "serve/cmd_search.rs"]
mod cmd_search;
#[path = "serve/cmd_serving.rs"]
mod cmd_serving;
#[path = "serve/cmd_status.rs"]
mod cmd_status;
#[path = "serve/crowding.rs"]
mod crowding;
#[path = "serve/eval_ask.rs"]
mod eval_ask;
#[path = "serve/eval_stop.rs"]
mod eval_stop;
#[path = "serve/hook_entry.rs"]
mod hook_entry;
#[path = "serve/hook_inner.rs"]
mod hook_inner;
#[path = "serve/hook_output.rs"]
mod hook_output;
#[path = "serve/hook_pre_tool.rs"]
mod hook_pre_tool;
#[path = "serve/hook_session.rs"]
mod hook_session;
#[path = "serve/hook_stop.rs"]
mod hook_stop;
#[path = "serve/moments.rs"]
mod moments;
#[path = "serve/payload.rs"]
mod payload;
#[path = "serve/person_line.rs"]
mod person_line;
#[path = "serve/pre_tool_guard.rs"]
mod pre_tool_guard;
#[path = "serve/startup_notices.rs"]
mod startup_notices;
#[path = "serve/stop_debts.rs"]
mod stop_debts;
#[path = "serve/stop_guards.rs"]
mod stop_guards;
#[path = "serve/turn_marks.rs"]
mod turn_marks;

use capture_hooks::*;
use check_rows::*;
use cmd_code::*;
use cmd_reports::*;
use cmd_rules::*;
use cmd_search::*;
use cmd_serving::*;
use cmd_status::*;
use crowding::*;
use eval_ask::*;
use eval_stop::*;
use hook_entry::*;
use hook_inner::*;
use hook_output::*;
use hook_pre_tool::*;
use hook_session::*;
use hook_stop::*;
use moments::*;
use payload::*;
use person_line::*;
use pre_tool_guard::*;
use startup_notices::*;
use stop_debts::*;
use stop_guards::*;
use turn_marks::*;

#[cfg(test)]
#[path = "serve/tests/mod.rs"]
mod tests;

#[derive(Parser)]
#[command(name = "serve", about = "Select, rank, cap and render items - one path, four channels")]
struct Cli {
    /// Path to the core event-log database.
    #[arg(long, value_parser = thor_core::app_data::parse_db_path)]
    db: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// The real production delivery boundary for surfaces 1 (session start),
    /// 2 (moment of action) and 3 (per prompt): JSON on stdin, JSON on
    /// stdout, exit 0 always, silent on any failure. Branches on the JSON
    /// payload's `hook_event_name` ("SessionStart" / "UserPromptSubmit" /
    /// anything else, treated as a PreToolUse-shaped tool call). A `Stop`
    /// payload from an agent (`agent_id`) whose answer the owner reads
    /// himself may add `"owner_reads_answer": true`: the rules about how an
    /// answer reads to the owner then apply to it, and it stays an agent's
    /// call for everything else.
    Hook {
        /// Say on stderr whether this run could look at all, and exit 2 when it
        /// could not. For a caller that is NOT an assistant harness: the
        /// default silence cannot tell "I looked and nothing applies" apart
        /// from "I could not look", and a program steering a local model has
        /// to know the difference. stdout and the always-zero exit of a normal
        /// run are untouched by this flag.
        #[arg(long)]
        diagnose: bool,
        /// The actor recorded on every delivery (`ItemServed`) this run
        /// makes, in place of the default `usefulness::ASSISTANT_DELIVERY_
        /// ACTOR` ("hook") - for a caller that is NOT an assistant harness
        /// (see that constant's own doc comment for why only ITS firings
        /// are ever judgement debt: an assistant session can be asked "did
        /// this belong where it fired"; a program driving this boundary on
        /// its own was never in the room to answer that). 1 to 32
        /// characters, lowercase ascii letters/digits/dash/underscore only
        /// (`valid_actor_label`) - anything else is the caller's own
        /// mistake, named on stderr in one line, exit 2: not the silent
        /// fail-open this channel otherwise protects for a real payload.
        #[arg(long)]
        actor: Option<String>,
        /// Produce the exact same stdout as a normal run, but record NO
        /// delivery at all, on every arm - for a measurement run that has
        /// to be able to call this boundary hundreds of times with invented
        /// questions and leave no trace in the log. Nothing in the store's
        /// directory changes either: the store is opened read-only and no
        /// state file beside it (evaluation accrual, watermarks, markers) is
        /// written - see `serve::store_dir`. Combines with `--actor`;
        /// neither flag changes anything about the default behaviour (actor
        /// "hook", delivery recorded) when left off.
        #[arg(long)]
        no_record: bool,
    },
    /// What would fire for a given command, file, target or moment (surface
    /// 2 preview - does not count as a delivery).
    Check(TargetArgs),
    /// Everything that applies, including what the block would withhold
    /// (surface 2 preview - does not count as a delivery).
    Why(TargetArgs),
    /// Declared items vs. their delivery history.
    Audit,
    /// Surface 1 preview: every Always item, global plus (optionally) one
    /// project - full, never capped. Does not count as a delivery; only
    /// `hook`'s SessionStart branch does that.
    SessionStart {
        /// The current project's key. Omitted = resolve it automatically
        /// from the current working directory (`serve::project::
        /// resolve_project` - the one place in the workspace that performs
        /// this resolution: a marker file wins, else the git root's
        /// basename, else global-only). Pass this to preview a different
        /// project without changing directory.
        #[arg(long)]
        project: Option<String>,
    },
    /// Surface 3 preview: what a raw prompt resolves to, or nothing. Does
    /// not count as a delivery; only `hook`'s UserPromptSubmit branch does
    /// that.
    Prompt {
        #[arg(long)]
        text: String,
    },
    /// Surface 4 (explicit lookup): free-text search over every live item,
    /// any project, archive kinds (Report/Chunk) included.
    Search {
        query: String,
        /// Narrow the ranking to one or more kinds: rule, orientation, report
        /// or chunk, several at once separated by a comma, and `fires` as
        /// shorthand for every kind that can fire at a moment - which is the
        /// one to use when the fact has to steer an action
        /// (case-insensitive, an obvious plural such as "rules" accepted).
        /// Without it, Report hits tend to dominate a plain search since
        /// their own text runs long. Asking for `lookup` is refused rather
        /// than answered empty - a register only ever answers to its own key,
        /// so use `lookup-key` for that. Same argument, same names and the
        /// same two refusals as the agent's own `lookup` tool: both doors
        /// call `serve::lookup::parse_searchable_kind`.
        #[arg(long)]
        kind: Option<String>,
        /// Keep THOR's own evaluation reports in the answer. They are left out
        /// by default; they also stay in when `--kind` names report, when the
        /// query names the `evaluation-report` tag, or when it is an `eval-` id.
        #[arg(long = "include-evaluations")]
        include_evaluations: bool,
        /// Print the normal answer, then a block naming per hit whether it
        /// was found by TEXT (`literal`) or only by MEANING (`meaning`, with
        /// its similarity score) - never changes the ranking or the normal
        /// lines above it. See `serve::lookup::explain_best_effort`'s own doc
        /// comment for why the floor and the cap are the only two ways a hit
        /// can be missing entirely, which `--explain-id` names for one id at
        /// a time.
        #[arg(long)]
        explain: bool,
        /// Name one id and say exactly why it did or did not make this
        /// ranking: its similarity score, and - when it is missing - whether
        /// that is because it never reached the similarity floor or because
        /// too many other candidates outscored it under the cap. Composes
        /// with `--explain`, which only adds the per-hit literal/meaning
        /// lines above this one.
        #[arg(long = "explain-id")]
        explain_id: Option<String>,
    },
    /// Surface 4's other door: an explicit request for one Lookup's key.
    LookupKey {
        key: String,
    },
    /// Every address this memory can be asked for by name: the registers
    /// (`Lookup` items, returned whole and never ranked) and how many
    /// documents each scope holds, plus how many live items carry no scope
    /// at all. Read-only. The same answer the agent's `lookup` gives when it
    /// is called with neither a query nor a key - one definition, two doors.
    Catalog,
    /// A read-only look at the EARLIER Claude Code sessions on this computer,
    /// so the assistant can propose to put the person's work in order (one
    /// fixed folder per subject, with its own memory): per session the folder
    /// it ran in, the dates, the first thing the person typed, how many
    /// prompts, and the files it wrote (still there or gone), grouped by
    /// folder with the folders not in order first, plus the loose files left
    /// in the home folder, Desktop, Documents or Downloads. Changes no file; its
    /// one write is a record in THOR's own log when it finds nothing to order in
    /// the real transcripts folder (it settles the tidy step by itself).
    /// With `--digest <transcript>`: one session as short plain text instead.
    Inventory {
        /// Print the same as JSON.
        #[arg(long)]
        json: bool,
        /// Read the transcripts from here instead of ~/.claude/projects (tests).
        #[arg(long)]
        projects_dir: Option<PathBuf>,
        /// Treat this as the home folder instead of the real one (tests).
        #[arg(long)]
        home: Option<PathBuf>,
        /// One session (a transcript file named by a listing) as plain text:
        /// what the person typed, the assistant's last reply to each prompt,
        /// one line per tool call; at most about 20000 characters, never a secret.
        #[arg(long)]
        digest: Option<PathBuf>,
    },
    /// What the owner typed in a project since its previous evaluation: the
    /// list the open evaluation froze at its start, read again from the
    /// session transcripts, oldest first, one line each with its date, secrets
    /// blanked, at most about 20000 characters. When the list is longer the
    /// last line says how many newer messages wait for the next evaluation.
    /// Read-only. The evaluation's report is held until this has been run.
    Said {
        /// The project, as the evaluation's start note names it.
        #[arg(long)]
        project: String,
        /// Read the transcripts from here instead of ~/.claude/projects (tests).
        #[arg(long)]
        projects_dir: Option<PathBuf>,
    },
    /// The THOR changes the evaluation reports of every project asked for,
    /// one block per point, most reports first (`THOR-CHANGE:` lines of
    /// the agent part of each live report, the same wish from several projects
    /// is one point). `--done <id> --note "<what was done>"` marks a point done
    /// (a later line that matches it is hidden and counted in the footer);
    /// `--undo-done <id>` takes the mark off. Read-only except for those marks.
    ThorChanges {
        /// Only the points this project wrote.
        #[arg(long)]
        project: Option<String>,
        /// Also list the points marked done.
        #[arg(long)]
        all: bool,
        /// Mark this point done; needs --note.
        #[arg(long, requires = "note", conflicts_with = "undo_done")]
        done: Option<String>,
        /// What was done about the point.
        #[arg(long)]
        note: Option<String>,
        /// Take the done mark off this point.
        #[arg(long)]
        undo_done: Option<String>,
    },
    /// Start the evaluation a Stop found due and finish its machine pass, or finish the pass of
    /// one whose Stop ran out of time. Started by the Stop itself, detached and without a window
    /// (`serve::eval_worker`); never typed by a person.
    #[command(hide = true)]
    DecideEvaluation {
        #[arg(long)]
        session: String,
        #[arg(long)]
        project: String,
    },
    /// One scope, opened: every item filed under it, one line each, complete
    /// and in date order. The step after `catalog` - and the same answer the
    /// agent's `lookup` gives when it is called with a scope and no query.
    Scope {
        /// The scope's name, as `catalog` lists it.
        name: String,
    },
    /// Surface 4's code door: search the code index built by the code-index
    /// binary against a repository. Every hit carries the commit it came
    /// from; the index's own drift against the repository's current state
    /// is printed first. Never an injection surface - see this crate's own
    /// guard test proving so (`serve/tests`, code-index-only-via-lookup).
    SearchCode {
        /// Path to the code index's own sqlite file (built with the
        /// code-index binary's own `<db> <repo> build` subcommand).
        #[arg(long = "index-db")]
        index_db: PathBuf,
        /// Path to (or inside) the repository the index was built from.
        #[arg(long)]
        repo: PathBuf,
        query: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Who defines and who uses one symbol name - the blast radius of a
    /// change, as file and line, with the index's own provenance first.
    /// Resolution is by bare name only: two unrelated things sharing a name
    /// come back together, so this points at places to open, never at a
    /// conclusion.
    WhereUsed {
        #[arg(long = "index-db")]
        index_db: PathBuf,
        #[arg(long)]
        repo: PathBuf,
        name: String,
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// What one file defines, in line order. A path the index has never seen
    /// is reported as not indexed, which is a different answer from "this
    /// file defines nothing".
    Outline {
        #[arg(long = "index-db")]
        index_db: PathBuf,
        /// Repository-relative path, exactly as the index stores it.
        path: String,
    },
    /// What this store knows right now: how many live items per kind, how
    /// many are declared but never fired, how many were served repeatedly
    /// without ever being marked useful, and - when a code index is named -
    /// which commit it is at and how far the working copy has drifted.
    Status {
        #[arg(long = "index-db")]
        index_db: Option<PathBuf>,
        #[arg(long)]
        repo: Option<PathBuf>,
    },
    /// THOR's trial of a rule as it stands (`serve::teeth::retest`), run
    /// against the rule's REGISTERED working copy and the real calls in the
    /// log - never a folder named on the command line, so the answer is the
    /// same from any working folder. Prints the registered root, every form
    /// it tried with what the hook's own pipeline did with it, and the
    /// verdict. Writes nothing unless `--apply` is given: then a rule or a
    /// note is written as ONE `fact_revised` by THOR's `retest` actor,
    /// carrying the trial record, and only while the rule is still exactly
    /// the one tried. A blocked rule and one that needs the agent are never
    /// written. Exit codes: 0 a verdict the tool can apply (rule or note), 3
    /// blocked, 4 needs the agent, 1 an error, 2 a usage error. With
    /// `--project` or `--all`, every live rule and orientation without a
    /// current verdict is tried in turn, and the exit code is the worst of
    /// them (1, then 4, then 3, then 0).
    #[command(group(clap::ArgGroup::new("which").required(true).args(["id", "project", "all"])))]
    Retest {
        /// The rule's own id, exactly as `remember`/`revise` filed it.
        #[arg(long)]
        id: Option<String>,
        /// Every live rule and orientation of this project (exactly this
        /// key) that has no current verdict.
        #[arg(long)]
        project: Option<String>,
        /// Every live rule and orientation in the store that has no current
        /// verdict.
        #[arg(long)]
        all: bool,
        /// Write the rule or the note the trial decides. Without it, nothing
        /// is written.
        #[arg(long)]
        apply: bool,
        /// Try every live rule that ALREADY HAS a verdict again with this
        /// build, skipping none, and print the ones whose verdict would
        /// change: a note that now bites (promote), a rule that bit and would
        /// now be a note (DEMOTION, listed loudly), a rule this build cannot
        /// decide. Writes nothing. With `--apply` it writes only the changed
        /// verdicts it can (promotions), and never a demotion unless
        /// `--allow-demote` is given too. Exit codes: 0 nothing left to
        /// change, 5 verdicts that would change were not written, 1 an error.
        #[arg(long)]
        compare: bool,
        /// With `--compare --apply`: also write the demotions.
        #[arg(long = "allow-demote", requires_all = ["compare", "apply"])]
        allow_demote: bool,
    },
    /// THE FALSE-BLOCK SWEEP (`serve::sweep`): every rule that can refuse a
    /// call, and every entry of the answer rulebook, tried against the real
    /// calls and replies THOR kept in the last 30 days (`serve::corpus`),
    /// through the very functions the hook uses. Prints, per rule, how many
    /// real calls it would refuse, how many of those ran fine, and examples.
    /// Incremental: it replays what is new since the last run and what a
    /// changed rule reaches, and carries on where an earlier run ran out of
    /// time. Writes only its own state file beside the store. Exit code 0.
    Sweep {
        /// Start over: forget what was swept and try everything again.
        #[arg(long)]
        full: bool,
        /// First read the transcripts of the last 30 days into the record of
        /// real calls - for a machine that has none yet. Run it again to
        /// finish if the time ran out.
        #[arg(long)]
        backfill: bool,
        /// The most seconds to spend (default 600); a run that does not
        /// finish carries on at the next one.
        #[arg(long = "budget-secs", default_value_t = 600)]
        budget_secs: u64,
        /// Machine-readable output: one JSON object and nothing else.
        #[arg(long)]
        json: bool,
        /// Show only this rule (or answer-rulebook entry).
        #[arg(long)]
        rule: Option<String>,
    },
    /// Record that a served item actually helped. Recorded in the log and
    /// reported by `status`; it does NOT decide whether anything fires - see
    /// `serve::decay`'s own doc comment for why silence stopped removing
    /// things. Never a ranking nudge either.
    Mark {
        id: String,
        /// Record the OPPOSITE judgement: this item did not belong where it
        /// fired. Two of these, with no mark of usefulness, retire it from
        /// the injection surfaces - it stays fully findable via search.
        #[arg(long)]
        noise: bool,
        /// The place this verdict is about: one of the places the item is bound
        /// to (a path, directory, command, tool or moment). Two noise marks at
        /// the same place silence the item there only. Left out, the mark has no
        /// place (a command line has no session to take the place the item last
        /// fired in from) and counts for everywhere.
        #[arg(long)]
        place: Option<String>,
    },
    /// Rebuild the meaning-search vector sidecar (feature `semantic`) from
    /// every live item `search` itself covers (any project, archive kinds
    /// included, never a Lookup). Overwrites whatever was stored before.
    #[cfg(feature = "semantic")]
    VectorsBuild {
        /// Override the model directory (default:
        /// `serve::semantic_paths::default_model_dir`).
        #[arg(long = "model-dir")]
        model_dir: Option<PathBuf>,
        /// Override the sidecar's own path (default:
        /// `serve::semantic_paths::default_vectors_path`).
        #[arg(long = "vectors-db")]
        vectors_db: Option<PathBuf>,
    },
    /// How many vectors are stored (feature `semantic`) and whether they
    /// still match the current content: missing (no vector yet), stale (the
    /// item's text changed since it was embedded), orphaned (the id is no
    /// longer live), plus whether the stored model_id matches this binary's.
    #[cfg(feature = "semantic")]
    VectorsStatus {
        #[arg(long = "vectors-db")]
        vectors_db: Option<PathBuf>,
    },
    /// Embed only what changed since the last build/refresh (feature
    /// `semantic`): a missing vector, or one whose stored hash no longer
    /// matches its item's current text; also drops the vector of any id that
    /// is no longer live. Never touches an item that is already up to date -
    /// see `vectors-build` above for the full, from-scratch rebuild this
    /// complements, and `serve::vectors::refresh`'s own doc comment for why a
    /// mismatched model_id makes this refuse outright instead of build's
    /// "clear and start over".
    #[cfg(feature = "semantic")]
    VectorsRefresh {
        /// Override the model directory (default:
        /// `serve::semantic_paths::default_model_dir`).
        #[arg(long = "model-dir")]
        model_dir: Option<PathBuf>,
        /// Override the sidecar's own path (default:
        /// `serve::semantic_paths::default_vectors_path`).
        #[arg(long = "vectors-db")]
        vectors_db: Option<PathBuf>,
        /// The most items to embed in this one call, 0 (default) for
        /// unlimited. Deleting an id that is no longer live is never
        /// budgeted - see `serve::vectors::refresh`'s own doc comment.
        #[arg(long, default_value_t = 0)]
        budget: usize,
    },
}

#[derive(clap::Args)]
struct TargetArgs {
    /// A file about to be touched, named directly with no flag at all - the
    /// shortest form of `--file` below, and the one a new user reaches for
    /// first.
    ///
    /// Why: A hint this binary must not print for a withheld
    /// item read "run `serve why`" with nothing after it - not a flag this
    /// parser accepted. The block now names the hidden ids instead (step
    /// 29), but this positional stays, so the shortest thing a new user
    /// actually types - the bare path, no flag remembered - works. Refused together with `--file` (never silently picking one)
    /// rather than left to guess which wins.
    #[arg(value_name = "PATH", conflicts_with = "file")]
    path: Option<String>,
    /// A command about to run (derives its own moments; also a Command doel).
    #[arg(long)]
    command: Option<String>,
    /// A file about to be touched (derives its own moments; also a Path doel).
    #[arg(long)]
    file: Option<String>,
    /// An explicit target, `<kind>:<value>` (repeatable), kind one of
    /// path/dir/symbol/command/project/route/host.
    #[arg(long = "target", value_parser = parse_target_arg)]
    targets: Vec<(TargetKind, String)>,
    /// An explicit moment, named directly (repeatable).
    #[arg(long = "moment", value_parser = parse_moment_arg)]
    moments: Vec<Action>,
    /// Machine-readable output in place of the prose form: a JSON array on
    /// stdout and nothing else (no "detected:..." line, no prose), one
    /// object per item, each with exactly these keys - "id" (string),
    /// "kind" (string), "severity" (string, or null when the item carries
    /// none), "verdict" ("prohibition" or "advice" - see this binary's own
    /// classifier, `absent_guard::classify_moment`, for the doctrine), only
    /// ever "matched_literal" (a string) when the verdict is a prohibition,
    /// never for advice, "text" (string), and "shown" (bool: true when the
    /// block would actually include this item, false when it applies but a
    /// heavier item is holding its place). BOTH `check` and `why` emit one
    /// row per item that applies at all, shown or withheld - never only the
    /// ones the block shows, so a rule that would genuinely refuse the thing
    /// being asked about is never invisible here just because it lost its
    /// four slots to heavier items; "shown" is what tells the two apart.
    /// `check`'s own prose form marks a not-shown prohibition the identical
    /// way, underneath the block it never changes; `why`'s prose form always
    /// did.
    #[arg(long)]
    json: bool,
}

fn parse_target_arg(s: &str) -> Result<(TargetKind, String), String> {
    let (kind_str, value) = s
        .split_once(':')
        .ok_or_else(|| format!("expected <kind>:<value> (e.g. path:src/main.rs), got '{s}'"))?;
    let kind = TargetKind::from_str(kind_str).map_err(|e| e.to_string())?;
    Ok((kind, value.to_string()))
}

fn parse_moment_arg(s: &str) -> Result<Action, String> {
    match model::gate::parse_moment(s) {
        Ok(model::item::Binding::Moment(action)) => Ok(action),
        Ok(_) => unreachable!("parse_moment only ever returns Binding::Moment"),
        Err(e) => Err(e.to_string()),
    }
}

/// The preview commands (`check`, `why`) build the same input the hook does,
/// project included. Without that they would answer a question the hook
/// answers differently - the same two-doors defect that let the MCP `lookup`
/// tool and the `search` CLI drift apart earlier the same day. A preview whose
/// answer does not match the real surface is worse than no preview.
fn build_input(args: &TargetArgs) -> ServeInput {
    let cwd = std::env::current_dir().ok();
    let mut input = ServeInput {
        project: cwd.as_deref().and_then(project::resolve_project),
        root: cwd,
        ..Default::default()
    };
    if let Some(command) = &args.command {
        input.add_command(command);
    }
    // The bare positional is `--file`'s own shorthand (see `TargetArgs::path`'s
    // doc comment) - `conflicts_with = "file"` on the parser already refuses
    // both together, so at most one of the two is ever `Some` here.
    if let Some(file) = args.file.as_deref().or(args.path.as_deref()) {
        input.add_file(file);
    }
    for (kind, value) in &args.targets {
        input.add_target(*kind, value);
    }
    for action in &args.moments {
        input.add_moment(*action);
    }
    input
}

fn main() {
    serve::trace::point("process start");
    // Why: no binary in the workspace
    // answered `--version` - checked here, before `Cli::parse()`, so this
    // still answers even if some future required top-level arg would
    // otherwise make clap's own `#[command(version)]` path harder to reason
    // about from this one locked call site. See `thor_core::is_version_flag`
    // for why this reads that shared predicate instead of a local literal.
    if std::env::args().any(|a| thor_core::is_version_flag(&a)) {
        println!("{}", serve::version_line("serve"));
        return;
    }
    let cli = Cli::parse();
    // A folder is resolved to the spelling an existing project already has
    // (case, spaces and hyphens do not make a second project). The answer is kept between
    // calls, except by a run that must leave the memory's folder as it is.
    let leaves_no_trace = matches!(cli.command, Command::Hook { no_record: true, .. }) || serve::store_dir::is_copy(&cli.db);
    project::load_known_scopes_kept(&cli.db, !leaves_no_trace);
    match cli.command {
        Command::Hook { diagnose, actor, no_record } => cmd_hook(&cli.db, diagnose, actor, no_record),
        Command::Check(args) => cmd_check(&cli.db, &build_input(&args), args.json),
        Command::Why(args) => cmd_why(&cli.db, &build_input(&args), args.json),
        Command::Audit => cmd_audit(&cli.db),
        Command::SessionStart { project } => {
            let resolved = project.or_else(current_project_from_cwd);
            cmd_session_start(&cli.db, resolved.as_deref())
        }
        Command::Prompt { text } => cmd_prompt(&cli.db, &text),
        Command::Search { query, kind, include_evaluations, explain, explain_id } => {
            cmd_search(&cli.db, &query, kind.as_deref(), include_evaluations, explain, explain_id.as_deref())
        }
        Command::LookupKey { key } => cmd_lookup_key(&cli.db, &key),
        Command::Catalog => {
            let store = open_store_or_die(&cli.db);
            print!("{}", lookup::render_catalog(&read_or_die(lookup::catalog(&store))));
        }
        Command::Inventory { json, projects_dir, home, digest } => cmd_inventory(&cli.db, json, projects_dir, home, digest),
        Command::DecideEvaluation { session, project } => {
            project::load_known_scopes(&cli.db);
            serve::eval_worker::run(&cli.db, &session, &project);
        }
        Command::Said { project, projects_dir } => cmd_said(&cli.db, &project, projects_dir),
        Command::ThorChanges { project, all, done, note, undo_done } => {
            cmd_thor_changes(&cli.db, project.as_deref(), all, done.as_deref().zip(note.as_deref()), undo_done.as_deref())
        }
        Command::Scope { name } => {
            let store = open_store_or_die(&cli.db);
            print!("{}", lookup::render_scope(&name, &read_or_die(lookup::in_scope(&store, &name))));
        }
        Command::SearchCode { index_db, repo, query, limit } => cmd_search_code(&index_db, &repo, &query, limit),
        Command::WhereUsed { index_db, repo, name, limit } => cmd_where_used(&index_db, &repo, &name, limit),
        Command::Outline { index_db, path } => cmd_outline(&index_db, &path),
        Command::Status { index_db, repo } => cmd_status(&cli.db, index_db.as_deref(), repo.as_deref()),
        Command::Mark { id, noise, place } => cmd_mark(&cli.db, &id, noise, place.as_deref()),
        Command::Sweep { full, backfill, budget_secs, json, rule } => cmd_sweep(&cli.db, full, backfill, budget_secs, json, rule.as_deref()),
        Command::Retest { id, project, all, apply, compare, allow_demote } => {
            cmd_retest(&cli.db, id.as_deref(), project.as_deref(), all, apply, compare, allow_demote)
        }
        #[cfg(feature = "semantic")]
        Command::VectorsBuild { model_dir, vectors_db } => cmd_vectors_build(&cli.db, model_dir.as_deref(), vectors_db.as_deref()),
        #[cfg(feature = "semantic")]
        Command::VectorsStatus { vectors_db } => cmd_vectors_status(&cli.db, vectors_db.as_deref()),
        #[cfg(feature = "semantic")]
        Command::VectorsRefresh { model_dir, vectors_db, budget } => {
            cmd_vectors_refresh(&cli.db, model_dir.as_deref(), vectors_db.as_deref(), budget)
        }
    }
}

// -------------------------------------------------------- human-facing CLI

/// The answer of a read of the memory, or a plain line and exit code 1: a command that cannot
/// read the memory says so and never prints an answer built from nothing.
fn read_or_die<T>(read: anyhow::Result<T>) -> T {
    match read {
        Ok(value) => value,
        Err(error) => {
            eprintln!("[THOR] the memory could not be read: {error:#}");
            std::process::exit(1);
        }
    }
}

fn open_store_or_die(db_path: &Path) -> EventStore {
 match EventStore::new(db_path) {
 Ok(store) => store,
 Err(e) => {
 eprintln!("could not open store at {}: {e}", db_path.display());
 std::process::exit(1);
 }
 }
}
