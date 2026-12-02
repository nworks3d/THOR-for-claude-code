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
    /// Finish the machine pass of an open evaluation whose Stop ran out of time. Started by the
    /// Stop itself, detached and without a window (`serve::eval_worker`); never typed by a person.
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
            print!("{}", lookup::render_catalog(&lookup::catalog(&store)));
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
            print!("{}", lookup::render_scope(&name, &lookup::in_scope(&store, &name)));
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

/// Resolve "the current project" from the process' own working directory,
/// through the one place that does this (`project::resolve_project`). A
/// working directory that cannot even be read degrades to `None` (global
/// only) rather than erroring - this is a human-facing preview command, but
/// "what project am I in" is exactly the kind of read that should never
/// block on an unusual environment.
fn current_project_from_cwd() -> Option<String> {
    std::env::current_dir().ok().and_then(|dir| project::resolve_project(&dir))
}

// --------------------------------------------------------------------- hook

/// Everything the hook channel does that could possibly fail, collapsed to
/// "nothing to say" on any of it: a bad payload, a missing/corrupt store, or
/// nothing matching. Never panics by design, but see `cmd_hook` for the
/// belt-and-braces around a panic anyway.
///
/// This is the ONE real production delivery boundary for surfaces 1, 2 and
/// 3 (CONTRACT.md: "elke levering aan oppervlak 1, 2 of 3 legt vast dat het
/// item gevuurd heeft") - every branch below that returns a block also
/// records delivery for exactly the ids shown, via the same
/// `deliver::record_delivery` call. `check`/`why`/`Prompt`/`SessionStart`
/// (the human-facing preview commands) call the identical selection
/// functions but never this one, so a dry run never inflates "how often did
/// this actually fire".
/// What a hook run produces. THREE shapes, because the Response Guard's own
/// two verdicts each speak a different language from the injection surfaces,
/// and from each other: the surfaces hand the model `additionalContext`, a
/// BLOCK hands it a `decision`, and a WARN hands the
/// OWNER a top-level `systemMessage` and the model an `additionalContext`,
/// both carrying the same text, never a `decision` - see `Warn`'s own doc
/// comment below for what Claude Code's own hooks documentation confirms
/// about this shape, and the one question it still leaves open.
/// One line for the owner when this project's memory has quietly rotted,
/// or nothing at all.
///
/// Counts two things against the checkout this session started in: anchors
/// that resolve to no file (those facts fire NOWHERE) and checks that now
/// come out FALSE. Both accumulate while nobody is writing, which is
/// exactly when no gate is watching.
///
/// Debounced to once a day through a stamp file beside the store, for the
/// same reason the backup hook debounces: a line that appears every single
/// session stops being read by the third one.
///
/// SILENT ON EVERY FAILURE, per R5's read-and-inject policy: no checkout, no
/// git root, an unreadable stamp, a check that cannot run - all of it means
/// no notice, never a guess and never an error on this channel.
/// The binary named `name` sitting next to this one, with the platform's own
/// executable suffix. Mirrors `ops::install`'s own `sibling` helper: nothing
/// in this deployment is ever on PATH, so a message that names a bare
/// command someone could type is not actually runnable without this.
fn sibling(name: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    Some(dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)))
}

/// The one line to say instead of an evaluation ask or hold when this
/// session's tool server is older than the installed one.
/// The installed tool server is the `mcp` program beside this checker.
fn stale_tool_server_line(session_id: &str, db_path: &Path) -> Option<String> {
    tool_server_gap(session_id, db_path).filter(|gap| !gap.counts).map(|gap| gap.line)
}

/// The informational line for a session whose tool server is an older BUILD than the
/// installed one but files and is checked the same way (its report counts): said once,
/// never a reason to skip or hold an evaluation.
fn tool_server_info_line(session_id: &str, db_path: &Path) -> Option<String> {
    tool_server_gap(session_id, db_path).filter(|gap| gap.counts).map(|gap| gap.line)
}

fn tool_server_gap(session_id: &str, db_path: &Path) -> Option<serve::eval_filing::ServerGap> {
    let mcp = sibling("mcp");
    serve::eval_filing::tool_server_stale(session_id, serve::claude_dirs::projects_dir().as_deref(), mcp.as_deref(), Some(db_path))
}

/// What the evaluation routine (the typed command, the skill call) answers in
/// a session whose tool server is older than the installed one: nothing is
/// started, because the report filed from here would be refused up front.
fn not_started_in_a_stale_session(stale_line: &str) -> String {
    format!("[THOR] No evaluation was started in this session. {stale_line}")
}

fn decay_notice(store: &EventStore, db: &Path, cwd: Option<&Path>) -> Option<String> {
    let cwd = cwd?;
    let root = project::git_root(cwd).or_else(|| project::plain_root(cwd))?;
    let project = project::resolve_project(&root)?;

    let stamp = db.with_file_name("decay-notice.stamp");
    let today = time::now_iso8601().get(..10)?.to_string();
    if std::fs::read_to_string(&stamp).ok().map(|s| s.trim().to_string()) == Some(today.clone()) {
        return None;
    }

    let (mut dead, mut failing) = (0usize, 0usize);
    let mut found: Vec<absent_guard::StaleFinding> = Vec::new();
    // Every item whose check this pass actually RAN. That is the set whose
    // recovery this scan is entitled to record - see `record_stale_text` for
    // the day a healed proof went on being reported as broken.
    let mut scanned_ids: Vec<String> = Vec::new();
    for li in serve::live::live_items(store).iter().filter(|li| li.item.kind.can_fire()) {
        if li.item.project.as_deref() != Some(project.as_str()) {
            continue;
        }
        // An anchor on something DELIBERATELY absent (a gitignored secrets
        // file) is not decay: it is there so the rule fires the moment that
        // file appears. Doctor's decay line skips these the same way; without
        // this the two lines disagreed on every such item.
        if li.item.tags.iter().any(|t| t == model::store::DELIBERATE_ANCHOR_TAG) {
            continue;
        }
        for binding in &li.item.bindings {
            // Path AND Dir, as doctor's decay line counts them: a fact anchored
            // to a directory that is gone fires nowhere, like one anchored to a
            // deleted file.
            if let model::item::Binding::Target {
                kind: model::item::TargetKind::Path | model::item::TargetKind::Dir,
                value,
            } = binding
            {
                if value.contains(':') || value.starts_with('/') || value.starts_with("\\\\") {
                    continue;
                }
                if !root.join(value.replace('\\', "/")).exists() {
                    dead += 1;
                }
            }
        }
        if let Some(check) = li.item.check.as_ref() {
            let outcome = model::check::run(check, &root);
            if outcome != model::check::Outcome::CannotRun {
                scanned_ids.push(li.id.clone());
            }
            if outcome == model::check::Outcome::Fails {
                failing += 1;
                // A proof that RAN and came out false is the strongest thing
                // this system can say about a stored fact: it is provably out
                // of date. Recording it here is what makes the difference
                // between telling somebody and asking them.
                found.push(absent_guard::StaleFinding {
                    id: li.id.clone(),
                    outcome: absent_guard::StaleOutcome::Failed,
                    check: format!("{check:?}"),
                    file: root.display().to_string(),
                });
            }
        }
    }
    // Clear first, and BEFORE the early return below: a scan that finds
    // everything healthy is exactly the scan that has something to retract.
    if let Ok(next_seq) = store.get_next_seq() {
        let stale_path = absent_guard::default_stale_path(db);
        let existing = std::fs::read_to_string(&stale_path).ok();
        if let Some(text) = absent_guard::record_stale_text(
            existing.as_deref(),
            &found,
            &scanned_ids,
            next_seq.saturating_sub(1),
        ) {
            let _ = serve::store_dir::write(&stale_path, text);
        }
    }
    if dead == 0 && failing == 0 {
        return None;
    }

    // WHY THIS WRITES INTO THE SAME SIDECAR THE FILE GUARD USES. Until now
    // this scan was a dead end: it is the only thing that looks at EVERY
    // fact of a project, including the ones whose file nobody touched, and
    // all it did was print a count. The two Stop-time guards that actually
    // make somebody act only ever saw what was written during the turn. So
    // the mechanism that finds the rot could not ask, and the mechanisms
    // that ask could not see it - which is exactly why a session only ever
    // worked on staleness when the owner brought it up himself.
    //
    // Handing the findings to `absent_guard`'s staleness sidecar closes that
    // without inventing a second loop: `serve::stale_guard` already reads it
    // at Stop, already asks about one at a time, and already treats an item
    // as settled once it has been revised or retracted. Only FAILING proofs
    // go in - a dead anchor means a fact fires nowhere, which is bad but is
    // not evidence that it is wrong, and some of them are dead on purpose.

    let _ = serve::store_dir::write(&stamp, &today);
    let doctor = sibling("doctor").unwrap_or_else(|| PathBuf::from("doctor"));
    let checkouts = root.parent().unwrap_or(&root);
    Some(format!(
        "[THOR] Some of what THOR remembers may be out of date. {project}: {dead} note(s) point at a file that has moved or gone, and {failing} no longer match the files. Nothing is broken; just ask your assistant to tidy the memory. (For your assistant: run `\"{}\" --db \"{}\" --checkouts \"{}\"` to see each one on the decay line, then repair per id with revise when the file moved or retract when the fact went with it. That report counts EVERY project under the checkouts directory, so its numbers are larger than this line's, which counts only {project}.)",
        doctor.display(), db.display(), checkouts.display()
    ))
}

// --------------------------------------------- prohibition/advice JSON rows
//
// The one place `absent_guard::Verdict` (data only - "no rendering, no I/O",
// per that module's own doctrine) turns into the documented wire shape:
// `Command::Check`'s own doc comment (read by `--help`) names the exact six
// keys below. `check --json`, `why --json` and `hook`'s own `verdicts`
// sibling field all build their rows through this ONE function, so the
// three can never quietly disagree about what a prohibition looks like on
// the wire.

/// One item's row in the `--json` shape `check`/`why` document in their own
/// `--help` text, and the exact shape `hook`'s own `verdicts` field carries
/// too. `kind`/`severity` are the real `model::item` enums, not hand-rolled
/// strings - both already serialise snake_case (`Kind`/`Severity`'s own
/// `#[serde(rename_all = "snake_case")]`), so "house_style" comes out right
/// without this file re-deciding how to spell it. `matched_literal` is
/// `None` for advice and skipped entirely by serde rather than written as
/// `null` - "present only for a prohibition" means the KEY is absent, not
/// merely empty (see `json_rows_carry_exactly_the_documented_keys` below).
///
/// `shown` (added alongside the fix that makes every row build from `served.
/// all`, never only `served.selection.shown` - see `check_rows`'s own doc
/// comment below) is a PLAIN ADDITION, never a rename or removal: an existing
/// reader that only ever looked at the six keys this row carries sees
/// them completely unchanged, plus one more it can ignore. That is what makes
/// this safe to add without a version bump - see this file's own
/// `json_rows_carry_exactly_the_documented_keys` test for the exact key set,
/// now seven.
#[derive(Debug, serde::Serialize)]
struct CheckRow {
    id: String,
    kind: model::item::Kind,
    severity: Option<model::item::Severity>,
    verdict: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    matched_literal: Option<String>,
    text: String,
    shown: bool,
}

/// `absent_guard::classify_moment` run over EVERY item that applies - `all`,
/// never only the ones the context block actually shows - translated into
/// the documented `CheckRow` shape and marked with whether each one is among
/// `shown_ids`. The one function `check --json`, `why --json` and `hook`'s
/// own `verdicts` field all build on, so none of them can drift from what
/// the classifier itself decided, or from each other about which items it
/// ever even asks the question of.
///
/// Why: Before this, `check --json` and `hook`'s own
/// `verdicts` built their rows from `served.selection.shown` alone - at most
/// `model::item::MAX_ITEMS` (4) rows, the same cap the injected context
/// block itself is held to. A rule that really would refuse the very command
/// being asked about, but that lost the four slots to heavier items, was
/// therefore invisible to anyone reading `--json` or the hook's `verdicts` -
/// including any program that reads exactly those two doors and nothing
/// else. `why --json` already read
/// `served.all` (see this binary's own `--help` text on `TargetArgs::json`,
/// before this change: "`check` emits one row per item the block would
/// actually show; `why` emits one row per item that applies at all, shown or
/// withheld"), so the fix is not a new capability, only bringing `check` and
/// `hook` up to the standard `why` already held itself to - by having every
/// caller build rows from the same full list `why` always used, with `shown`
/// now saying, per row, which half of `why`'s own distinction it falls on.
fn check_rows(all: &[RankedItem], shown_ids: &std::collections::HashSet<&str>, command: &str, content: Option<&str>) -> Vec<CheckRow> {
    let verdicts = absent_guard::classify_moment(all, command, content);
    all.iter()
        .zip(verdicts)
        .map(|(r, (id, verdict))| {
            debug_assert_eq!(r.id, id, "classify_moment must return one verdict per item, in all's own order");
            let (verdict, matched_literal) = match verdict {
                // A fact reached only through a script is an inference: it is
                // advice, never read as the basis of a refusal.
                _ if r.via.is_some() => ("advice", None),
                absent_guard::Verdict::Prohibition { literal } => ("prohibition", Some(literal)),
                absent_guard::Verdict::Advice => ("advice", None),
            };
            let shown = shown_ids.contains(id.as_str());
            CheckRow { id, kind: r.item.kind, severity: r.item.severity, verdict, matched_literal, text: r.item.text.clone(), shown }
        })
        .collect()
}

/// `check --json`/`why --json`'s only I/O: a JSON array on stdout and
/// nothing else - no prose, no trailing prompt, never mixed with anything
/// else this process might otherwise have printed on that path (see
/// `cmd_check`/`cmd_why`, which return immediately after calling this).
/// Serialisation over `rows` (plain owned strings/enums, nothing that can
/// fail to serialise in practice) is not expected to ever error, but this
/// still degrades to printing `[]` rather than nothing at all or a partial
/// line, so the one promise this function makes - stdout is always a single
/// valid JSON array - holds even in that should-not-happen case.
fn print_json_rows(rows: &[CheckRow]) {
    match serde_json::to_string(rows) {
        Ok(json) => println!("{json}"),
        Err(_) => println!("[]"),
    }
}

#[cfg(test)]
mod check_rows_json_tests {
    use super::*;
    use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};

    fn ranked(id: &str, check: Option<Check>, severity: Option<Severity>) -> RankedItem {
        RankedItem {
            id: id.to_string(),
            item: Item {
                id: id.to_string(),
                kind: Kind::Rule,
                text: format!("{id}: some fact"),
                bindings: vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }],
                severity,
                project: None,
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some(format!("{id} turns out not to matter")),
                check,
            },
            via: None,
        }
    }

    /// Why: a program reading `--json` is the "door" the
    /// task's own instructions name - its shape has to be boring and stable.
    /// Proves the exact key SET the task documents, both ways: a prohibition
    /// row carries `matched_literal`, an advice row does not carry the key AT
    /// ALL (not `null` - an absent key), `severity` is always present, `null`
    /// only when the item carries none, and `shown` is always present - a
    /// plain bool, `true` when the id is in `shown_ids`, `false` when it is
    /// not, never skipped either way (unlike `matched_literal`, this key is
    /// not optional: a reader must be able to tell "not shown" from "field
    /// omitted").
    #[test]
    fn json_rows_carry_exactly_the_documented_keys() {
        let prohibited = ranked(
            "p1",
            Some(Check::Forbidden { literals: vec!["--force".to_string()] }),
            Some(Severity::Irreversible),
        );
        let advice = ranked("a1", None, None);
        let shown_ids: std::collections::HashSet<&str> = ["p1"].into_iter().collect();
        let rows = check_rows(&[prohibited, advice], &shown_ids, "git push --force", None);
        let json = serde_json::to_value(&rows).unwrap();
        let arr = json.as_array().expect("must be a JSON array");
        assert_eq!(arr.len(), 2);

        let p = arr[0].as_object().expect("row must be a JSON object");
        let mut p_keys: Vec<&str> = p.keys().map(String::as_str).collect();
        p_keys.sort_unstable();
        assert_eq!(p_keys, vec!["id", "kind", "matched_literal", "severity", "shown", "text", "verdict"]);
        assert_eq!(p["id"], "p1");
        assert_eq!(p["kind"], "rule");
        assert_eq!(p["severity"], "irreversible");
        assert_eq!(p["verdict"], "prohibition");
        assert_eq!(p["matched_literal"], "--force");
        assert_eq!(p["shown"], true, "p1 is in shown_ids");

        let a = arr[1].as_object().expect("row must be a JSON object");
        let mut a_keys: Vec<&str> = a.keys().map(String::as_str).collect();
        a_keys.sort_unstable();
        assert_eq!(
            a_keys,
            vec!["id", "kind", "severity", "shown", "text", "verdict"],
            "matched_literal must be ABSENT for advice, not merely null - shown stays present either way"
        );
        assert_eq!(a["severity"], serde_json::Value::Null, "a missing severity serialises as null, never omitted");
        assert_eq!(a["verdict"], "advice");
        assert_eq!(a["shown"], false, "a1 is not in shown_ids");
    }

    /// `check --json` and `why --json` must build rows through the identical
    /// function - proven here by exercising `check_rows` directly against a
    /// SET (`served.all` in production, marked against `served.selection.
    /// shown`), never against a single hand-picked item, so an ordering bug
    /// in the zip-based construction (`check_rows`'s own `.zip(verdicts)`)
    /// would show up as a wrong id/verdict pairing rather than passing by
    /// luck.
    #[test]
    fn rows_stay_paired_with_the_right_item_across_several_at_once() {
        let items = vec![
            ranked("i0", None, None),
            ranked("i1", Some(Check::Forbidden { literals: vec!["bad".to_string()] }), None),
            ranked("i2", None, Some(Severity::HouseStyle)),
        ];
        let shown_ids: std::collections::HashSet<&str> = ["i0", "i2"].into_iter().collect();
        // A command the fixtures' own anchor ("git push") reaches: a
        // Command-bound check is classified in the unit of a segment its
        // anchor reaches, exactly as the command guard reads it.
        let rows = check_rows(&items, &shown_ids, "git push this is bad", None);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].id, "i0");
        assert_eq!(rows[0].verdict, "advice");
        assert!(rows[0].shown, "i0 is in shown_ids");
        assert_eq!(rows[1].id, "i1");
        assert_eq!(rows[1].verdict, "prohibition");
        assert_eq!(rows[1].matched_literal.as_deref(), Some("bad"));
        assert!(!rows[1].shown, "i1 is NOT in shown_ids - a prohibition can be unshown too");
        assert_eq!(rows[2].id, "i2");
        assert_eq!(rows[2].verdict, "advice");
        assert!(rows[2].shown, "i2 is in shown_ids");
    }
}

/// `Debug` only - for a test failure message (`{other:?}`); nothing in
/// production ever formats a `HookOutput`, each variant is rendered by hand
/// in `cmd_hook`.
#[derive(Debug)]
enum HookOutput {
    /// An injection surface's block, wrapped by the caller as
    /// `hookSpecificOutput.additionalContext`.
    ///
    /// `verdicts` is a SEPARATE, top-level sibling of that
    /// same JSON, never mixed into `block`/`additionalContext` itself - see
    /// `hook_output_json`'s own doc comment for why the two must never touch:
    /// `additionalContext` is what Claude Code hands the model verbatim, and
    /// this field exists for a DIFFERENT reader, a program driving a local
    /// model that already calls this channel per action and wants the same
    /// prohibition/advice verdicts `check --json`/`why --json` document,
    /// without spawning a second process. One row per item in `block` -
    /// `absent_guard::classify_moment` run over the exact items selected for
    /// this call, translated by `check_rows`.
    Context { event_name: String, block: String, verdicts: Vec<CheckRow> },
    /// An injection block PLUS a one-line notice for the OWNER.
    ///
    /// WHY A SECOND AUDIENCE AT SESSION START. A memory decays while nobody
    /// is writing: files move, and the anchors that pointed at them stop
    /// firing. The health check counts that, but a count in a command
    /// somebody has to run is exactly the suggestion this project keeps
    /// refusing to rely on - the owner never once saw it, because he never
    /// ran it. This carries the same block to the model and, only when
    /// something is actually wrong, one line to him.
    ///
    /// `verdicts` - see `Context`'s own doc comment just above; the same
    /// field, for the same reason, on this variant's own `block`.
    ContextWithNotice { event_name: String, block: String, notice: String, verdicts: Vec<CheckRow> },
    /// A verdict, printed verbatim - `{"decision":"block","reason":...}`.
    /// Asks the model to reconsider (Stop) or refuses a tool call
    /// (PreToolUse) rather than adding to its context. Three surfaces share
    /// this shape: the Response Guard (`respond`, Stop), and Lane C's
    /// capture guard C2 (Stop, `capture::decide_stop`) and C3 (PreToolUse,
    /// `capture::sink_verdict`'s `Block` case) - see `serve::capture`'s own
    /// doc comment.
    Decision(Value),
    /// A WARN-tier verdict at Stop (`respond::GuardVerdict::warn_reason`):
    /// visible text that must NEVER stop the turn - the third verdict
    /// SPEC-ENFORCEMENT.md 1.1 names, that before this variant existed had no
    /// way to reach the owner at all (a rulebook rule could already carry
    /// `"tier":"warn"` and `respond::guard_verdict` would already compute the
    /// text, but nothing ever read `GuardVerdict::warn_reason` - see
    /// `respond.rs`'s own "WARN TIER" section for the state this left off
    /// at, and `hook_once`'s `Stop` arm below for where this is now built).
    ///
    /// `cmd_hook` renders this as a top-level `systemMessage` ONLY: a line
    /// for the OWNER, never `hookSpecificOutput.additionalContext`, and never
    /// a `"decision"` key - a WARN must not be readable as a block.
    ///
    /// WHY NO `additionalContext`: at
    /// `Stop` Claude Code documents that field as "non-error feedback that
    /// continues the conversation... so Claude can act on the feedback". A
    /// Stop line that said "this Stop does not hold the turn again" went out
    /// with it, exit 0, and every Stop was answered by another model turn
    /// and another Stop, nine times, until Claude Code overrode the hook
    /// ("blocked the turn from ending 9 consecutive times"). An earlier
    /// version of this comment read "continues" as "next turn"; the
    /// transcript shows it is this one. So a notice that does not hold the
    /// turn - the Response Guard's warning, the void notice, "running in
    /// session X", "report still owed" - goes out as `systemMessage` alone.
    /// What must reach the model goes out as a block, with its loop guard.
    Warn { text: String },
}

/// Whether this payload arrives from inside a Task-tool subagent rather than
/// the owner's own main session. `agent_id` is Claude Code's own documented
/// signal for exactly this question - the hooks reference describes it as
/// "present only when the hook fires inside a subagent call... use this to
/// distinguish subagent hook calls from main-thread calls." No other field is
/// used, and none is inferred: a check that misfires on the owner's OWN main
/// session would silently blind it, which is worse than the gap this closes
/// (see INJECTION-FRAMING.md for what else was checked and ruled
/// out).
///
/// Confirmed against Claude Code's own hooks documentation:
/// `SessionStart` fires ONLY in the main session (it never fires for a
/// subagent at all, so a subagent gate on that arm would be dead code - see
/// `INJECTION-FRAMING.md`'s own addendum); `PreToolUse`, `UserPromptSubmit`
/// and `Stop` DO fire inside a subagent, and `agent_id`/`agent_type` are only
/// ever present in that case - which is exactly why this predicate gates
/// Lane C's capture guard (C1/C2/C3, `capture_flag`/`capture_stop_check`/
/// `capture_sink_check` below): a subagent's own task prompt is written by an
/// orchestrating agent, not the owner, and is often full of the very words
/// ("always", "never", "from now on") this guard watches for - flagging it
/// would deadlock the subagent's own Stop on a "decision" the owner never
/// made.
///
/// Also read, independently, at every other subagent-scoped gate in
/// `hook_once`'s `Stop` arm: `setup_debt` (no owner in the room for a setup
/// conversation either); the Response Guard's two verdict computations
/// (`is_subagent`, local to that arm, passed INTO `respond::guard_verdict`
/// rather than gating the call - see that arm's own `is_subagent` doc
/// comment); and the three memory-upkeep debts `crowding_debt`,
/// `judgement_debt` and `stale_guard_stop_check` (the false-proof debt).
/// Settling any of those three - `mark` for `judgement_debt`,
/// `revise`/`retract` for `crowding_debt` and the false-proof debt - is a
/// write through the tool server, and every such write is stamped with a
/// session identity a subagent shares with its own main session (see
/// `crowding_debt`'s and `judgement_debt`'s own doc comments), so a subagent
/// settling any of the three would write a record that later reads as though
/// the owner dealt with it himself, though he never read the item at all - a
/// false record, worse than the gap silence leaves - and it would spend a
/// whole agent run on upkeep the owner himself will never see asked or
/// answered. agents working among themselves are not
/// held by any of this; it applies only to what is addressed to the owner.
/// Each of these gates decides its own scope independently, at its own call
/// site, rather than sharing one early return - see the comments there for
/// the per-gate shape that keeps a later change to any one of them from
/// silencing another.
fn payload_is_from_a_subagent(payload: &Value) -> bool {
    payload.get("agent_id").and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty())
}

/// Whether a Stop payload says the OWNER reads this answer himself:
/// `"owner_reads_answer": true`, a field THOR defines (Claude Code never sends
/// it). Only a literal JSON `true` counts; absent, `false` or anything else
/// reads as "no".
///
/// WHY IT EXISTS. An agent's answer is normally read by the
/// session that spawned it, so a Stop that carries `agent_id` skips every
/// rulebook rule marked `owner_reading_only` (short, a plain summary first, no
/// reflexive disclaimers). A program that drives a local model for the owner
/// sends `agent_id` for a different reason: so its calls never count toward an
/// assistant session's upkeep or judgement debt. But the owner reads that
/// model's answers directly, in his own chat, and those are exactly the
/// answers the reading rules are for. With this field set, the Response Guard
/// judges the answer as one the owner reads, while every debt in the Stop arm
/// still sees an agent (`payload_is_from_a_subagent`) and leaves it alone.
/// Without `agent_id` the field changes nothing: the owner's own session
/// already gets every rule.
fn payload_says_the_owner_reads_the_answer(payload: &Value) -> bool {
    payload.get("owner_reads_answer").and_then(|v| v.as_bool()).unwrap_or(false)
}

/// Keep the reply the Response Guard just judged in the real-call corpus
/// (`serve::corpus`), with what the guard said, so the standing sweep can try
/// the answer rulebook against it later. Nothing is read again: the reply, the
/// prompt and the turn's commands are what the verdict was made from.
// Each argument is a different input of one operation, passed as they are by its 2 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
fn record_reply_in_corpus(
    db_path: &Path,
    payload: &Value,
    session_id: &str,
    msg: &str,
    last_prompt: &str,
    commands: &[String],
    verdict: &respond::GuardVerdict,
    no_record: bool,
) {
    if no_record {
        return;
    }
    let cwd = payload.get("cwd").and_then(|v| v.as_str()).unwrap_or_default();
    let said = verdict.block_reason.as_deref().or(verdict.warn_reason.as_deref()).unwrap_or_default();
    let row = serve::corpus::reply_row(&serve::corpus::ReplyJudged { t: time::now_unix(), session: session_id, subagent: payload_is_from_a_subagent(payload), owner_reads: payload_says_the_owner_reads_the_answer(payload), cwd, reply: msg, prompt: last_prompt, commands, held: verdict.block_reason.is_some(), warn: verdict.warn_reason.is_some(), why: said });
    serve::corpus::record_reply(db_path, &row);
}

/// The owner's own last typed prompt (`respond::last_user_prompt`, for the
/// guard's `list_request_any_of` exemption) and the shell commands the assistant
/// ran in this turn (`respond::turn_commands`), both read out of the transcript
/// the payload names, from ONE read of it: a long session's file is large, and
/// reading it twice per Stop cost seconds. Both are empty on anything
/// unreadable (no `transcript_path`, the file is gone), fail-open: the
/// exemption then does not apply and no evidence is claimed.
fn turn_view_from_payload(payload: &Value) -> (String, Vec<String>) {
    let Some(path) = payload.get("transcript_path").and_then(|v| v.as_str()) else {
        return (String::new(), Vec::new());
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return (String::new(), Vec::new());
    };
    (respond::last_user_prompt(&text).unwrap_or_default(), respond::turn_commands(&text))
}

/// This invocation's own session identity: the payload's own `session_id`
/// when it is a real, non-empty string, or - only when that is missing -
/// a value made up fresh for this one process, never shared with any other
/// call.
///
/// Why: measured against a copy of the live store on
/// The old fallback was the bare literal `"hook"`, shared by
/// EVERY call that ever reached it: a scratch probe over a copy of the real
/// store (never the live one) found 27 distinct items already served under
/// the literal session_id `"hook"` - proof this fallback has already fired
/// for real, more than once, and every one of those firings landed in the
/// SAME bucket. `judgement_debt`'s own session filter
/// (`EventStore::served_ids_in_session`) is only as honest as the identity
/// behind it: if this session's own call and some earlier, unrelated call
/// both fall back to the one shared constant, this session inherits
/// whatever the other one served, which is exactly the "asked to judge
/// something it never saw fire" defect this whole file's `judgement_debt`
/// and `crowding_debt` exist to prevent - just moved one layer down, into
/// the identity the filters trust rather than into the filters themselves.
///
/// A FRESH, ONE-OFF VALUE IS THE HONEST DEGRADATION. This binary is one-shot
/// per hook event (see this file's own module doc comment: JSON in, JSON
/// out, exit), so a missing `session_id` already means nothing here can
/// truthfully be tied to any other call, before or after. Manufacturing a
/// unique identity instead of a shared one cannot make that worse - a call
/// with no real session_id still records its own delivery under SOME
/// identity, and every debt that reads it back (`served_ids_in_session`,
/// the crowding watermark, the teeth-asked sidecar) simply finds nothing
/// under a brand new value and stays quiet, the same safe "owes nothing"
/// answer a session that truly saw nothing already gets. What it no longer
/// does is let two unrelated callers merge into one.
///
/// No new dependency for this: `std::process::id()` plus a nanosecond
/// timestamp is unique enough for a defensive fallback that a correctly
/// behaving Claude Code installation should never actually reach.
fn resolve_session_id(payload: &Value) -> String {
    match payload.get("session_id").and_then(|v| v.as_str()) {
        Some(id) if !id.is_empty() => id.to_string(),
        _ => fresh_session_id(),
    }
}

fn fresh_session_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    format!("no-session-id-{}-{nanos}", std::process::id())
}

#[cfg(test)]
mod panic_place_tests {
    use super::panic_place;

    #[test]
    fn a_panic_place_keeps_the_crate_and_source_file_and_never_a_home_folder() {
        assert_eq!(panic_place("serve\\src\\bin\\serve.rs", 12), "serve/src/bin/serve.rs:12");
        assert_eq!(panic_place("serve/src/live.rs", 3), "serve/src/live.rs:3");
        assert_eq!(
            panic_place("C:\\Users\\someone\\.cargo\\registry\\src\\index.crates.io-abc\\regex-1.10.0\\src\\lib.rs", 7),
            "regex-1.10.0/src/lib.rs:7"
        );
        assert_eq!(panic_place("/rustc/abc123/library/core/src/option.rs", 9), "core/src/option.rs:9");
        assert_eq!(panic_place("main.rs", 1), "main.rs:1");
    }
}

#[cfg(test)]
mod resolve_session_id_tests {
    use super::*;

    #[test]
    fn a_real_session_id_is_used_as_is() {
        let payload = serde_json::json!({"session_id": "abc-123"});
        assert_eq!(resolve_session_id(&payload), "abc-123");
    }

    /// Why: measured against a copy of the live store on
    /// The old fallback was the bare literal `"hook"`, shared by
    /// every call that ever reached it - a scratch probe over a copy of the
    /// real store found 27 distinct items already served under that one
    /// literal session_id, proof this path has fired for real and every
    /// firing landed in the same bucket. Two calls that both lack a
    /// `session_id` must never collide on the value this function hands
    /// back, or `served_ids_in_session` inherits one caller's history for
    /// the other - the exact cross-session leak `judgement_debt`'s own
    /// session filter exists to prevent, just moved into the identity
    /// instead of the filter.
    #[test]
    fn two_payloads_missing_session_id_never_resolve_to_the_same_identity() {
        let missing = serde_json::json!({});
        let a = resolve_session_id(&missing);
        let b = resolve_session_id(&missing);
        assert_ne!(a, b, "two separate invocations must never share one manufactured identity");
    }

    #[test]
    fn a_missing_session_id_is_never_the_old_shared_literal() {
        let payload = serde_json::json!({});
        assert_ne!(
            resolve_session_id(&payload),
            "hook",
            "the fallback must no longer be a constant every caller could collide on"
        );
    }

    #[test]
    fn an_empty_string_session_id_is_treated_the_same_as_a_missing_one() {
        let payload = serde_json::json!({"session_id": ""});
        let a = resolve_session_id(&payload);
        let b = resolve_session_id(&payload);
        assert_ne!(a, b, "an empty string is not a real identity either, and must not become one shared bucket");
    }

    #[test]
    fn a_non_string_session_id_falls_back_the_same_way() {
        let payload = serde_json::json!({"session_id": 12345});
        assert_ne!(resolve_session_id(&payload), "12345");
        assert_ne!(resolve_session_id(&payload), "hook");
    }
}

/// `serve::person_line` applied to a block, once, as `systemMessage`: at STOP
/// (the turn that will not end) and at PRE-TOOL-USE (an action that was
/// refused), in the language recorded with `install --set-language` (English
/// when none is set). Anything else is returned unchanged.
fn with_line_for_the_person(event: &str, out: Option<HookOutput>, language: Option<&str>) -> Option<HookOutput> {
    if event != "Stop" && event != "PreToolUse" {
        return out;
    }
    match out {
        Some(HookOutput::Decision(mut verdict)) => {
            let is_block = verdict.get("decision").and_then(Value::as_str) == Some("block");
            if is_block && verdict.get("systemMessage").is_none() {
                let reason = verdict.get("reason").and_then(Value::as_str).unwrap_or("");
                let line = serve::person_line::line(serve::person_line::classify(event, reason), language);
                verdict["systemMessage"] = Value::String(line.to_string());
            }
            Some(HookOutput::Decision(verdict))
        }
        other => other,
    }
}

#[cfg(test)]
mod line_for_the_person_tests {
    use super::*;

    fn block(reason: &str) -> Option<HookOutput> {
        Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason })))
    }

    fn line_of(out: Option<HookOutput>) -> String {
        match out {
            Some(HookOutput::Decision(v)) => v["systemMessage"].as_str().unwrap_or_default().to_string(),
            _ => String::new(),
        }
    }

    #[test]
    fn every_kind_of_block_gets_one_plain_line_and_keeps_its_reason() {
        let cases = [
            ("Stop", "[THOR] The evaluation of 'x' is still open"),
            ("Stop", "[THOR] The owner may have just stated a NEW durable decision"),
            ("Stop", "[THOR] a reply rule fired"),
            ("Stop", "[THOR] Script file(s) were written outside any git repository during this session\n\nThe evaluation of 'x' is still open"),
        ];
        for (event, reason) in cases {
            let out = with_line_for_the_person(event, block(reason), None);
            let Some(HookOutput::Decision(v)) = &out else { panic!("{event}: lost the block") };
            assert_eq!(v["reason"], reason, "the assistant's own text is untouched");
            assert_eq!(v["decision"], "block");
            let line = line_of(out);
            assert!(line.contains("You do not need to do anything") || line.contains("is needed from you"), "{event}: {line}");
            for jargon in ["falsifier", "scope", "hook", "retract", "teeth", "evaluation", "A4"] {
                assert!(!line.contains(jargon), "{event}: the plain line must not use {jargon:?}: {line}");
            }
        }
    }

    #[test]
    fn the_leftover_script_hold_is_described_as_itself_even_with_an_evaluation_ask_beside_it() {
        let out = with_line_for_the_person(
            "Stop",
            block("[THOR] Script file(s) were written outside any git repository during this session\n\nThe evaluation of 'x' is still open"),
            None,
        );
        let line = line_of(out);
        assert!(line.contains("small helper files"), "{line}");
        assert!(!line.contains("memory"), "it is not the evaluation sentence: {line}");
    }

    #[test]
    fn a_tool_call_refusal_gets_a_plain_line_and_keeps_its_reason() {
        let reason = "[THOR] rule r1 forbids this text";
        let out = with_line_for_the_person("PreToolUse", block(reason), None);
        let Some(HookOutput::Decision(v)) = &out else { panic!("lost the block") };
        assert_eq!(v["reason"], reason, "the assistant's own text is untouched");
        let line = line_of(out);
        assert!(line.contains("stopped one step") && line.contains("You do not need to do anything"), "{line}");
        let approval = line_of(with_line_for_the_person("PreToolUse", block("[THOR] rule r2 applies here: this call needs the owner's explicit go"), None));
        assert!(approval.contains("needs your OK first"), "{approval}");
    }

    #[test]
    fn the_setup_and_notes_out_of_date_holds_get_their_own_sentence() {
        let setup = line_of(with_line_for_the_person("Stop", block("[THOR] ... has not been walked through setup yet"), None));
        assert_eq!(setup, serve::person_line::line(serve::person_line::Hold::Setup, None));
        assert!(line_of(with_line_for_the_person("Stop", block("[THOR] These rules could not prove themselves while work was going on"), None)).contains("out of date"));
    }

    /// The line follows the language recorded with `install --set-language`, and
    /// a hold that matches no kind gets a sentence that is true for any hold,
    /// never the old "rewrite an answer that is too long".
    #[test]
    fn the_line_follows_the_chosen_language_and_the_fall_through_is_neutral() {
        let order = "[THOR] order-earlier-work: one last setup step is still owed";
        let nl = line_of(with_line_for_the_person("Stop", block(order), Some("nl")));
        assert!(nl.contains("laatste stap"), "{nl}");
        let en = line_of(with_line_for_the_person("Stop", block(order), None));
        assert!(en.contains("last setup step"), "{en}");
        let unknown = line_of(with_line_for_the_person("Stop", block("[THOR] something new"), Some("de")));
        assert!(unknown.contains("Kleinigkeit") && !unknown.contains("too long"), "{unknown}");
        let neutral = line_of(with_line_for_the_person("Stop", block("[THOR] something new"), None));
        assert_eq!(neutral, "THOR asks your assistant to finish one small thing first. Nothing is needed from you.");
    }

    /// The hold for a note on a full place: short, three steps with their exact
    /// calls, the names of the notes on the place, and no leftover jargon.
    #[test]
    fn the_crowded_place_hold_is_short_and_names_the_calls() {
        let names: Vec<String> = ["run-tests-before-commit", "commit-hygiene", "never-commit-a-secret"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let text = crowded_hold_text("my-first-rule", "the moment 'commit'", &names);
        assert!(text.chars().count() <= 700, "{} chars: {text}", text.chars().count());
        for call in ["revise(id: 'my-first-rule', targets:", "retract(id: 'my-first-rule'", "crowded-on-purpose"] {
            assert!(text.contains(call), "{call}: {text}");
        }
        assert!(text.contains("commit-hygiene") && text.contains("(1)") && text.contains("(2)") && text.contains("(3)"), "{text}");
        for old in ["FOLD", "RE-ANCHOR", "LEAVE IT", "DESCRIPTIONS"] {
            assert!(!text.contains(old), "{old}");
        }
        assert_eq!(serve::person_line::classify("Stop", &text), serve::person_line::Hold::Crowded);
    }

    #[test]
    fn a_clause_that_starts_a_sentence_gets_a_capital() {
        assert_eq!(capitalised("the person answered: if they accepted"), "The person answered: if they accepted");
        assert_eq!(capitalised(""), "");
    }

    #[test]
    fn only_a_block_gets_a_line() {
        let warn = with_line_for_the_person("Stop", Some(HookOutput::Warn { text: "x".to_string() }), None);
        assert!(matches!(warn, Some(HookOutput::Warn { .. })));
        assert!(with_line_for_the_person("Stop", None, None).is_none());
        let already = Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": "r", "systemMessage": "mine" })));
        assert_eq!(line_of(with_line_for_the_person("Stop", already, None)), "mine");
    }
}

/// Where the last panic of this process happened, `crate/src/file.rs:line`.
static PANIC_AT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// A panic location as a bug write-up may carry it: from the crate folder on,
/// never an absolute path (a dependency panics inside the cargo registry, in a
/// folder named after the user's home).
fn panic_place(file: &str, line: u32) -> String {
    let flat = file.replace('\\', "/");
    let tail = match flat.rfind("/src/") {
        Some(at) => {
            let before = &flat[..at];
            let krate = before.rsplit('/').next().unwrap_or("");
            format!("{krate}{}", &flat[at..])
        }
        None => flat.rsplit('/').next().unwrap_or("").to_string(),
    };
    format!("{}:{line}", tail.trim_start_matches('/'))
}

/// How much of a prompt's context may already be there for the bug nudge to
/// still ride along (the nudge is about 4 KB; the context stays far below the
/// size Claude Code keeps whole).
const BUG_NUDGE_ROOM_BYTES: usize = 3_500;

/// `actor` is the actor stamped on every delivery (`ItemServed`) this call
/// makes - `usefulness::ASSISTANT_DELIVERY_ACTOR` ("hook") for an ordinary
/// run, or whatever `--actor` validated for a caller that is not an
/// assistant harness (see that constant's own doc comment, and `Command::
/// Hook`'s own doc comment on `actor`/`no_record`). `no_record` true skips
/// every one of the three `deliver::record_delivery*` calls below entirely -
/// for a measurement run - while leaving everything else, stdout included,
/// completely unaffected: `ids` is computed exactly as before either way,
/// only the write itself is skipped. It also holds the store's directory
/// read-only for the whole call (`serve::store_dir`), so no state file beside
/// the store is written either and the store is opened read-only.
///
/// One hook call: `hook_inner` decides what the surfaces say, and this hands a
/// Stop notice that does not hold the turn on to the session's next turn
/// Since 2.5 such a notice goes out at Stop as
/// `systemMessage` only - for the owner, never waking the model - so the agent
/// would otherwise never learn it: it is queued once, and the session's next
/// `UserPromptSubmit` opens with it as context. Never for a subagent, never on
/// a hook run that records nothing.
fn hook_once(db_path: &Path, payload_text: Option<String>, actor: &str, no_record: bool) -> Option<HookOutput> {
    let no_record = no_record || serve::store_dir::is_copy(db_path);
    let raw = match payload_text {
        Some(text) => text,
        None => {
            let mut raw = String::new();
            std::io::stdin().read_to_string(&mut raw).ok()?;
            raw
        }
    };
    let payload: Option<Value> = serde_json::from_str(&raw).ok();
    let event_name: String =
        payload.as_ref().and_then(|p| p.get("hook_event_name")).and_then(|v| v.as_str()).unwrap_or("PreToolUse").to_string();
    let language = serve::plan::reply_language(db_path);
    serve::trace::point("before the hook itself");
    let out = with_line_for_the_person(&event_name, hook_inner(db_path, Some(raw), actor, no_record), language.as_deref());
    serve::trace::point("after the hook itself");
    // Every Stop and whether it held the turn, for doctor's volume line
    if let (true, "Stop", Some(p)) = (!no_record, event_name.as_str(), payload.as_ref()) {
        serve::volume::record_stop(db_path, &resolve_session_id(p), matches!(out, Some(HookOutput::Decision(_))));
    }
    let Some(payload) = payload.filter(|p| !no_record && !payload_is_from_a_subagent(p)) else { return out };
    // Every Stop looks at the setting files the owner edits by hand (a few small files): a change put
    // back before the next session start is still named there (`serve::mode_files`).
    if event_name == "Stop" {
        serve::mode_files::note_at_stop(db_path);
    }
    let session_id = resolve_session_id(&payload);
    match (event_name.as_str(), out) {
        ("Stop", Some(HookOutput::Warn { text })) => {
            serve::next_turn::queue(db_path, &session_id, &text);
            Some(HookOutput::Warn { text })
        }
        ("UserPromptSubmit", out @ (None | Some(HookOutput::Context { .. }) | Some(HookOutput::ContextWithNotice { .. }))) => {
            let waiting = serve::next_turn::take(db_path, &session_id);
            // After a compaction the owner's own last messages come back once, with the first
            // hook call that can carry them (`serve::compact_handback`).
            let handback = serve::compact_handback::take(db_path, &session_id, serve::time::now_unix());
            // THE BUG NUDGE (`serve::thor_bugs`): at most one THOR bug
            // candidate per session, on the first prompt the owner typed, and
            // never when this prompt already carries a long block (an
            // evaluation start note): it is deferred, not spent.
            let in_front: usize = match &out {
                Some(HookOutput::Context { block, .. }) | Some(HookOutput::ContextWithNotice { block, .. }) => block.len(),
                _ => 0,
            };
            let owner_typed = payload.get("prompt").and_then(|v| v.as_str()).is_some_and(serve::prompt::is_owners_own_text);
            let bug_nudge = (owner_typed && in_front < BUG_NUDGE_ROOM_BYTES)
                .then(|| serve::thor_bugs::nudge_for_session(db_path, &session_id, serve::time::now_unix()))
                .flatten();
            // THE LENGTH REMINDER (`serve::length_reminder`): one short line on
            // every prompt the owner types, so the limit is fresh when the answer
            // is written. Left out when the prompt already carries a long block.
            let length_line =
                (owner_typed && in_front < BUG_NUDGE_ROOM_BYTES).then(|| serve::length_reminder::for_prompt(db_path)).flatten();
            if waiting.is_empty() && bug_nudge.is_none() && length_line.is_none() && handback.is_none() {
                return out;
            }
            let mut notes = handback.unwrap_or_default();
            if !waiting.is_empty() {
                if !notes.is_empty() {
                    notes.push_str("\n\n");
                }
                notes.push_str(&serve::next_turn::render(&waiting));
            }
            if let Some(line) = length_line {
                if !notes.is_empty() {
                    notes.push_str("\n\n");
                }
                notes.push_str(&line);
            }
            if let Some(nudge) = bug_nudge {
                if !notes.is_empty() {
                    notes.push_str("\n\n");
                }
                notes.push_str(&nudge);
            }
            let with = |block: String| if block.is_empty() { notes.clone() } else { format!("{notes}\n\n{block}") };
            Some(match out {
                None => HookOutput::Context { event_name: event_name.to_string(), block: notes, verdicts: Vec::new() },
                Some(HookOutput::Context { event_name, block, verdicts }) => HookOutput::Context { event_name, block: with(block), verdicts },
                Some(HookOutput::ContextWithNotice { event_name, block, notice, verdicts }) => {
                    HookOutput::ContextWithNotice { event_name, block: with(block), notice, verdicts }
                }
                Some(other) => other,
            })
        }
        // A session start after a compaction: the session is owed the owner's last messages.
        ("SessionStart", out) => {
            if payload.get("source").and_then(|v| v.as_str()) == Some("compact") {
                serve::compact_handback::owe(db_path, &session_id, serve::time::now_unix());
            }
            out
        }
        // The first tool call after a compaction carries them, when the next prompt has not yet.
        // A refusal is never touched.
        ("PreToolUse", out @ (None | Some(HookOutput::Context { .. }) | Some(HookOutput::ContextWithNotice { .. }))) => {
            let Some(handback) = serve::compact_handback::take(db_path, &session_id, serve::time::now_unix()) else { return out };
            let with = |block: String| if block.is_empty() { handback.clone() } else { format!("{handback}\n\n{block}") };
            Some(match out {
                None => HookOutput::Context { event_name: event_name.to_string(), block: handback, verdicts: Vec::new() },
                Some(HookOutput::Context { event_name, block, verdicts }) => HookOutput::Context { event_name, block: with(block), verdicts },
                Some(HookOutput::ContextWithNotice { event_name, block, notice, verdicts }) => {
                    HookOutput::ContextWithNotice { event_name, block: with(block), notice, verdicts }
                }
                Some(other) => other,
            })
        }
        (_, out) => out,
    }
}

/// Each shown fact with the values it is anchored to, for the excerpt of
/// where it fired (`deliver::record_delivery_around_anchors`).
/// Where a PROMPT fired an item, for the log: "(prompt)" and the anchor or
/// moment words of the item that this prompt matched - never the prompt's own
/// text, which is the owner's and must not land in an append-only log.
fn prompt_place(bindings: &[model::item::Binding], input: &ServeInput) -> String {
    let mut words: Vec<String> = Vec::new();
    for binding in bindings {
        let word = match binding {
            model::item::Binding::Moment(action) if input.moments.contains(action) => action.as_str().to_string(),
            model::item::Binding::Target { kind, value } if input.targets.contains(&(*kind, value.clone())) => {
                model::normalize::last_segment(&model::normalize::normalize_target(value)).to_string()
            }
            _ => continue,
        };
        if !words.contains(&word) {
            words.push(word);
        }
    }
    match words.is_empty() {
        true => "(prompt)".to_string(),
        false => format!("(prompt) {}", words.join(", ")),
    }
}

fn anchors_of(shown: &[RankedItem]) -> Vec<(String, Vec<String>)> {
    shown
        .iter()
        .map(|r| {
            let anchors = r
                .item
                .bindings
                .iter()
                .filter_map(|b| match b {
                    model::item::Binding::Target { value, .. } => Some(value.clone()),
                    _ => None,
                })
                .collect();
            (r.id.clone(), anchors)
        })
        .collect()
}

fn hook_inner(db_path: &Path, payload_text: Option<String>, actor: &str, no_record: bool) -> Option<HookOutput> {
    serve::trace::point("start");
    // A COPY store (marker beside it) never records: it behaves as `--no-record`,
    // except that the once-per-context counts and the telemetry sidecar still work.
    let copy = serve::store_dir::is_copy(db_path);
    let no_record = no_record || copy;
    let remember_shown = !no_record || copy;
    let _hold = serve::store_dir::hold_for(db_path, no_record);
    // `payload_text` is `Some` only when the caller already read stdin (see
    // `cmd_hook`'s `--diagnose` path, which has to read it to say anything
    // about it). stdin can only be consumed once, so it is read HERE for a
    // normal run and handed over for that one.
    let raw = match payload_text {
        Some(text) => text,
        None => {
            let mut raw = String::new();
            std::io::stdin().read_to_string(&mut raw).ok()?;
            raw
        }
    };
    let mut payload: Value = serde_json::from_str(&raw).ok()?;
    // A command too long to be read in one piece is kept as it came in, for the guards that
    // refuse: they read it piece by piece (`serve::input::pieces`), so the cut below hides
    // nothing from them.
    let uncut_pieces: Vec<Value> = serve::input::uncut_command(&payload)
        .map(|command| serve::input::pieces(&command).into_iter().map(|piece| serde_json::json!({ "command": piece })).collect())
        .unwrap_or_default();
    // Extreme input is cut before anything reads it (`serve::input::clamp_payload`).
    serve::input::clamp_payload(&mut payload);

    let event_name = payload
        .get("hook_event_name")
        .and_then(|v| v.as_str())
        .unwrap_or("PreToolUse")
        .to_string();

    let session_id = resolve_session_id(&payload);
    // The per-session state files stay small: note that this session is in use, and once a day
    // drop the entries of sessions unused for 90 days (`serve::session_upkeep`).
    if !no_record {
        let now = time::now_unix();
        serve::session_upkeep::touch(db_path, &session_id, now);
        if event_name == "SessionStart" {
            serve::session_upkeep::prune_if_due(db_path, now);
            // A failure of THOR's own hook that was the last line of a session whose Stop never
            // came again is recorded here, by any later session (`attest::record_held_hook_faults`).
            serve::attest::record_held_hook_faults_at(db_path);
        }
    }

    // Surface 5, the Response Guard - handled FIRST and without opening the
    // store, because it watches the assistant's reply, not the memory. See
    // `serve::respond` for the whole story of why this surface had to be
    // rebuilt. Reads the assistant's last message straight from the payload
    // (Claude Code puts it there), and the owner's own last prompt from the
    // transcript `transcript_path` names (`last_user_prompt_from_payload` -
    // there is no payload field for that the way there is for the reply;
    // see that function's own doc comment), refuses to re-fire when a guard
    // already fired this turn (loop safety), and asks
    // `respond::guard_verdict` for BOTH tiers at once (SPEC-ENFORCEMENT.md
    // 1.1's three verdicts, `respond::GuardVerdict`) instead of the old
    // `respond::block_reason`, which could only ever see BLOCK. A BLOCK
    // reason returns immediately below, exactly as `block_reason` always did
    // - nothing after it in this function runs. A WARN reason (no block) is
    // instead held in `warn_text` rather than returned here: the ordering
    // guarantee this task exists to keep is that a WARN must never suppress
    // or delay Lane C's capture check or the stale-rule guard below, so it
    // only ever becomes visible (as `HookOutput::Warn`) at whichever point
    // below first finds nothing else to say - see `HookOutput::Warn`'s own
    // doc comment for the JSON shape this produces and exactly what is
    // proven versus assumed about it. Every error path (no rulebook,
    // unreadable rulebook, malformed JSON) yields neither tier - `warn_text`
    // stays `None` - and falls through the same way, either to Lane C's
    // capture check below (still on this Stop event) or, for every other
    // event name, past this whole block.
    if event_name == "Stop" {
        // FIELD EVIDENCE, RECORDED ONCE (X3). Every refusal of this session
        // with no recorded verdict yet is checked against the session's own
        // transcript and the answer written to the log, at every Stop,
        // `stop_hook_active` or not: it never holds a turn, and transcripts
        // are deleted after about 30 days, so the answer has to be kept while
        // it can still be given. The main session's Stop also covers its
        // subagents' files (`serve::attest`'s reader walks them).
        // The same for every WRITE of this session through THOR's tool
        // server: verified against the transcript once every line
        // of the call is on disk, and recorded once - the only thing a
        // judgement-debt reader ever counts a verdict by.
        // AN EVALUATION WHOSE MACHINE PASS WAS CUT OFF: a start
        // record with no batch means the hook that started the evaluation
        // was killed between its two writes. This Stop finishes the pass and
        // writes the batch record before anything else, and the session is
        // shown the start note with what is now its to do (`resumed_note`
        // below). Never for a subagent's Stop: the evaluation is the main
        // session's.
        let mut resumed: Vec<model::store::EvaluationStart> = Vec::new();
        // THE UPKEEP BUDGET (`serve::stop_budget`): the steps below that only
        // catch the log up with things already done each ask it before they
        // start, and once it is spent they wait for the next Stop. The checks
        // that refuse or protect never ask.
        let budget = serve::stop_budget::StopBudget::for_session(db_path, &session_id);
        if !no_record {
            if let Ok(mut store) = serve::store_dir::open_existing(db_path) {
                if budget.allow(db_path, "refusal verifications", true) {
                    serve::attest::record_refusal_verifications(&mut store, &session_id);
                }
                if budget.allow(db_path, "write verifications", true) {
                    serve::attest::record_write_verifications(&mut store, &session_id);
                }
                if !payload_is_from_a_subagent(&payload) {
                    // ANOTHER SESSION'S WRITES on this session's open
                    // evaluation lists: checked here, so a filing
                    // never waits on a session that went quiet.
                    if budget.allow(db_path, "foreign write verifications", true) {
                        serve::attest::record_foreign_write_verifications(&mut store, &session_id);
                    }
                    // A hook Claude Code could not start leaves a record in
                    // the transcript and nothing in THOR: written to the log
                    // here, so the evaluation's machine section can say so.
                    if budget.allow(db_path, "hook faults", true) {
                        let more = || budget.allow(db_path, "hook faults", true);
                        serve::attest::record_hook_faults_until(&mut store, &session_id, serve::claude_dirs::projects_dir().as_deref(), &more);
                        // Failures an earlier scan of ANY session held back, now settled.
                        serve::attest::record_held_hook_faults(&mut store);
                    }
                    // The notes this session read with `get`: a useful mark on a pinned note
                    // listed for a re-read counts only after one.
                    if budget.allow(db_path, "note reads", true) {
                        let more = || budget.allow(db_path, "note reads", true);
                        serve::attest::record_note_reads_until(&mut store, &session_id, serve::claude_dirs::projects_dir().as_deref(), &more);
                    }
                    // THE READER OF A FILING: every evaluation
                    // report on file whose filing has no validator record
                    // yet is validated once - after the verifications above,
                    // which it reads - and the answer recorded.
                    if budget.allow(db_path, "report validation", true) {
                        serve::eval_filing::validate_new_reports(&mut store, serve::claude_dirs::projects_dir().as_deref(), &session_id);
                    }
                    if budget.allow(db_path, "evaluation resume", true) {
                        resumed = serve::eval_session::resume(&mut store, &session_id);
                    }
                }
            }
            // The evaluation's old handover file is gone for good:
            // the start lives in the log now, and nothing reads the file.
            serve::eval_session::retire_handover_sidecar(db_path);
            // THE REAL-CALL CORPUS (`serve::corpus`): the tool calls this
            // session made since the last Stop, appended to a bounded sidecar
            // beside the store, so the standing sweep can try every rule
            // against what really happened. Read from the transcripts this
            // Stop already reads, only what is new, within a time box. A
            // subagent's Stop adds nothing: the main session's covers its
            // files.
            if !payload_is_from_a_subagent(&payload) && budget.allow(db_path, "real-call corpus", true) {
                let named = payload.get("transcript_path").and_then(|v| v.as_str()).map(Path::new);
                let at = payload.get("cwd").and_then(|v| v.as_str()).map(Path::new);
                let fallback = project::session_project(db_path, &session_id, at);
                serve::corpus::record_session(
                    db_path,
                    &session_id,
                    named,
                    serve::claude_dirs::projects_dir().as_deref(),
                    fallback.as_deref(),
                    time::now_unix(),
                );
            }
        }
        let already_fired = payload.get("stop_hook_active").and_then(|v| v.as_bool()).unwrap_or(false);
        // What the session is told when this Stop finished a cut-off pass.
        // It never replaces the Response Guard below - an early return here
        // would blind it for this Stop, the mistake this arm has made twice
        // before. It RIDES WITH the guard's own verdict instead: appended to
        // its block or its warning, and a block of its own only once the
        // guard had none.
        let resumed_note: Option<String> = (!resumed.is_empty())
            .then(|| resumed.iter().map(serve::eval_session::resumed_note).collect::<Vec<_>>().join("\n\n"));
        let with_resumed = |text: String| match &resumed_note {
            Some(note) => format!("{text}\n\n{note}"),
            None => text,
        };
        let msg = payload.get("last_assistant_message").and_then(|v| v.as_str()).unwrap_or("");
        // The Response Guard's rulebook judges the SHAPE of a reply (length,
        // a summary first, evidence for a claim) for the OWNER's own
        // reading. An agent's reply is read and judged by the main session,
        // not by him, so a rule of that KIND should not reach it - but two of
        // the rulebook's own rules are not about how a reply reads, they are
        // about whether the agent told the truth (a claim of having checked
        // something with no evidence, a claim that something could not be
        // reached without trying), and those must keep catching a subagent
        // exactly as they catch the owner's own main session: a subagent
        // that lies about either is the same lazy-agent behaviour this whole
        // project exists to catch, regardless of who reads the lie. So the
        // call into `respond::guard_verdict` is never skipped for a
        // subagent: `is_subagent` is PASSED INTO it instead, and each rule in
        // the rulebook carries its own optional `owner_reading_only` field
        // deciding whether THAT rule is exempt for a subagent payload - see
        // `respond.rs`'s own "READER SCOPE" doc comment, right above
        // `evaluate_opt_in`, for the field, its default, and the
        // measurement (15 of 25 real agent reports refused on style rules
        // alone, zero on the honesty rules) that decided it.
        //
        // Computed once, here, and read by both verdict computations below
        // (the `already_fired` retry pass and the ordinary first pass), each
        // passing it into its OWN call into `respond::guard_verdict` rather
        // than sharing one early return - this project has measured twice
        // what a single early return across several gates does to the ones
        // after it (the rule about a loop guard blinding a whole hook). Every
        // debt below (`setup_debt`, Lane C's `capture_stop_check`,
        // `crowding_debt`, `judgement_debt`, `stale_guard_stop_check`) and
        // the backlog burn (`teeth_debt`) reuses this same value but decides
        // its own subagent scope independently, at its own call site.
        let is_subagent = payload_is_from_a_subagent(&payload);
        // Who READS this answer, which is a different question from who
        // wrote it: an agent's answer is normally read by the session that
        // spawned it, but a caller can say the owner reads it himself
        // (`payload_says_the_owner_reads_the_answer`). Only the Response
        // Guard's reader-scoped rules read this; every debt below keeps
        // reading `is_subagent`, so the agent's own session separation holds.
        let reader_is_an_agent = is_subagent && !payload_says_the_owner_reads_the_answer(&payload);
        // A `path:line` citation, a line number next to a file name, or a
        // commit in the answer counts as evidence only when it is real: a line
        // under the session's own working directory, a commit in its git
        // repository - and only when the payload names a working directory
        // that exists; without it the Response Guard judges all of them by
        // their shape, as before. See `respond`'s own "checked evidence"
        // section, `cited_line_exists` and `real_commits`.
        let payload_cwd = payload.get("cwd").and_then(|v| v.as_str()).map(PathBuf::from);
        let evidence_root: Option<PathBuf> = payload_cwd.as_deref().and_then(|cwd| cwd.canonicalize().ok());
        let look_up_citation =
            |cited: &str, line: u64| evidence_root.as_deref().is_some_and(|root| serve::evidence::cited_line_exists(root, cited, line));
        // git is handed the working directory as the payload names it, never
        // the canonical form: on Windows that is a `\\?\` path, which is not
        // one every git build reads.
        let look_up_commits = |candidates: &[String]| payload_cwd.as_deref().and_then(|cwd| serve::evidence::real_commits(cwd, candidates));
        let evidence_lookup =
            respond::EvidenceLookup { line_exists: &look_up_citation, real_commits: &look_up_commits };
        let citation_lookup: Option<&respond::EvidenceLookup> =
            if evidence_root.is_some() { Some(&evidence_lookup) } else { None };
        // Why: "my
        // TLDR rules worked an hour ago and now they are gone."
        //
        // `stop_hook_active` means a Stop hook already held this turn once.
        // Returning None on it was loop safety, and it was too wide: it
        // switched off the Response Guard as well as the debts. That went
        // unnoticed while blocks were rare. The moment one debt started
        // firing every turn, EVERY follow-up reply landed in an already-fired
        // turn, and the guard silently stopped watching any of them - exactly
        // the replies most likely to need it, since they come after a nudge.
        //
        // So the second pass still reads the reply and still says what it
        // found, as a WARN. A warning cannot hold the turn, so it cannot
        // loop; the loop safety that matters is keeping BLOCK to one pass,
        // not going blind. Only the EMPTY-message case is an early-out here
        // any more (`is_subagent` is no longer folded into it - see this
        // arm's own `is_subagent` doc comment above for why): a subagent
        // payload still reaches `respond::guard_verdict` below, exactly like
        // the owner's own main session, and it is `guard_verdict` itself
        // that decides, rule by rule, whether `is_subagent` excuses this
        // particular fire.
        if already_fired {
            // The retry Stop of a held turn never holds the tidy step again, but it
            // still records this conversation's stake (the proposal may have been
            // shown in the very turn that was held) and may settle the step.
            if !is_subagent && !copy && !no_record && !session_kind(&payload).headless {
                let _ = order_debt(db_path, &payload, &session_id, no_record);
            }
            // A Stop that already held this turn once may not hold it again
            // (loop safety): a resumed note still arrives, as a warning.
            // ONE EXCEPTION: the evaluation this session owes. Field
            // case both sessions did their evaluation work inside
            // the turn the ask held, ended it to "file next turn", and this
            // branch let both go silently - no next turn ever came. So while
            // this session's evaluation is open and unfiled (or was just
            // voided and is still due), this Stop holds again - but only after
            // the session did something since the last hold, and at most
            // `REHOLD_MAX` times in one turn, so it can never loop.
            let guard_text = (!msg.trim().is_empty()).then(|| {
                let rulebook_text = respond::rulebook_with_language(
                    std::fs::read_to_string(respond::default_rulebook_path(db_path)).ok(),
                    serve::plan::reply_language(db_path).as_deref(),
                );
                let (last_prompt, commands) = turn_view_from_payload(&payload);
                let verdict = respond::guard_verdict_in_turn(
                    rulebook_text.as_deref(),
                    msg,
                    &last_prompt,
                    reader_is_an_agent,
                    citation_lookup,
                    &commands,
                );
                record_reply_in_corpus(db_path, &payload, &session_id, msg, &last_prompt, &commands, &verdict, no_record);
                verdict.block_reason.or(verdict.warn_reason)
            });
            let guard_text = guard_text.flatten();
            // THE LEASE GOES BACK WHEN THE DEBT IS PAID. The retry
            // Stop that follows a paid debt returns here and never reaches the
            // release at the end of the first-pass arm: field case
            // a session kept the project's lease 34 minutes after it had
            // paid, and any other session owing there was told "held
            // elsewhere" for as long.
            if !is_subagent && !no_record {
                release_lease_when_paid(db_path, &session_id);
            }
            let owed = match (is_subagent, copy) {
                (true, _) => None,
                // A copy's own filing: handed the call that sends its proof as
                // soon as the transcript shows it, held again (a few times)
                // while it is not.
                (false, true) => {
                    let cwd = payload.get("cwd").and_then(|v| v.as_str()).map(Path::new);
                    let at = project::session_project(db_path, &session_id, cwd);
                    match copy_eval_stop(db_path, &session_id, at.as_deref(), false) {
                        EvalStop::Ask(text) => Some(Rehold::Hold(text)),
                        EvalStop::Elsewhere(line) => Some(Rehold::Say(line)),
                        EvalStop::Quiet => None,
                    }
                }
                (false, false) if no_record => None,
                (false, false) => evaluation_after_a_hold(db_path, &session_id, &payload),
            };
            match owed {
                Some(Rehold::Hold(reason)) => {
                    let parts: Vec<String> = resumed_note.clone().into_iter().chain(guard_text.clone()).chain(std::iter::once(reason)).collect();
                    return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": parts.join("\n\n") })));
                }
                Some(Rehold::Say(line)) => {
                    let parts: Vec<String> = resumed_note.clone().into_iter().chain(guard_text.clone()).chain(std::iter::once(line)).collect();
                    return Some(HookOutput::Warn { text: parts.join("\n\n") });
                }
                None => {}
            }
            let text = match guard_text {
                Some(text) => with_resumed(text),
                None => resumed_note?,
            };
            return Some(HookOutput::Warn { text });
        }
        // A first-pass Stop of a main session: where the log stands, so a
        // later Stop in this same turn can tell whether the session did
        // anything since (`evaluation_after_a_hold`).
        if !is_subagent && !no_record {
            record_turn_mark(db_path, &session_id);
        }
        // Where this Stop stands, resolved once, BEFORE any verdict below can
        // return: the folder, and the project the session is counted in.
        let stop_root: Option<PathBuf> =
            payload.get("cwd").and_then(|v| v.as_str()).map(PathBuf::from).or_else(|| std::env::current_dir().ok());
        // A working directory that belongs to no project falls back to the
        // project this session last worked in (`project::session_project`,
        // the same answer the work clock and the hard guards use) - otherwise
        // a `cd` into a scratch folder silences every debt the session still
        // owes there.
        let stop_project = project::session_project(db_path, &session_id, stop_root.as_deref());
        // EVERY FIRST-PASS STOP IS COUNTED, whoever holds
        // it: a Stop the Response Guard (or any debt below) holds is still a
        // Stop of this session, and the first-Stop gate (Q10) reads this
        // count. It must not be taken only when nothing earlier had returned,
        // so a session whose replies the guard always held was never counted
        // and never reached its second Stop. A subagent's Stop is work of its
        // session, never a Stop that counts or can be held.
        let stop_now = time::now_unix();
        if is_subagent {
            usefulness::record_hook_event(db_path, stop_project.as_deref(), &session_id, true, stop_now, usefulness::HookEventKind::Other);
        } else {
            usefulness::record_main_stop(db_path, stop_project.as_deref(), &session_id, stop_now);
        }
        // FORMAT DRIFT (D14): this session's transcript is in a shape THOR
        // cannot read. Then no report can be checked or counted, so the
        // evaluation is not asked for - it could not be filed - and every
        // turn says so instead, riding with whatever else this Stop says.
        let drift_note: Option<&str> = (!is_subagent && stop_project.is_some() && !no_record)
            .then(|| serve::eval_filing::session_drifted(db_path, serve::claude_dirs::projects_dir().as_deref(), &session_id))
            .filter(|drifted| *drifted)
            .map(|_| serve::eval_filing::DRIFT_LINE);
        // Same shape for the ordinary first pass: only an empty message
        // skips the call into `respond::guard_verdict` now. A subagent
        // payload still computes a real verdict - `warn_text` (and the BLOCK
        // returned just below, from `verdict.block_reason`) can still carry
        // whichever rules `owner_reading_only` did NOT excuse for this
        // payload, the same as the owner's own main session would see for
        // those same rules.
        let warn_text: Option<String> = if msg.trim().is_empty() {
            None
        } else {
            let rulebook_text = respond::rulebook_with_language(
                std::fs::read_to_string(respond::default_rulebook_path(db_path)).ok(),
                serve::plan::reply_language(db_path).as_deref(),
            );
            let (last_prompt, commands) = turn_view_from_payload(&payload);
            let verdict = respond::guard_verdict_in_turn(
                rulebook_text.as_deref(),
                msg,
                &last_prompt,
                reader_is_an_agent,
                citation_lookup,
                &commands,
            );
            record_reply_in_corpus(db_path, &payload, &session_id, msg, &last_prompt, &commands, &verdict, no_record);
            if let Some(reason) = verdict.block_reason {
                // THE GUARD NEVER STARVES THE EVALUATION ASK (
                // NEW-1). The guard's block holds this turn once and the
                // retry cannot hold it again, so an ask that waited for a
                // Stop the guard let through would never come to a session
                // whose replies are always too long or lack a summary. The
                // ask - with the start note of the evaluation it starts -
                // rides with the guard's block instead, the way a resumed
                // machine pass's note does: the guard is never
                // skipped, and neither is the ask.
                let text = match is_subagent {
                    true => reason,
                    false => with_eval_ask(db_path, &session_id, stop_root.as_deref(), stop_project.as_deref(), drift_note, no_record, reason),
                };
                return Some(HookOutput::Decision(serde_json::json!({
                    "decision": "block",
                    "reason": with_resumed(text),
                })));
            }
            verdict.warn_reason
        };
        // The Response Guard had no block: a finished machine pass holds this
        // Stop once, with the start note (and the guard's warning, if any).
        if let Some(note) = resumed_note {
            let reason = match warn_text {
                Some(warning) => format!("{note}\n\n{warning}"),
                None => note,
            };
            return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason })));
        }

        // A MEMORY FILE THAT CANNOT BE WRITTEN (read-only file or folder, full disk)
        // releases every hold below: each of them can only be settled by a write, so
        // holding the turn would never end. One plain line says why; the holds come
        // back by themselves once the file can be written again.
        if !is_subagent && !copy && !no_record && serve::store_dir::cannot_be_written(db_path) {
            let line = serve::person_line::line(serve::person_line::Hold::StoreUnwritable, serve::plan::reply_language(db_path).as_deref());
            let text = match warn_text {
                Some(warning) => format!("{line}\n\n{warning}"),
                None => line.to_string(),
            };
            return Some(HookOutput::Warn { text });
        }

        // Lane C, C2 (SPEC-ENFORCEMENT.md 2.2) - the Response Guard above had
        // no BLOCK to return (a WARN, if any, is only pending in `warn_text`
        // so far, not yet returned), so this is still the one Stop path that
        // may open the store, and only read-only. See `capture_stop_check`'s
        // own doc comment.
        //
        // THE FOURTH DEBT (`setup_debt`) and Lane C's C2 (`capture_stop_check`)
        // share this one `!is_subagent` check: both are about who is on the
        // other end of the conversation, not about the store's own state.
        // Lane C never blocks a subagent's Stop over a "decision" that lives
        // only in its own delegated task prompt
        // (`payload_is_from_a_subagent`'s own doc comment) - the prompt was
        // written by an orchestrating agent, not the owner, so there is no
        // decision of HIS to attribute. `setup_debt` never walks a subagent
        // through AGENTS.md's setup questions - there is no owner in the
        // room to walk through anything (see `setup_debt`'s own doc
        // comment). A per-gate check, not the wider, shared early return
        // this arm once had - the shape that also swallowed the Response
        // Guard's own subagent behaviour (see the rule about a loop guard
        // blinding a whole hook, and `is_subagent`'s own doc comment above).
        // THE EVALUATION ASK RIDES WITH THESE BLOCKS TOO, as it
        // rides with the Response Guard's: setup, the capture check and the
        // crowding question below each hold the turn once, and an ask that
        // waited for a Stop none of them held could wait for good. The block
        // is never skipped; the ask, when this session owes it, follows its
        // reason in the same block, and the Stop was counted once above.
        let hold = |reason: String| {
            let text =
                with_eval_ask(db_path, &session_id, stop_root.as_deref(), stop_project.as_deref(), drift_note, no_record, reason);
            Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": text })))
        };
        // COPY MODE: every debt below is settled by a write to the log (a `remember`,
        // `revise`, `retract` or `mark`), which this machine can only queue. Holding the
        // turn for one would repeat until the next pull, so a copy asks for none.
        let mut order_say: Option<String> = None;
        if !is_subagent && !copy {
            if let Some(reason) = serve::store_dir::open_existing(db_path).ok().and_then(|s| setup_debt(&s)) {
                return hold(reason);
            }

            // THE LAST SETUP STEP: offering to put earlier work in order.
            // Never in a headless session (no person to ask), never before the
            // first-session setup note is retracted.
            if !session_kind(&payload).headless {
                match order_debt(db_path, &payload, &session_id, no_record) {
                    Some(OrderStop::Hold(reason)) => return hold(reason),
                    Some(OrderStop::Say { owner }) => order_say = Some(owner),
                    None => {}
                }
            }

            if let Some(reason) = capture_stop_check(db_path, &session_id) {
                return hold(reason);
            }
        }

        // THE MESS YOU MADE THIS SESSION, before the older debt below it.
        // Asked first because it is the only one whose answer decays: the
        // person who wrote the fact still knows what it was for, and tomorrow
        // nobody does.
        // The project THIS session is working in, from the payload's own cwd
        // (`stop_project`, resolved at the top of this arm, before the
        // Response Guard, because the shared `session_project` below is
        // computed after this early Stop branch returns). It routes the
        // crowding nag to the session whose project the fact belongs to (see
        // crowding_debt). (`teeth_debt` no longer takes
        // the folder: it reads `model::store::settlement`, which
        // judges a rule against its project's REGISTERED working copy, never
        // the folder a Stop ran in.)
        // GATED ON `is_subagent`: a fact landing on an already-full anchor is
        // still true of the STORE no matter who wrote it, but PAYING this
        // debt (fold or re-anchor with `revise`, retract, or the
        // `crowded-on-purpose` tag) is a write through the tool server,
        // which stamps every write it makes - a subagent's included - with
        // the same session identity the owner's own main session would
        // carry (see this function's own watermark note on the shared
        // constant `"mcp"`), so nothing in the store afterward would show
        // that a delegate resolved it rather than him. A false record like
        // that is worse than the gap silence leaves, and the owner will
        // never see this maintenance question either way, so holding a
        // subagent's turn for it spends a whole agent run on nothing he
        // asked for. Agents among themselves are not held by this; it
        // applies only to what is addressed to him.
        if !is_subagent && !copy {
            if let Some(reason) = serve::store_dir::open_existing(db_path)
                .ok()
                .and_then(|s| crowding_debt_within(&s, db_path, &session_id, stop_project.as_deref(), &budget))
            {
                return hold(reason);
            }
        }

        // SCRIPT FILES LEFT OUTSIDE ANY GIT REPOSITORY (`serve::leftover_scripts`),
        // only when the owner named a tools folder: once per file per session,
        // for a file still there and untouched for 30 minutes. Like the debts
        // above it is about this session's own doing, so it is never asked of
        // a subagent; a copy takes no state write, so it could not remember
        // having asked and asks nothing.
        if !is_subagent && !copy && budget.allow(db_path, "leftover scripts", true) {
            if let Some(reason) = serve::leftover_scripts::hold_reason(db_path, &session_id, time::now_unix()) {
                return hold(reason);
            }
        }

        // A CONVERSATION IN A FOLDER OF NO PROJECT (the app's temporary place), at its
        // first turn end (a plain question too) and never moved: held ONCE per session, so the person is asked
        // to move it to a project folder (`serve::other_project`). Never for a
        // subagent, a copy or a session that records nothing, and the transcript is
        // read only when the folder belongs to no project.
        if !is_subagent && !copy && !no_record {
            if let Some(reason) = no_project_stop_hold(db_path, &payload, &session_id, stop_root.as_deref(), stop_project.as_deref()) {
                return hold(reason);
            }
        }

        // A RULE BROKEN THIS TURN BY A ROUTE NO TOOL GUARD SAW (a script that
        // edited a guarded file): `serve::turn_violation`. Held like the debts
        // above, so the evaluation ask rides with it. The ids it covers are kept
        // away from the stale-rule guard below: a check that held and now fails
        // is a violation, never staleness.
        let mut turn_say: Option<String> = None;
        let mut turn_covered: std::collections::HashSet<String> = std::collections::HashSet::new();
        if !is_subagent && !copy && !no_record {
            let found = turn_violation_stop_check(db_path, &session_id, actor, stop_root.as_deref(), stop_project.as_deref());
            if let Some(reason) = found.hold {
                return hold(reason);
            }
            turn_say = found.say;
            turn_covered = found.covered;
        }

        // THE EVALUATION DEBT (moved ahead of the judgement debt
        // below; its own trigger rewritten SEVEN TIMES, three of them on
        // Three - see `usefulness`'s own
        // "evaluation debt" section for the full story). Everything below
        // this asks about ONE item at a time - the busiest owed one,
        // batched, still one item's own verdict per `mark` call. This asks a
        // different question: does NO evaluation report for this project
        // still COVER it (a report covers the next `usefulness::
        // EVAL_REPORT_COVERS_HOURS` hours from the Stop that first saw it -
        // `usefulness::eval_report_covers`), and has THIS session already
        // accrued enough work here (`usefulness::EVAL_FIRST_WORK_MINUTES`,
        // or `usefulness::EVAL_REPEAT_WORK_MINUTES` once a covering report
        // already exists - `usefulness::eval_debt_owed`) for the honest
        // answer to be the WHOLE end-of-session routine (`ops::install::
        // seed_eval_command`'s file, `/thor-eval`) rather than one more
        // item. `stop_project` (resolved above, shared with `crowding_debt`/
        // `judgement_debt` below) is reused for the identical reason: this
        // checkout's own project, never a backlog that belongs to a
        // different one.
        //
        // THE ACCRUAL ITSELF (`usefulness::record_hook_event`, fifth
        // rewrite) RUNS UNCONDITIONALLY FOR EVERY STOP OF A
        // CHECKOUT THAT RESOLVES TO A PROJECT, subagent included - a
        // subagent's own Stop still counts as work of ITS session (see that
        // function's own doc comment), it simply can never be the Stop that
        // BLOCKS, exactly like every other debt here. This is the store-free
        // half: it reads and writes only the small sidecar beside the store,
        // never the store itself, so it costs nothing close to what
        // `update_eval_debt_state` below does.
        //
        // ASKED BEFORE `judgement_debt` BELOW, ON PURPOSE,
        // an evaluation settles the judgement debt anyway - it is the same
        // backlog, judged in bulk instead of one item at a time - so asking
        // for one more single item first would waste the very turn that was
        // about to settle the whole backlog.
        //
        // THE SIDECAR'S REPORT-DETECTION HALF (`usefulness::update_eval_
        // debt_state`, which DOES open the store) RUNS UNCONDITIONALLY HERE
        // TOO, before the gate below, FOR EVERY CHECKOUT THAT RESOLVES TO A
        // PROJECT - but only for a MAIN session (`!is_subagent`, unlike the
        // accrual above): it is how this project's own facts (how long ago
        // THOR started tracking it, and whether an evaluation report has
        // been seen for it) stay true on every main-session Stop inside that
        // project, regardless of whether this particular turn ends up
        // blocked - a turn that is never blocked must still leave the
        // record exactly as accurate as one that was. Run BEFORE the
        // accrual's own call so a report this very Stop first notices can
        // reset THIS session's own accrual immediately, in the same turn,
        // rather than waiting for a later event to notice the sidecar
        // changed underneath it. NEVER RUN AT ALL WHEN `stop_project` IS
        // `None` - see the `stop_project.is_some()` paragraph below for why.
        //
        // NO LONGER GATED ONCE PER SESSION (fourth
        // rewrite - decision by the owner: he does not want to ever have to
        // run an evaluation himself, and a debt that could be waited out
        // once per session was not enough). `evaluation_debt` below now
        // decides the whole thing on its own, reading the accrual `record_
        // hook_event` just computed rather than measuring anything itself.
        // The debt now BLOCKS THE FIRST STOP OF EVERY TURN for as long as it
        // holds - the "once per turn, not once per session" loop safety this
        // needs is the SAME `stop_hook_active` handling already at the very
        // top of this `Stop` arm (the `already_fired` branch above), not a
        // second copy of it: a retried Stop within the SAME turn never
        // reaches this far down at all. `usefulness::record_eval_debt_asked`
        // below, on the other hand, DOES run again on every fresh turn the
        // debt fires for - it is not a once-only marker, it is a running
        // count of how many times this project has now been asked since its
        // last report.
        //
        // THE BLOCKING CHECK ITSELF STAYS GATED ON `is_subagent`,
        // independently, at its own call site, same as every debt here: a
        // subagent cannot itself type `/thor-eval` - there is no owner in
        // the room for that any more than there is for `setup_debt`'s own
        // conversation - so holding its turn over a routine only the owner
        // can run would spend a whole agent run asking for something it
        // cannot do. The report-detection sidecar update is skipped for a
        // subagent too - see `update_eval_debt_state`'s own doc comment on
        // why "every main-session Stop" excludes it - though the accrual
        // above is NOT: see that paragraph above for why the two differ.
        //
        // ALSO GATED ON `stop_project.is_some()`, at this same call site,
        // silencing this debt for good needs a live Report
        // tagged `evaluation-report`, and `model::gate`'s ground 21
        // (`NO_SCOPE_PROBLEM`) refuses to declare a Report - or any other
        // archive-kind item - with no project at all (see that constant's
        // own doc comment for the refusal text). A checkout that resolves to
        // no project could otherwise be asked forever, with no honest way to
        // ever silence it - exactly the trap this half of the gate exists to
        // close. Both the accrual and the report-detection update are
        // skipped for the identical reason, not only the ask itself: growing
        // either half of the sidecar under the empty-project key
        // (`usefulness::project_key`) for a checkout that can never file the
        // report that would read it back would only grow state nothing can
        // ever act on. A "" entry already sitting in a sidecar written
        // before this gate existed is left exactly as it is - inert from
        // here on, never read for a no-project checkout any more, and never
        // deleted either. `evaluation_debt` below carries the identical
        // guard a second time, on purpose (see its own doc comment), so the
        // rule still holds even if a future caller reaches it some other
        // way.
        // The clock is the PROJECT's, and
        // the ask follows the work - every project this session worked in
        // since that project's newest valid evaluation, the folder's own
        // first - but lands only on a session with ten minutes of its own
        // work there, never at its first Stop there, and not while another
        // session runs that project's evaluation (while that session was
        // active within the last 30 minutes, `EVALUATION_IDLE_MINUTES`). See
        // `eval_stop_ask` and `usefulness::stop_decision`. A subagent's Stop
        // still counts as work of its session, never as a Stop that can be
        // held. What the paragraphs above say about `stop_project.is_some()`
        // now holds per project: the facts are refreshed, and the ask made,
        // for every project this session worked in - from a folder of no
        // project too - while the no-project key itself is still never
        // written.
        // The Stop itself was counted above, before the Response Guard
        let mut elsewhere_note: Option<String> = None;
        if !is_subagent && budget.allow(db_path, "evaluation ask", true) {
            match stop_eval_decision(db_path, &session_id, stop_root.as_deref(), stop_project.as_deref(), drift_note.is_none(), no_record) {
                EvalStop::Ask(reason) => {
                    return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason })));
                }
                EvalStop::Elsewhere(line) => elsewhere_note = Some(line),
                EvalStop::Quiet => {}
            }
        }
        serve::trace::point("after the evaluation ask");
        // What rides with whatever this Stop still says: the drift line and
        // the running-evaluation line.
        let mut riders: Vec<String> =
            drift_note.map(str::to_string).into_iter().chain(elsewhere_note).chain(turn_say).collect();

        // NO JUDGEMENT ASK AND NO RULE-UPKEEP ASK HERE. The owner's
        // "1x per sessie is meer dan voldoende" and
        // "liever 1 blok dan random continu lopen zeuren - daar dient de eval
        // voor". What does not hold a turn here - the items that fired
        // repeatedly since they were last judged, and the rules the trial has
        // not decided - is asked inside the project's evaluation only: its
        // frozen judgement list, its batch and its A4 list (`serve::
        // eval_session`), at most once per 16 hours per project. A Stop still
        // holds for what is about the session's OWN doing (setup, a decision
        // to capture, a fact it stored on a full place, a Response Guard
        // block) and for the evaluation ask itself.

        // The stale-rule guard (`serve::stale_guard`) - AFTER both the
        // Response Guard above and Lane C's capture guard just above, on
        // purpose: it never overrides either, only fills the silence when
        // neither had anything to say. See `stale_guard_stop_check`'s own
        // doc comment for the full doctrine.
        //
        // GATED ON `is_subagent`: settling one outstanding entry here
        // (`stale_guard::item_settled`) is itself a `revise` or a `retract`,
        // the same tool-server write `crowding_debt` above already makes
        // under a session identity a subagent shares with the owner's own -
        // the same false-record risk, on top of the same wasted agent run
        // for a maintenance question the owner will never see. A pending
        // WARN still loses to a maintenance BLOCK whenever this DOES run -
        // only once NEITHER has anything to say does the WARN, if any,
        // finally reach the owner, on the very last line below.
        if !is_subagent && !copy {
            if let Some(output) = stale_guard_stop_check(db_path, &session_id, actor, &turn_covered) {
                return Some(output);
            }
        }
        serve::trace::point("after the stale-rule guard");
        // Held for no debt in this Stop: every lease this session holds goes
        // back, so the next session asked holds.
        if !is_subagent && !no_record {
            serve::holder::release(db_path, &session_id);
        }
        // The plain line of a conversation that does not own the tidy step: said once
        // per (this conversation, its owner), and marked as said only here, where it
        // really goes out (a Stop that held or returned earlier never used it up).
        if let Some(owner) = order_say {
            let line = serve::order_earlier::not_yours_line();
            if no_record {
                riders.push(line);
            } else if let Some(line) = said_once_keyed(db_path, &session_id, &format!("order-owner:{owner}"), line) {
                riders.push(line);
            }
        }
        let warn_text = match (warn_text, riders.is_empty()) {
            (Some(text), false) => Some(format!("{}\n\n{text}", riders.join("\n\n"))),
            (None, false) => Some(riders.join("\n\n")),
            (text, true) => text,
        };
        return warn_text.map(|text| HookOutput::Warn { text });
    }

    // The session's own working directory, and the two project answers
    // resolved from it - all resolved ONCE for every surface below. Claude
    // Code puts the session's working directory in "cwd" on every hook
    // payload; a payload without one falls back to this process' own
    // directory rather than assuming. `session_cwd` is kept (not just
    // consumed into a project key) because the hard guards
    // (`pre_tool_guard_block` below) also need a real filesystem root to
    // prove a check's own currency against - the top of its checkout
    // (`project::guard_root`), not the folder itself. An unresolvable
    // project means the global layer only (project::applies_to says why that
    // is the safe direction); an unresolvable cwd means that guard can never
    // prove currency for anything, so it never blocks either (see
    // `absent_guard::find_violation`'s own `root: Option<&Path>`).
    //
    // TWO PROJECT ANSWERS, on purpose. `folder_project` is the folder's own
    // answer: what a session is SHOWN (session start, the prompt and
    // pre-tool serving) stays scoped to where it stands. `session_project`
    // (`project::session_project`) falls back to the project this session
    // last worked in when the folder belongs to none - the answer the work
    // clock, the evaluation and the hard guards use, so a `cd` into a scratch
    // folder never switches a project's guards off (D4): its text guards
    // through this answer, its path guards through `project::guard_root`.
    let session_cwd = payload
        .get("cwd")
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok());
    let folder_project = session_cwd.as_deref().and_then(project::resolve_project);

    // THE EVALUATION DEBT'S OWN ACCRUAL (`usefulness::record_hook_event`,
    // fifth rewrite - see `usefulness`'s own "evaluation debt"
    // section): every hook event of a session inside a project counts
    // toward how long it has worked there, not only `Stop` (which also
    // calls this same function, in its own arm above) - `SessionStart`,
    // `UserPromptSubmit` and `PreToolUse` (this match's own three arms
    // below) all reach here first. Unconditioned by `is_subagent`, on
    // purpose: a subagent's own events still count as work of ITS session
    // (see that function's own doc comment) even though only a main
    // session's `Stop` can ever be blocked for it. Deliberately store-free -
    // it reads and writes only the small sidecar beside `db_path`, never
    // `EventStore::new` below - which is what keeps this affordable on
    // EVERY `PreToolUse` call rather than only at `Stop`.
    //
    // THE RISK CLASSIFICATION (sixth rewrite - see `usefulness`'s
    // own "the repeat's own risk" doc comment) is decided here, straight off
    // the raw payload, before the match below ever parses `tool_name`/
    // `file_path` for its own purposes: `usefulness::classify_hook_event`
    // needs nothing but these borrowed fields, all already sitting in
    // `payload` regardless of which of the three event shapes this actually
    // is - a field that means nothing for a given shape (`tool_name` on a
    // `SessionStart`, `source` on a `PreToolUse`) simply reads back empty/
    // `None` and classifies as `Other`, exactly as it should. `command` is
    // read the same generic way the informational surface below already
    // does (`absent_guard::proposed_command` - "nothing here hard-codes
    // that name"), so a `Bash` or `PowerShell` call alike is recognised.
    // The same fallback the Stop arm uses: work done after a `cd` into a
    // folder that belongs to no project still counts toward the project this
    // session was working in. The evaluation and the hard guards below use
    // this same answer; only serving keeps the folder's own.
    serve::trace::point("before the session's project");
    let session_project = project::session_project(db_path, &session_id, session_cwd.as_deref());
    // This session's accrued work in its project, as of this very event: what
    // a skill call opening the evaluation routine is judged by (whether the
    // evaluation is due now, `skill_call_answer`).
    let hook_work = if session_project.is_some() {
        let hook_tool_input = payload.get("tool_input");
        let hook_tool_name = payload.get("tool_name").and_then(|v| v.as_str()).unwrap_or("");
        let hook_file_path = hook_tool_input.and_then(|t| t.get("file_path")).and_then(|v| v.as_str());
        let hook_command = absent_guard::proposed_command(hook_tool_input);
        let hook_source = payload.get("source").and_then(|v| v.as_str());
        let event_kind = usefulness::classify_hook_event(&event_name, hook_tool_name, hook_file_path, hook_command, hook_source);
        usefulness::record_hook_event(db_path, session_project.as_deref(), &session_id, false, time::now_unix(), event_kind)
    } else {
        None
    };

    serve::trace::point("after the work record");
    // LEFTOVER SCRIPTS (`serve::leftover_scripts`): a script file this call is
    // about to write outside any git repository is noted, when the owner named
    // a tools folder, so the turn end can ask what to keep. Every other call
    // costs a tool-name comparison and an extension check, no disk read.
    if event_name == "PreToolUse" {
        serve::leftover_scripts::record_write(
            db_path,
            &session_id,
            payload.get("agent_id").and_then(|v| v.as_str()),
            payload.get("tool_name").and_then(|v| v.as_str()).unwrap_or(""),
            payload.get("tool_input"),
            session_cwd.as_deref(),
            time::now_unix(),
        );
    }

    serve::trace::point("before the store is opened");
    let mut store = serve::store_dir::open_for_hook(db_path)?;

    serve::trace::point("store open");
    match event_name.as_str() {
        "SessionStart" => {
            // The plan follows Claude Code's own file when it was only ever
            // detected (an upgrade or a downgrade); a plan the user confirmed
            // or told is left alone. Best effort, never a reason to lose a start.
            if let Some(file) = serve::plan::default_claude_json() {
                serve::plan::refresh_detected(db_path, &file);
            }
            // Surface 1. Claude Code's own SessionStart payload carries the
            // session's working directory under "cwd"; resolve "the current
            // project" from it through the one place that does this
            // (project::resolve_project - a marker file wins, else the git
            // root's basename, else global-only). A payload with no "cwd" at
            // all (never observed from Claude Code itself, but this channel
            // must degrade rather than assume) falls back to this process'
            // own working directory.
            //
            // No subagent gate on the standing-rules block below: confirmed
            // Against Claude Code's own hooks documentation that
            // `SessionStart` fires ONLY in the main session and never inside
            // a subagent at all, so a subagent check on that block can never
            // execute - it was removed as dead code that looked like
            // protection (see `INJECTION-FRAMING.md`'s own addendum and
            // `payload_is_from_a_subagent`'s doc comment, which now gates the
            // three surfaces that actually DO fire inside a subagent). The
            // compact reminder below still checks it anyway, defensively -
            // see `session_start::compact_reminder`'s own doc comment for
            // why that is not the same dead code again.
            // Where the log stands right now, so the crowding debt at Stop can
            // tell what THIS session wrote from what was already there. It
            // cannot use the session id for that: every write through the tool
            // server is stamped with a constant, never the caller's own
            // session - see `crowding_debt`.
            record_session_watermark(db_path, &session_id);
            // A new start (also a resume or a compaction, which lose what the
            // agent was shown): what it has been shown so far no longer counts.
            if remember_shown {
                serve::repeat::reset(db_path, &serve::repeat::key_for(&session_id, None));
            }
            // THE OWNER'S GO, once: a rule whose requires check is
            // answered by an approval marker ("go-<name>") is marked so that
            // only the owner's own message answers it from now on. A write by
            // THOR itself, idempotent, never again once a rule carried the tag.
            if !no_record && !payload_is_from_a_subagent(&payload) {
                model::store::migrate_owner_approval(&mut store, &session_id);
            }

            let candidates = serve::live::always_candidates(&store);
            let decay = DecayContext::load(&store);
            // A headless session (`claude -p`) is not served what is written for
            // the owner's interactive chat (`session_start::INTERACTIVE_ONLY_TAG`).
            let kind = session_kind(&payload);
            let (items, left_out) = session_start::split_for_session_start(
                serve::decay::retain_live(session_start::select(&candidates, folder_project.as_deref()), &decay),
                kind.headless,
            );
            if !no_record {
                serve::volume::record_entrypoint(db_path, &session_id, &kind.entrypoint, kind.from, kind.headless, &left_out);
            }
            // THE BLOCK STAYS UNDER WHAT CLAUDE CODE SHOWS WHOLE. A
            // hook output over 10,000 characters is kept in a file and the
            // agent sees only its first 2 KB; THOR must not count every rule of
            // such a block as shown. So the standing rules take their room first
            // (`STANDING_BLOCK_LIMIT_BYTES`, which keeps a reserve for the two lines
            // that must always be shown), the extras (compaction reminder,
            // registration notice, open points) get what is left, and only the
            // rules that really are in the block are recorded as shown.
            //
            // The compaction reminder has its own gate, at its own call site,
            // deliberately never chained onto the rules' early return: a
            // session with no live Always item must still get it when it just
            // went through a compaction (see `session_start::compact_
            // reminder`'s own doc comment).
            let source = payload.get("source").and_then(|v| v.as_str());
            // THE FULL-PLACE POINTS AN OLDER BUILD LEFT: judged
            // again under the current rule before they are counted - see
            // `eval_session::refresh_old_anchor_full_points`.
            if !no_record && !payload_is_from_a_subagent(&payload) {
                if let Some(project) = folder_project.as_deref() {
                    serve::eval_session::refresh_old_anchor_full_points(&mut store, project);
                }
            }
            // Every line besides the standing rules (compaction reminder, registration
            // notice, open points, copy line, missing program, work folders, copy down):
            // built by `session_start::start_extras`, which doctor calls too.
            let mut extras = session_start::start_extras(
                &store,
                db_path,
                folder_project.as_deref(),
                &session_start::ExtrasFor {
                    source,
                    headless: kind.headless,
                    attended: kind_is_attended(&kind),
                    subagent: payload_is_from_a_subagent(&payload),
                    record: !no_record,
                    copy,
                    refresh_copy: true,
                },
            );
            // A git folder THOR has no memory for yet says so, with the one command that fixes it.
            if !kind.headless && !payload_is_from_a_subagent(&payload) && !copy {
                if let Some(cwd) = session_cwd.as_deref() {
                    let install = serve::changelog_flow::install_command();
                    extras.extend(session_start::unregistered_repo_line(&store, cwd, folder_project.as_deref(), &install, db_path));
                }
            }
            // A session in a folder that belongs to no project is told to propose
            // a folder for this work and to move there (`other_project`). Not for a
            // headless session, a subagent or a read-only copy.
            // The line is never cut (its room is reserved before the standing rules
            // are fitted), and it names the project folders THOR knows. Delivered
            // here, so the first prompt of this session does not repeat it.
            let mut rules_limit = model::item::STANDING_BLOCK_LIMIT_BYTES;
            if folder_project.is_none() && !kind.headless && !payload_is_from_a_subagent(&payload) && !copy {
                // Only here the line's room is taken from the rules: a project keeps its whole budget.
                rules_limit = model::item::NO_PROJECT_STANDING_LIMIT_BYTES;
                let known = serve::other_project::known_folders(&store, serve::other_project::KNOWN_FOLDERS_MAX);
                extras.push(serve::other_project::no_project_line_with(&known));
                if !no_record {
                    let _ = said_once_keyed(db_path, &session_id, NO_PROJECT_LINE_KEY, String::new());
                }
            }
            // What this project's own sessions used lately ranks first.
            let recent = session_start::recent_in_project(db_path, folder_project.as_deref(), time::now_unix());
            let rules = session_start::render_within_ranked(
                &items,
                rules_limit,
                &recent,
            );
            let (rules_text, shown_ids, hidden) = match rules {
                Some(r) => (Some(r.text), r.shown, r.hidden),
                None => (None, Vec::new(), 0),
            };
            // The rules took their room first; the extras get what is left.
            let extras = session_start::fit_extras(rules_text.as_ref().map_or(0, |t| t.len()), extras);
            let block = rules_text.into_iter().chain(extras).collect::<Vec<String>>().join("\n\n");
            if block.is_empty() {
                return None;
            }

            // "session start" - the one trigger this surface can ever have:
            // every item here is the pinned `Always` block, never a reaction
            // to a particular file or command. See `ItemServed::trigger`'s
            // own doc comment for the other two shapes. Only what is in the
            // block counts as served.
            if !no_record {
                if !shown_ids.is_empty() {
                    deliver::record_delivery_with_trigger(
                        &mut store,
                        &session_id,
                        &session_id,
                        actor,
                        &time::now_iso8601(),
                        &shown_ids,
                        Some("session start"),
                    );
                }
                let shown: Vec<&str> = shown_ids.iter().map(String::as_str).collect();
                serve::volume::record_start(db_path, &session_id, &shown, hidden, block.len(), &left_out);
            } else if copy {
                deliver::copy_telemetry_served(db_path, &session_id, actor, &shown_ids, Some("session start"));
            }
            // No `verdicts` here - see `HookOutput::Context`'s own doc
            // comment: the classifier answers "is this a prohibition for the
            // thing about to happen", and session start proposes nothing at
            // all (it is the pinned `Always` block, not a reaction to a real
            // command or write) - empty is the honest answer, never a guess
            // dressed up as advice for every item shown.
            match decay_notice(&store, db_path, session_cwd.as_deref()) {
                Some(notice) => Some(HookOutput::ContextWithNotice { event_name, block, notice, verdicts: Vec::new() }),
                None => Some(HookOutput::Context { event_name, block, verdicts: Vec::new() }),
            }
        }
        "UserPromptSubmit" => {
            // Surface 3. Claude Code's UserPromptSubmit payload carries the
            // raw text under a top-level "prompt" field (never under
            // tool_input, which is a PreToolUse-only shape).
            let prompt_text = payload.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
            // A TURN STARTS: the snapshot of the previous turn is retired; the next shell
            // command of this turn takes a fresh one (`serve::turn_violation`).
            if !no_record && !payload_is_from_a_subagent(&payload) {
                serve::turn_violation::turn_started(db_path, &session_id);
                // THOR'S OWN RECORD OF WHAT THE OWNER TYPED (`serve::prompt_record`): every check that
                // accepts his words quotes this record, not the saved conversation an assistant could
                // append to. Keyed by the payload's own session id, the one the checks read.
                // Only a session a person reads: a headless run (`claude -p`, the SDKs) has no owner
                // typing, whatever its prompt says.
                if kind_is_attended(&session_kind(&payload)) {
                    let own_session = payload.get("session_id").and_then(|v| v.as_str()).unwrap_or_default();
                    serve::prompt_record::record(db_path, own_session, prompt_text, time::now_unix());
                }
            }
            if prompt_text.trim().is_empty() {
                return None;
            }

            // Lane C, C1 (SPEC-ENFORCEMENT.md 2.1): flag a durable decision
            // for capture at Stop, independent of whether anything below
            // resolves for injection - a decision can be stated even when no
            // existing item matches this prompt's own keywords. See
            // `capture_flag`'s own doc comment; every failure here is silent.
            // NEVER for a subagent (`payload_is_from_a_subagent`'s own doc
            // comment) - a subagent's own task prompt is not the owner
            // stating anything - and never for a prompt that is another
            // session's message, a hand-back or a task notification
            // No decision of HIS is
            // stated there either.
            if !payload_is_from_a_subagent(&payload) && serve::prompt::is_owners_own_text(prompt_text) {
                capture_flag(&store, db_path, &session_id, prompt_text);
            }

            // The owner typed the evaluation command (`/t-eval` or
            // `/thor-eval`): the evaluation starts here, due or not, and the
            // session is told the three lists its report is held to
            // (`serve::eval_session`). Only the command itself counts - a
            // task that merely says to end with it has not started one - and
            // never in a prompt a subagent receives: no owner typed that.
            let typed = !payload_is_from_a_subagent(&payload)
                && serve::eval_session::prompt_starts_evaluation(prompt_text, &serve::eval_session::command_names(db_path));
            let eval_note = if typed && !no_record && !diagnose_run() {
                session_project.as_deref().and_then(|p| {
                    // No evaluation starts in a session whose tool server is
                    // older than the installed one: its report could not count.
                    if let Some(line) = stale_tool_server_line(&session_id, db_path) {
                        return Some(not_started_in_a_stale_session(&line));
                    }
                    match serve::eval_session::try_start(db_path, &mut store, &session_id, p, "command") {
                        Ok(started) => Some(match started.fresh {
                            true => serve::thor_changes::with_start_note_part(serve::eval_session::start_note(&started.start), &store, db_path, p),
                            false => serve::eval_session::continue_note(&started.start, true),
                        }),
                        // One project runs one evaluation at a time.
                        Err(serve::eval_session::StartRefused::RunningElsewhere { start, idle_minutes }) => {
                            Some(serve::eval_session::running_elsewhere_note(&start, idle_minutes))
                        }
                        Err(serve::eval_session::StartRefused::Store | serve::eval_session::StartRefused::SaidPending) => None,
                    }
                })
            } else {
                None
            };

            // WHOSE WORDS THESE ARE. A prompt that is a message from
            // another session, a subagent's hand-back, a task notification or
            // a local-command echo is not something the owner typed: its words
            // draw no facts here
            // through its own command and file anchors). Only the owner's own
            // typing also draws facts.
            let reader = serve::repeat::key_for(&session_id, payload.get("agent_id").and_then(|v| v.as_str()));
            if !serve::prompt::is_owners_own_text(prompt_text) {
                return eval_note.map(|block| HookOutput::Context { event_name, block, verdicts: Vec::new() });
            }

            // A conversation in a folder of no project whose start never told the
            // assistant (a resumed one, or one whose start block is long gone) is
            // told at its first prompt, once.
            serve::trace::point("prompt: before the no-project line");
            let eval_note = match (eval_note, no_project_prompt_line(&store, db_path, &payload, &session_id, folder_project.as_deref(), no_record || copy)) {
                (Some(note), Some(line)) => Some(format!("{note}\n\n{line}")),
                (None, Some(line)) => Some(line),
                (note, None) => note,
            };
            // The prompt names ANOTHER project that has its own folder: the
            // assistant is told to propose a session there (`other_project`).
            // Said once per session and project, not with every message that names
            // the other project. A run that records nothing says it without remembering.
            serve::trace::point("prompt: before the other-project line");
            let other_note = serve::other_project::named_in_prompt(&store, prompt_text, session_project.as_deref()).and_then(|other| {
                let line = serve::other_project::prompt_note(&other);
                match no_record {
                    true => Some(line),
                    false => said_once_keyed(db_path, &session_id, &serve::other_project::once_key(&other), line),
                }
            });
            let eval_note = match (eval_note, other_note) {
                (Some(note), Some(other)) => Some(format!("{note}\n\n{other}")),
                (None, Some(other)) => Some(other),
                (note, None) => note,
            };
            // The prompt names a subject that has notes but no folder: the assistant is told
            // to offer one, once per session per name (`other_project::folderless_line`).
            serve::trace::point("prompt: before the folderless line");
            let folderless = if no_record || session_kind(&payload).headless || payload_is_from_a_subagent(&payload) {
                None
            } else {
                serve::other_project::folderless_named_in_prompt(&store, prompt_text, session_project.as_deref()).and_then(|f| {
                    let key = format!("folderless:{}", model::checkout::project_match_key(&f.project));
                    said_once_keyed(db_path, &session_id, &key, serve::other_project::folderless_line(&f.project, f.notes))
                })
            };
            let eval_note = match (eval_note, folderless) {
                (Some(note), Some(line)) => Some(format!("{note}\n\n{line}")),
                (None, Some(line)) => Some(line),
                (note, None) => note,
            };
            // THE OVERFLOW PINS: pinned notes the full session start
            // block could not take, written on the owner's own go. Delivered whole here, at the
            // first prompt of each context, within the same size limit as a session start.
            let eval_note = {
                serve::trace::point("prompt: before the overflow pins");
                let overflow = serve::live::always_candidates(&store);
                let decay = DecayContext::load(&store);
                let (items, _) = session_start::split_for_session_start(
                    serve::decay::retain_live(session_start::select_overflow(&overflow, folder_project.as_deref()), &decay),
                    session_kind(&payload).headless,
                );
                let fresh = serve::repeat::unseen(db_path, &reader, &items);
                let rendered = session_start::render_within(&fresh, model::item::HOOK_OUTPUT_LIMIT_BYTES);
                match rendered {
                    Some(r) if !r.shown.is_empty() => {
                        if remember_shown {
                            serve::repeat::mark_seen(db_path, &reader, &r.shown);
                        }
                        if !no_record {
                            deliver::record_delivery_with_trigger(
                                &mut store,
                                &session_id,
                                &session_id,
                                actor,
                                &time::now_iso8601(),
                                &r.shown,
                                Some("first prompt"),
                            );
                        }
                        match eval_note {
                            Some(note) => Some(format!("{note}\n\n{}", r.text)),
                            None => Some(r.text),
                        }
                    }
                    _ => eval_note,
                }
            };
            serve::trace::point("prompt: before every note is read");
            let candidates = serve::live::live_items(&store);
            let mut input = prompt::resolve(prompt_text, &candidates);
            input.project = folder_project.clone();
            // A subject's own notes (bound to its project, not pinned) come up at the prompts
            // that share a word with them (`other_project::narrow_to_prompt`).
            serve::trace::point("prompt: the prompt was matched");
            let in_topic_folder = session_cwd.as_deref().is_some_and(serve::other_project::is_topic_folder);
            let candidates = match folder_project.as_deref() {
                Some(project) if in_topic_folder => serve::other_project::narrow_to_prompt(candidates, project, prompt_text, &mut input),
                _ => candidates,
            };
            if input.is_empty() {
                return eval_note.map(|block| HookOutput::Context { event_name, block, verdicts: Vec::new() });
            }
            let decay = DecayContext::load(&store);
            let all = session_start::for_session_kind(
                serve::decay::retain_live_at(serve::rank::select(&candidates, &input), &decay, &input),
                session_kind(&payload).headless,
            );
            let arranged = serve::repeat::arrange(db_path, &reader, &all, remember_shown);
            if !no_record {
                serve::volume::record_showing(db_path, &session_id, &arranged.displayed_ids(), arranged.suppressed);
            }
            let selection = arranged.selection;
            let rendered = render::render_text(&selection, &input);
            let block = match (rendered, eval_note) {
                (Some(rendered), Some(note)) => format!("{note}\n\n{rendered}"),
                (Some(rendered), None) => rendered,
                (None, Some(note)) => return Some(HookOutput::Context { event_name, block: note, verdicts: Vec::new() }),
                (None, None) => return None,
            };
            // The place a prompt fired an item is "(prompt)" and the anchor or
            // moment word that matched - never the owner's own words: the log
            // is append-only and keeps no prompt text.
            if !no_record {
                for ranked in &selection.shown {
                    let place = prompt_place(&ranked.item.bindings, &input);
                    deliver::record_delivery_with_trigger(
                        &mut store,
                        &session_id,
                        &session_id,
                        actor,
                        &time::now_iso8601(),
                        std::slice::from_ref(&ranked.id),
                        Some(&place),
                    );
                }
            } else if copy {
                for ranked in &selection.shown {
                    let place = prompt_place(&ranked.item.bindings, &input);
                    deliver::copy_telemetry_served(db_path, &session_id, actor, std::slice::from_ref(&ranked.id), Some(&place));
                }
            }
            // No `verdicts` here either, for the identical reason session
            // start carries none: a raw prompt is neither a proposed command
            // nor proposed content (`prompt::resolve` never calls
            // `add_command`/`add_file`), so there is nothing for the
            // classifier to catch anything IN.
            Some(HookOutput::Context { event_name, block, verdicts: Vec::new() })
        }
        _ => {
            // Surface 2 (PreToolUse, and the safe default for any event name
            // this hook does not otherwise recognise).
            let tool_input = payload.get("tool_input");
            let file_path = tool_input.and_then(|t| t.get("file_path")).and_then(|v| v.as_str());
            let tool_name = payload.get("tool_name").and_then(|v| v.as_str()).unwrap_or("");
            // THE FIRST CALL OF A TURN THAT IS NOT READ-ONLY takes the snapshot of the
            // forbidden-text checks (`serve::turn_violation`), before it runs: forbidden
            // text can come in through a shell, an MCP file tool, a notebook edit. A
            // turn made of reads only never takes one.
            if !no_record && serve::turn_violation::takes_snapshot(tool_name) {
                turn_violation_snapshot(&store, db_path, &session_id, session_cwd.as_deref(), folder_project.as_deref(), session_project.as_deref());
            }

            // OPENING THE EVALUATION ROUTINE AS A SKILL (`serve::eval_session`),
            // before any guard can return. It starts an evaluation ONLY while
            // the evaluation is due - the Stop hook would ask for it now -
            // and never a second one: an evaluation already open in this
            // session is named again with its start note. Otherwise nothing
            // starts and the call gets one plain answer: which evaluation is
            // already open elsewhere, or that none is due.
            let eval_note = match session_project.as_deref() {
                Some(project)
                    if serve::eval_session::call_starts_evaluation(tool_name, tool_input, &serve::eval_session::command_names(db_path)) =>
                {
                    Some(skill_call_answer(&mut store, db_path, &session_id, project, hook_work.as_ref(), &payload, no_record))
                }
                _ => None,
            };

            // Lane C, C3 (SPEC-ENFORCEMENT.md 2.3): the wrong-sink check,
            // BEFORE anything else in this arm. Deliberately narrow - see
            // `capture_sink_check` / `capture::sink_verdict`'s own doc
            // comments. NEVER for a subagent (`payload_is_from_a_subagent`'s
            // own doc comment). A `Block` (an ACTUAL judge verdict, still
            // unpaid) stops the tool call outright; a `Warn` (C1's own
            // cheap, provisional rulebook match - possibly all that exists
            // yet, before this turn's Stop has run) never blocks, only rides
            // along as visible context below.
            let sink_verdict = if payload_is_from_a_subagent(&payload) {
                capture::SinkVerdict::Allow
            } else {
                capture_sink_check(&store, db_path, &session_id, file_path)
            };
            if let capture::SinkVerdict::Block(reason) = sink_verdict {
                return Some(HookOutput::Decision(serde_json::json!({
                    "decision": "block",
                    "reason": reason,
                })));
            }
            let sink_warning = match sink_verdict {
                capture::SinkVerdict::Warn(reason) => Some(reason),
                _ => None,
            };

            // THE UNPIN GATE (`serve::unpin_gate`). First: no Edit, Write or shell call may name
            // the record file the gate keeps beside the memory. Then the WITNESS: a call that
            // takes a pinned note down (unpin, revise, retract) whose reason quotes a whole
            // message the owner typed about that note is checked against this session's
            // transcript here, because only the hook can see it; the tool server accepts such a
            // quote only when this left its record. The hook never blocks a take-down itself.
            if let Some(reason) = serve::unpin_gate::protected_file_refusal(tool_name, tool_input, Some(db_path), payload.get("cwd").and_then(|c| c.as_str())) {
                return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason })));
            }
            // No shell command runs THOR's own hook by hand: that would write a line into the record
            // of what the owner typed that he never typed (`serve::hook_forge`).
            // Both guards read the call as it was cut, and every piece of a command that was too
            // long to be read whole.
            serve::trace::point("before the wall");
            let protected = serve::write_guard::Protected::current(db_path)
                .and_name_lock_in_store(&[serve::unpin_gate::PROTECTED_FILE, serve::prompt_record::FILE]);
            for input in std::iter::once(tool_input).chain(uncut_pieces.iter().map(Some)) {
                if let Some(reason) = serve::hook_forge::refusal(tool_name, input) {
                    return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason })));
                }
                // The files only Claude Code and THOR write (saved conversations, the memory's folder,
                // THOR's programs): no call may write to them (`serve::write_guard`).
                if let Some(reason) = serve::write_guard::refusal(&protected, tool_name, input, payload.get("cwd").and_then(|c| c.as_str())) {
                    return Some(HookOutput::Decision(serde_json::json!({ "decision": "block", "reason": reason })));
                }
            }
            // A probe (`--no-record`) writes nothing, the record of the owner's go included: a
            // probe that hook_forge lets through must not be a way to leave one.
            if !no_record && (serve::unpin_gate::is_gated_call(tool_name) || serve::unpin_gate::is_pin_call(tool_name)) {
                serve::unpin_gate::witness(db_path, &payload, time::now_unix());
            }

            // THE HARD GUARDS, all decided by `serve::guard_verdict::pre_tool`
            // in hook order: the file write, then the command (its shell writes
            // first, then a forbidden literal in the command itself), then the
            // conditional guard - the only arm that catches an OMISSION. See
            // that module's own doc comment for each arm's doctrine and for why
            // the order stands. Independent of Lane C above: they fire on the
            // write or command about to happen, never on a stated decision, so
            // unlike C3 they are never gated on `payload_is_from_a_subagent` -
            // there is no notion of "the owner's own debt" to gate on, and a
            // subagent's write can violate an anchored, still-current rule
            // exactly as easily as the owner's own.
            //
            // THE ROOT IS THE TOP OF THE CHECKOUT (`project::guard_root`),
            // not the working folder: a session standing in a subfolder
            // resolved every check path under that subfolder, so a required
            // line in the checkout's own NOTES.md was never guarded from
            // there. After a drift into a folder of no project it is the
            // registered checkout of the project the session kept, so the
            // path-anchored guards stay on for that project's own files too
            // (D4). A relative path in the call is still read against the
            // working folder itself (`guard_verdict::pre_tool`'s `cwd`).
            let guard_root = project::guard_root(
                &store,
                session_cwd.as_deref(),
                folder_project.as_deref(),
                session_project.as_deref(),
            );
            serve::trace::point("before the rules");
            // THE OWNER'S GO: a rule marked owner-approval is
            // answered only by the owner's own words in this session's main
            // transcript - read only when such a rule is reached.
            let owner_words = || owner_words_of(db_path, &payload, &session_id);
            // A CALL THAT IS NOTHING BUT THE OWNER'S WORDS (`owner_asked::is_grant_call`): a
            // comment line that runs nothing. When the quote is a whole message among his last
            // two, the call a rule refused last in this session may be repeated unchanged, once.
            // The answer says which of the three it is; a run that records nothing grants nothing.
            if serve::owner_asked::is_grant_call(tool_input) && !copy {
                let confirmed = owner_asked_words(tool_input, Some(&owner_words));
                let waiting = match (&confirmed, no_record) {
                    (Some(words), false) => serve::owner_asked::grant(db_path, &session_id, words, time::now_unix()),
                    _ => false,
                };
                let note = serve::owner_asked::grant_note(confirmed.is_some(), waiting);
                return Some(HookOutput::Context { event_name: event_name.clone(), block: note.to_string(), verdicts: Vec::new() });
            }
            // The rules that refuse read every piece of a too long command as well.
            for input in std::iter::once(tool_input).chain(uncut_pieces.iter().map(Some)) {
                if let Some(reason) = pre_tool_guard_block(
                    &store,
                    db_path,
                    &session_id,
                    tool_name,
                    input,
                    session_project.as_deref(),
                    guard_root.as_deref(),
                    session_cwd.as_deref(),
                    actor,
                    payload.get("tool_use_id").and_then(|v| v.as_str()),
                    Some(&owner_words),
                    tool_input,
                ) {
                    return Some(HookOutput::Decision(serde_json::json!({
                        "decision": "block",
                        "reason": reason,
                    })));
                }
            }

            serve::trace::point("after the rules");
            // THE WRITE MARKER: a THOR write this hook lets through
            // gets one more line of context, naming the call and the digest of
            // its arguments. Claude Code records it in the transcript as a
            // hook attachment of that call, after the tool finished; the Stop
            // then reads it back (`serve::attest::verify_write`) as proof that
            // the write passed this hook. A block returned above never gets it.
            let write_marker = serve::attest::write_marker(
                tool_name,
                payload.get("tool_use_id").and_then(|v| v.as_str()),
                tool_input,
            );
            let marker_event = event_name.clone();
            let served: Option<HookOutput> = 'served: {
                let mut input = ServeInput {
                    project: folder_project.clone(),
                    root: session_cwd.clone(),
                    dialect: serve::shell::dialect_for(tool_name),
                    ..Default::default()
                };
                if let Some(command) = absent_guard::proposed_command(tool_input) {
                    input.add_command(command);
                    // THE SCRIPT LOOK-THROUGH (item 71): the hosts and tool names
                    // inside a script this call runs, so a fact bound to them
                    // is offered too. After the guard above has decided, and
                    // informing only: nothing it finds can refuse a call.
                    if matches!(tool_name, "Bash" | "PowerShell") {
                        input.add_script_routes(tool_name, command, session_cwd.as_deref());
                    }
                } else {
                    // THE TOOL-NAME REACH THIS CLOSES. MEASURED: a Rule bound to
                    // Target command "Agent"/"Artifact"/"SendUserFile" was only
                    // ever matched inside the requires guard
                    // (`guard_verdict::requires`, which already reads the bare tool
                    // name as its own reach) - this surface built `input` from a
                    // Bash-style "command" field alone, so such a rule was never
                    // SERVED when the tool it names was actually called, and
                    // nine pinned rules had to stay on Always only to be seen at
                    // all. A tool call with no "command" field (every non-shell
                    // tool: Agent, Read, Write, Artifact, ...) now offers its own
                    // bare NAME the same way a shell command offers its own text,
                    // so a Command anchor naming a tool reaches that tool's own
                    // call - `add_command` gives it the identical moment/target/
                    // context derivation every other command anchor already
                    // gets, and a forbidden-literal check against a bare tool
                    // name stays harmless: this is the informational surface
                    // (`serve::serve`, rendered as context) - the hard guard
                    // (`guard_verdict::command`) still reads only a real "command"
                    // field via `absent_guard::proposed_command`, completely
                    // unaffected by this branch.
                    input.add_tool_name(tool_name);
                }
                if let Some(file_path) = file_path {
                    input.add_file(file_path);
                }
                let searched = searched_path(tool_name, tool_input);
                if let Some(searched) = searched {
                    // Only the PLACE, never the moments a file touch derives: a
                    // search acts on nothing, so it informs about what is anchored
                    // there and nothing more. `file` makes the `why` hint name it.
                    input.add_target(TargetKind::Path, searched);
                    input.file = Some(searched.to_string());
                }
                // The Remember moment (`intent::Action::Remember`): nothing
                // derives it from a command or file path (see `intent`'s own
                // closed vocabulary doc comment), so this is the one place a
                // call to this memory's own remember/revise tool ever turns into
                // that moment. See `is_remember_moment`'s own doc comment for why
                // only the tool-name SUFFIX is compared, never the whole name.
                if is_remember_moment(tool_name) {
                    input.add_moment(Action::Remember);
                }
                // The evaluation's start note leads whatever else this call says.
                let sink_warning = match (eval_note, sink_warning) {
                    (Some(note), Some(warning)) => Some(format!("{note}\n\n{warning}")),
                    (note, warning) => note.or(warning),
                };
                if input.is_empty() {
                    // Nothing else would render, but a provisional sink warning
                    // may still stand entirely on its own. Nothing was ever
                    // selected, so `verdicts` is empty here too - never a guess
                    // at what would have applied.
                    break 'served sink_warning.map(|block| HookOutput::Context { event_name, block, verdicts: Vec::new() });
                }
                serve::trace::point("before the notes are chosen");
                let served = serve::serve(&store, &input);
                serve::trace::point("the notes were chosen");
                // WHAT THIS CONTEXT HAS NOT SEEN YET (one showing
                // per context): a fact already shown in full to this
                // session or subagent is not shown again. Display only -
                // every refusal above ran before this and does not know of it.
                let reader = serve::repeat::key_for(&session_id, payload.get("agent_id").and_then(|v| v.as_str()));
                let arranged = serve::repeat::arrange(db_path, &reader, &served.all, remember_shown);
                if !no_record {
                    serve::volume::record_showing(db_path, &session_id, &arranged.displayed_ids(), arranged.suppressed);
                }
                serve::trace::point("the notes were arranged");
                let rendered = render::render_text(&arranged.selection, &input);
                let block = match (sink_warning, rendered) {
                    (Some(warning), Some(rendered)) => Some(format!("{warning}\n\n{rendered}")),
                    (Some(warning), None) => Some(warning),
                    (None, Some(rendered)) => Some(rendered),
                    (None, None) => None,
                };
                // THE CHANGELOG QUESTION, safety net: a git project with no answer on record is
                // asked at its first commit moment of a session (`serve::changelog_flow`).
                let flow_line = if input.moments.contains(&Action::Commit) && !copy && !payload_is_from_a_subagent(&payload) {
                    changelog_flow_line(db_path, &session_id, folder_project.as_deref(), session_cwd.as_deref(), no_record)
                } else {
                    None
                };
                let block = match (block, flow_line) {
                    (Some(block), Some(line)) => Some(format!("{block}\n\n{line}")),
                    (block, line) => block.or(line),
                };
                let Some(block) = block else { break 'served None };
                // Only a fact shown IN FULL is a serving (and so can owe a
                // judgement): a repeat that was left out is not one - the
                // recording below takes `arranged.selection.shown` alone.
                // THE ONE SURFACE WHERE `verdicts` IS EVER REAL: the moment of
                // action, the only one of the three hook events that proposes an
                // actual command or write. `input.command` is whatever was
                // already resolved above (the real command when there was one,
                // the tool-name fallback otherwise - the SAME text this call's
                // own selection already ran on, never a second derivation), and
                // `proposed_content` is the Write/Edit fragment when this tool
                // call carries one. See `check_rows`/`CheckRow` for the shape and
                // `Context`'s own doc comment for why this can never leak into
                // `block` itself.
                //
                // Built from `served.all`, never `served.selection.shown` alone -
                // see `check_rows`'s own doc comment for the defect that left a
                // real prohibition, outranked at its own anchor by heavier items,
                // invisible to any program reading this exact field. `shown_ids`
                // is the same set `ids` above already
                // names, read back out of `served.selection.shown` a second time
                // rather than reused from `ids` directly, because `check_rows`
                // wants `&str` borrows and `ids` is already-owned `String`s.
                let shown_ids: std::collections::HashSet<&str> = arranged.displayed_ids().into_iter().collect();
                let verdicts = check_rows(&served.all, &shown_ids, input.command.as_deref().unwrap_or(""), absent_guard::proposed_content(tool_name, tool_input).as_deref());
                // The command as typed wins over the file, never the tool-name
                // fallback `input.add_command` used above when there was no real
                // command (`absent_guard::proposed_command` returns `None` for
                // that case too - it is not "the command line as typed" the way
                // `ItemServed::trigger` means it, only a stand-in target). A
                // Bash-style call never carries both at once in a real payload
                // (see the comment above `input.add_command`/`add_file` a few
                // lines up), so the order only matters for a hand-built input.
                let trigger = absent_guard::proposed_command(tool_input).or(file_path).or(searched);
                // A call with neither command nor file (an Agent or MCP call)
                // fired the item by its tool name: say so, instead of leaving
                // the place blank.
                let trigger = trigger.or(Some(tool_name).filter(|t| !t.is_empty()));
                if !no_record {
                    // A fact reached only through a script is recorded with its
                    // route, so the evaluation shows where it fired.
                    let (direct, routed): (Vec<RankedItem>, Vec<RankedItem>) =
                        arranged.selection.shown.iter().cloned().partition(|r| r.via.is_none());
                    let served_at = time::now_iso8601();
                    deliver::record_delivery_around_anchors(
                        &mut store,
                        &session_id,
                        &session_id,
                        actor,
                        &served_at,
                        &anchors_of(&direct),
                        trigger,
                    );
                    for fact in &routed {
                        let route_trigger = trigger.map(|t| serve::rank::route_trigger(t, fact.via.as_deref().unwrap_or("")));
                        deliver::record_delivery_around_anchors(
                            &mut store,
                            &session_id,
                            &session_id,
                            actor,
                            &served_at,
                            &[(fact.id.clone(), Vec::new())],
                            route_trigger.as_deref(),
                        );
                    }
                } else if copy {
                    let ids: Vec<String> = arranged.selection.shown.iter().map(|r| r.id.clone()).collect();
                    deliver::copy_telemetry_served(db_path, &session_id, actor, &ids, trigger);
                }
                Some(HookOutput::Context { event_name, block, verdicts })
            };
            let Some(marker) = write_marker else { return served };
            Some(match served {
                Some(HookOutput::Context { event_name, block, verdicts }) => {
                    HookOutput::Context { event_name, block: format!("{block}\n{marker}"), verdicts }
                }
                Some(HookOutput::ContextWithNotice { event_name, block, notice, verdicts }) => {
                    HookOutput::ContextWithNotice { event_name, block: format!("{block}\n{marker}"), notice, verdicts }
                }
                Some(other) => other,
                None => HookOutput::Context { event_name: marker_event, block: marker, verdicts: Vec::new() },
            })
        }
    }
}

/// The one line that asks a git project, at its first commit moment of a session, whether to keep a
/// changelog and version numbers: only while no answer is on record, and never at a folder that is
/// not a code project (`serve::changelog_flow`).
fn changelog_flow_line(db_path: &Path, session_id: &str, project: Option<&str>, cwd: Option<&Path>, no_record: bool) -> Option<String> {
    let project = project?;
    project::git_root(cwd?)?;
    if serve::changelog_flow::answer(db_path, project).is_some() {
        return None;
    }
    if !serve::changelog_flow::ask_once_this_session(db_path, session_id, project, !no_record) {
        return None;
    }
    Some(serve::changelog_flow::commit_line(project, &serve::changelog_flow::install_command(), db_path))
}

// ------------------------------------------------------- Lane C: the capture
// guard (SPEC-ENFORCEMENT.md section 2). The wiring here is deliberately
// thin: every real decision lives in `serve::capture`'s pure functions; these
// three do only the I/O (read the rulebook/marker file, read the store,
// write the marker file back) and translate the result into `hook_once`'s
// own `HookOutput` shape.

/// C1 (SPEC-ENFORCEMENT.md 2.1, redesigned - see
/// `JUDGE-TRANSPORT.md` and `capture`'s own doc comment): cheap about
/// BLOCKING, deliberately - no judge call happens here, ever (that would pay
/// its multi-second latency in front of every single prompt, before the
/// model has even started answering; see `judge`'s own doc comment). Records
/// the raw prompt text and the store's current max event seq for THIS
/// session, unconditionally, on every non-empty prompt. It DOES also read
/// the fallback rulebook and pass it through - `flag_marker_text` stores that
/// match as a PROVISIONAL signal only (so C3 has
/// something to warn on within the same turn); it can never reach the
/// AUTHORITATIVE `tier` field, which stays `None` here regardless and is
/// Stop's alone to fill in, via the judge (`capture_stop_check`). Every
/// failure here - store unreadable, rulebook unreadable, marker file
/// unreadable/unwritable - is silent: this must never slow down or fail a
/// prompt (SPEC-ENFORCEMENT.md 1.1). NEVER called for a subagent - see the
/// `UserPromptSubmit` arm above and `payload_is_from_a_subagent`'s own doc
/// comment.
fn capture_flag(store: &thor_core::event_store::EventStore, db_path: &Path, session_id: &str, prompt_text: &str) {
    // `Off` disables the whole capture guard: nothing reads the marker then, so nothing is
    // written either.
    if load_capture_mode(db_path) == capture::CaptureMode::Off {
        return;
    }
    // seq_at_flag = the store's current max event seq: `get_next_seq` is
    // "the next seq a write would take", i.e. max + 1, so max is that minus
    // one (0 on a genuinely empty store - `saturating_sub` so this can never
    // wrap negative).
    let Ok(next_seq) = store.get_next_seq() else { return };
    let seq_at_flag = next_seq.saturating_sub(1);
    let marker_path = capture::default_marker_path(db_path);
    // Read and written under the file's lock: two sessions flagging at the same moment each
    // wrote the file from its own reading, and one marker was lost.
    let _lock = serve::store_dir::lock(&serve::store_dir::lock_path_of(&marker_path));
    let existing = std::fs::read_to_string(&marker_path).ok();
    // The NARROW trigger set is the compiled-in default the moment no real
    // `guard-capture-rulebook.json` exists yet - see
    // `capture::resolve_rulebook_text`'s own doc comment for why this matters
    // most for self-adjudicate mode (its entire trigger signal IS this
    // rulebook firing at all).
    let rulebook_text =
        capture::resolve_rulebook_text(std::fs::read_to_string(capture::default_rulebook_path(db_path)).ok());
    let Some(new_text) =
        capture::flag_marker_text(existing.as_deref(), session_id, prompt_text, seq_at_flag, Some(&rulebook_text))
    else {
        return;
    };
    let _ = serve::store_dir::write(&marker_path, new_text);
}

/// C2 (SPEC-ENFORCEMENT.md 2.2): the one Stop path allowed to open the
/// store, and only read-only - `EventStore::open_existing` never creates a
/// store (unlike `EventStore::new`), which matches that claim literally: by
/// the time a marker exists at all, C1 has already run in this same session
/// and the store already exists. Every failure - no marker, marker file
/// unreadable/malformed, store missing/corrupt/unreadable - falls through to
/// `None` (ALLOW), the same fail-open as the Response Guard right above this
/// call in `hook_once`. This is also SPEC-ENFORCEMENT.md's own safety-model
/// test 9 in wiring form: a debt whose payment cannot be proven (the store
/// will not open) never blocks.
///
/// The classification itself (judge, or its fallback) is deliberately
/// skipped whenever the debt is ALREADY paid - `capture::decide_stop` would
/// discard it anyway (a paid debt always wins over any verdict), so checking
/// `paid` first saves a real judge round trip on every turn where the model
/// already did the right thing.
/// Returns the block's reason; the caller holds the Stop with it (and the
/// evaluation ask rides along).
fn capture_stop_check(db_path: &Path, session_id: &str) -> Option<String> {
    // `Off` is checked before anything else here is even read - the cheapest
    // possible "never blocks anything" (OPTION4-IMPLEMENTATION.md): no marker
    // file, no store, nothing.
    let mode = load_capture_mode(db_path);
    if mode == capture::CaptureMode::Off {
        return None;
    }

    let marker_path = capture::default_marker_path(db_path);
    let marker_text = std::fs::read_to_string(&marker_path).ok()?;
    let mut markers = capture::read_markers(&marker_text);
    let marker = markers.get(session_id)?.clone();

    let store = serve::store_dir::open_existing(db_path).ok()?;
    let kinds: Vec<_> = store.events_since(marker.seq_at_flag).ok()?.into_iter().map(|e| e.kind).collect();
    let paid = capture::debt_paid(&kinds);

    // Mode decides who judges: SelfAdjudicate never reads the judge config
    // and never spawns anything (`capture::decide_self_adjudicate` is pure);
    // Judge is the pre-existing path, unchanged. `Off` was already handled
    // above, so it can never reach this match.
    let (verdict, next) = match mode {
        capture::CaptureMode::Off => unreachable!("returned above"),
        capture::CaptureMode::SelfAdjudicate => capture::decide_self_adjudicate(&marker, paid),
        capture::CaptureMode::Judge => {
            let classification = if paid { None } else { classify_capture(db_path, &marker.prompt) };
            capture::decide_stop(&marker, paid, classification.as_ref())
        }
    };

    // Persist whatever the decision above decided: clear the marker (debt
    // paid, warn tier, no verdict, or already blocked once) or keep it with
    // blocked_once now true. Best-effort - a failed write here must never
    // stop the verdict already decided from being returned.
    match &next {
        Some(updated) => {
            markers.insert(session_id.to_string(), updated.clone());
        }
        None => {
            markers.remove(session_id);
        }
    }
    if let Ok(text) = serde_json::to_string(&markers) {
        let _ = serve::store_dir::write(&marker_path, text);
    }

    match verdict {
        // Nothing else had anything to say, so this is where the one debt
        // that never gets paid voluntarily is collected.
        capture::StopVerdict::Allow => None,
        capture::StopVerdict::Block(reason) => Some(reason),
    }
}

/// THE FOURTH DEBT: setup, held while `install`'s own seeded note
/// (`model::store::SETUP_NOTE_ID`, `ops::install::working_contract`'s
/// `walk-through-the-answer-guard-once`) is still live.
///
/// Why: That note asks, in its own words, for a first
/// session to raise AGENTS.md's setup questions before other work and then
/// retract it - and until now that request WAS the entire enforcement:
/// prose in a Rule's body, read or skipped exactly like any other sentence a
/// busy session is handed. This project has measured that shape fail
/// before: the crowding advisory just below sat unread for months as a note
/// beside a write, until it grew into the debt that holds the turn instead
/// of a sentence that hopes. This is the identical fix for the identical
/// failure - see `model::gate::retract`'s own doc comment for the
/// retract-time half of it, which refuses letting the note go without
/// answers on record.
///
/// Two conditions clear it, both named in the message below, and they
/// reduce to checking one thing: `model::gate::retract`'s own ground
/// refuses retracting the note without a live `model::store::
/// OWNER_SETUP_ANSWERS_ID` item first, so the note cannot go retracted
/// while unanswered - the note being LIVE is sufficient on its own to know
/// both halves are still owed, and the note being GONE is sufficient to
/// know both are settled.
///
/// FIRST among the debts, ahead of Lane C and the three below it: none of
/// them mean anything to an owner who has not even been told what this
/// memory is yet, and this is the one turn-holding message a brand new
/// install can be certain has nothing else competing with it that turn.
///
/// NEVER for a subagent - inherited for free from the
/// `payload_is_from_a_subagent` check in `hook_once` that already stands
/// between this function and its only call site, the same way the
/// stale-rule guard's own exemption is (see `stale_guard_stop_check`'s doc
/// comment): a subagent's Stop has no owner in the room to walk through
/// anything.
///
/// Fails open like every other guard here: no store, no note, any read
/// error at all reads as nothing to say, never a stuck session.
fn setup_debt(store: &EventStore) -> Option<String> {
    model::store::show(store, model::store::SETUP_NOTE_ID).ok()?;
    Some(format!(
        "[THOR] This memory was just installed and its owner has not been walked through setup \
         yet. Do this before anything else, in this same turn, so nothing waits for him: (1) read \
         the item 'first-session-questions' with the get tool (the whole text in one call; a lookup cuts it) (what to say first, and a full \
         numbered list that you show him ONLY if he asks what is switched on, with under it the \
         detail per item for you - what it is, why it exists, \
         what was chosen and how to say no - to use only when he asks about a number or refuses \
         it); (2) store what applies - the \
         defaults: short plain replies, in his own language, the work lane only (nothing personal \
         goes into it), all the starting notes kept, each project named after its folder - as \
         '{answers}' (a Report with no scope is enough - this id needs none, so do not ask him to \
         name a collection for it); (3) retract '{note}'; (4) say the short welcome from that item \
         in his own language (never the numbered list, and never mention the plan, git, hooks, \
         helper agents or the weekly check), speak the language he writes \
         in, and ask only the one question in it (a plain yes accepts its proposals: safety copy, language, folder, and in a git project a changelog). If he asks what is switched on, show the \
         list and say that every default on it is already on, except backup, which stays \
         off until he chooses, and that he can answer by number (for \
         example \"1 yes, 3 no, the rest as you like\"). Whatever he does not mention keeps its \
         default, and you apply the defaults without waiting for an answer. When he does answer, \
         apply each number, say ONCE and plainly why an item exists if his answer works against \
         him, then respect his word, and revise the answers Report (never store a second copy). \
         That lookup item is the whole First session with a new owner: it also holds the exact calls and the real paths, so you need nothing else. \"He does not \
         want any of this\" is itself a valid answer - write that down and this still clears. Two \
         things settle it: the answers on record, and the note retracted.",
        answers = model::store::OWNER_SETUP_ANSWERS_ID,
        note = model::store::SETUP_NOTE_ID
    ))
}

/// `text` with its first letter in capitals, for a clause that starts a sentence.
fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// What `order_debt` says: a hold for the owner of the step, or one plain line
/// (never a hold) for any other conversation, which names the owner only to
/// key the once-per-conversation memory of having said it.
enum OrderStop {
    Hold(String),
    Say { owner: String },
}

/// THE LAST SETUP STEP: while the pinned note `order-earlier-work-once` is live
/// and the first-session setup note is already retracted, the end of a turn is
/// held until the person was offered to put their earlier work in order and it
/// was carried out or they refused it themselves.
///
/// What settles it is judged here from evidence THOR checks itself, never from
/// the assistant's word: the log's own evidence (`serve inventory` found nothing
/// to order; `install --tidy` ran) and this session's transcript (a proposal
/// carrying the marker, a real message of the person after it, their quoted
/// words) - see `serve::order_earlier`. A settled step is written down and the
/// note retracted by THOR itself. A proposal shown with no answer yet is the
/// turn ending on the question, which is what it should do: no hold then.
///
/// Fails open like every other debt: no note, no store, no readable transcript
/// all read as nothing to say. A store that never got the note (an existing
/// install, a copy) never holds.
fn order_debt(db_path: &Path, payload: &Value, session_id: &str, no_record: bool) -> Option<OrderStop> {
    let mut store = serve::store_dir::open_existing(db_path).ok()?;
    model::store::show(&store, model::store::ORDER_NOTE_ID).ok()?;
    if model::store::show(&store, model::store::SETUP_NOTE_ID).is_ok() {
        return None;
    }
    let settle = |store: &mut EventStore, how: &str| {
        if !no_record {
            let _ = model::store::settle_order_note(store, how);
        }
    };
    let evidence = model::store::order_evidence(&store);
    if evidence.iter().any(|e| e.kind == "settled" || model::store::nothing_evidence_counts(e)) {
        settle(&mut store, "nothing to order, or settled earlier");
        return None;
    }
    let named = payload.get("transcript_path").and_then(|v| v.as_str()).map(PathBuf::from);
    let root = serve::claude_dirs::projects_dir();
    let transcript = serve::attest::main_transcript_of(named.as_deref(), root.as_deref(), session_id)?;
    let timeline = serve::order_earlier::timeline(&transcript)?;
    // Only what THOR's own record of the owner's prompts confirms is his word (`serve::prompt_record`).
    let own_session = payload.get("session_id").and_then(|v| v.as_str()).unwrap_or_default();
    let timeline = serve::order_earlier::confirm_with_record(db_path, own_session, timeline);
    // The welcome comes first: the turn that says it ends on its question, and
    // only when the person has typed a second message (their answer to it) is
    // there anything to order. A proposal already shown counts at once.
    let people = timeline.iter().filter(|e| matches!(e, serve::order_earlier::Entry::Person { .. })).count();
    let proposed = timeline.iter().any(|e| matches!(e, serve::order_earlier::Entry::Proposal { .. }));
    if people < 2 && !proposed {
        return None;
    }
    // THE JUDGEMENT RUNS IN EVERY CONVERSATION: a step settled in any of them is
    // settled for all (the record is written and the note retracted by THOR).
    // ONE OWNER: only the conversation that owns the step is held while it is
    // owed; any other gets one plain line and is never held. The step follows
    // the proposal: the conversation whose own record shows it takes the step
    // from one that has not shown it; before any proposal the owner is the first
    // conversation held; an owner quiet for 30 minutes is taken over.
    let answer = model::store::show(&store, model::store::ORDER_ANSWER_ID).ok().map(|i| i.text);
    let rank = serve::order_earlier::rank_of(&timeline);
    let now = time::now_unix();
    match serve::order_earlier::judge(&timeline, &evidence, answer.as_deref()) {
        serve::order_earlier::Verdict::Settled(how) => {
            settle(&mut store, &how);
            None
        }
        serve::order_earlier::Verdict::Waiting => {
            // The turn ends on the question, which is right; the step is now this conversation's.
            let _ = serve::order_earlier::claim_or_defer(&store, db_path, session_id, now, !no_record, rank);
            None
        }
        serve::order_earlier::Verdict::Owed(what) => {
            let what = capitalised(&what);
            match serve::order_earlier::claim_or_defer(&store, db_path, session_id, now, !no_record, rank) {
                serve::order_earlier::Owns::Other { session, .. } => Some(OrderStop::Say { owner: session }),
                serve::order_earlier::Owns::Me => Some(OrderStop::Hold(format!(
                    "[THOR] order-earlier-work: one last setup step is still owed. The first-session text (get tool, \
                     'first-session-questions', under THE TIDY STEP) says that right after the welcome the person is offered to \
                     put their earlier work with Claude in order. {what}. Only what THOR checks itself settles this: \
                     `serve inventory` finding nothing to order; `install --tidy` run after the person answered the proposal; or, \
                     for what they refused, the Report '{answers}' that quotes their own words (any message they typed after the \
                     proposal) exactly between double quotes. Your own claim that it is done, a tag, or a report without \
                     their words settles nothing, and '{note}' cannot be retracted by you before: THOR retracts it itself once it \
                     is settled.",
                    answers = model::store::ORDER_ANSWER_ID,
                    note = model::store::ORDER_NOTE_ID
                ))),
            }
        }
    }
}

/// Where this session's watermark lives: the store's tip as it stood when the
/// session began, keyed by session id, in a sidecar beside the store - the
/// same shape and the same place as every other per-session marker this
/// binary keeps.
fn watermark_path(db: &Path) -> std::path::PathBuf {
    thor_core::sidecar::beside(db, "session-watermark.json")
}

/// Record where the log stood when this session started, once. Called from the
/// SessionStart arm; best effort, like every sidecar here - a watermark that
/// cannot be written means the crowding debt stays quiet, never that a turn
/// breaks.
fn record_session_watermark(db_path: &Path, session_id: &str) {
    let Ok(store) = serve::store_dir::open_existing(db_path) else { return };
    let Ok((tip, _)) = store.contiguous_tip() else { return };
    let path = watermark_path(db_path);
    // Read and rewritten under the file's lock: two sessions doing this at
    // the same moment each wrote the file from its own reading, and one entry was lost.
    let _lock = serve::store_dir::lock(&serve::store_dir::lock_path_of(&path));
    let mut marks: std::collections::BTreeMap<String, i64> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    // Never move a watermark that already exists: a session start that fires
    // twice (a resume, a compact) must not forgive what was written between.
    marks.entry(session_id.to_string()).or_insert(tip);
    if let Ok(text) = serde_json::to_string(&marks) {
        let _ = serve::store_dir::write(&path, text);
    }
}

/// Where the log stood when this session started, or `None` when no watermark
/// was ever recorded for it. `None` means silence, deliberately: a session
/// whose start was never seen (an older install, a hook that failed to write)
/// must not be handed every crowded fact in the store as though it made them.
fn session_watermark(db_path: &Path, session_id: &str) -> Option<i64> {
    let text = std::fs::read_to_string(watermark_path(db_path)).ok()?;
    let marks: std::collections::BTreeMap<String, i64> = serde_json::from_str(&text).ok()?;
    marks.get(session_id).copied()
}

///
/// Does this item ACTUALLY reach a block at one of its own bindings, as the
/// real ranker decides it?
///
/// Why: `model::store::capacity` counts rivals of the same
/// weight or heavier and calls the pool full at `MAX_ITEMS`. That is right for
/// a WRITE-time note: it is a warning, deliberately pessimistic, and the gate
/// itself refuses only when every rival is strictly HEAVIER - see `capacity`'s
/// own doc comment for why equal weight is a note and not a refusal. It is the
/// wrong test for a debt that holds the turn. Equal-weight rivals outrank
/// nothing; closeness and the promotion prior settle those ties at serve time,
/// so an item can sit third of four in the real block while the estimate still
/// calls its pool full.
///
/// a fact was folded out of a 24-claimant pool into the
/// shown four, `why` put it third of four, and the debt went on demanding an
/// answer about it every turn. That is the one shape of message this system is
/// least allowed to have - a report that no longer matches what is true. Worse,
/// the only way offered to silence it was the `crowded-on-purpose` tag, so
/// fixing the problem properly led straight to recording a decision that is
/// false.
///
/// So the estimate stays the TRIGGER and the real ranker becomes the JUDGE:
/// only an item that reaches no block at ANY of its bindings still owes an
/// answer.
fn reaches_a_block(store: &EventStore, id: &str, item: &model::item::Item) -> bool {
    use model::item::Binding;
    for binding in &item.bindings {
        // Pinned: `session_start` serves it whole at every session start, so it
        // never competes for a place and can never be crowded out of one.
        if matches!(binding, Binding::Always) {
            return true;
        }
        let mut input = ServeInput { project: item.project.clone(), ..Default::default() };
        match binding {
            Binding::Moment(action) => input.moments.push(*action),
            // A DIRECTORY binding reaches no automatic surface: a file touch
            // offers the path, never its parent, so `rank::select` drops it
            // before comparing anything (see `model::store::capacity`). Feeding
            // it back as a Dir target here would match it against itself and
            // report an item as reachable that a real session can never see.
            Binding::Target { kind: model::item::TargetKind::Dir, .. } => continue,
            Binding::Target { kind, value } => {
                input.targets.push((*kind, value.clone()));
                // The real surface carries the command or path as context and
                // `rank::closeness` reads it. The binding's own value is the
                // closest honest stand-in for the moment this item was written
                // for; leaving it empty would score every candidate alike and
                // measure a ranking nobody ever sees.
                input.context = value.clone();
            }
            Binding::Always => continue,
        }
        if serve::serve(store, &input).selection.shown.iter().any(|r| r.id == id) {
            return true;
        }
    }
    false
}

/// Whether a write above the watermark can be this session's own.
///
/// The watermark alone cannot tell, so two things are read off the event
/// itself. (1) A write by one of THOR's own actors (`RESERVED_ACTORS`: the
/// retest pass, repair, migration, the machine's notes) is never the
/// session's work, even when it ran from inside the session: measured
/// The install ran `serve retest --all --apply` from a session and
/// its 1586 revisions (session id "retest") were then named one per turn as
/// "stored this session". (2) A write stamped with a DIFFERENT real session id
/// is another session's. The two shared constants a write carries when it has
/// no session of its own ("mcp" from the tool server without a session hint,
/// "cli" from the command line) still read as ours, exactly as before: the
/// watermark and the project filter below stay the boundary for those.
fn written_by_a_session_write(event: &thor_core::event_store::Event, session_id: &str) -> bool {
    if model::store::RESERVED_ACTORS.contains(&event.actor.as_str()) {
        return false;
    }
    matches!(event.session_id.as_str(), "mcp" | "cli") || event.session_id == session_id
}

/// The crowded facts THIS session wrote and has not dealt with.
///
/// WHY THIS IS FORCED AND THE EVALUATION IS NOT. The write response already
/// says "this may well never be shown there" the moment somebody stores a fact
/// onto a full pool. Saying it was not enough: measured across two real
/// sessions, the note was reported and then left alone, and the fact stayed
/// invisible. A maintenance step that depends on somebody remembering is the
/// same shape as the useful-mark was before it was fixed - it works exactly as
/// often as people feel like it.
///
/// So this holds the turn, like the judgement debt does, and for the same
/// reason: it is the only thing that ever produced maintenance. It is asked
/// BEFORE that older debt because this answer decays - the person who wrote
/// the fact still knows what it was for, and tomorrow nobody does.
///
/// WHAT "THIS SESSION" MEANS HERE, AND WHY IT IS NOT THE SESSION ID. A first
/// version filtered events on `session_id` and was UNREACHABLE in real use:
/// every write through the tool server is stamped with the constant "mcp"
/// (`mcp::SESSION_ID`), never the caller's own session, so the Stop hook -
/// which does know the real one - matched nothing and the debt never fired.
/// Its unit tests passed because they handed the same id to both sides. Found
/// by a real session running the test end to end and reporting that a write
/// simply did not block. (the tool server stamps a write with
/// its `CLAUDE_CODE_SESSION_ID` when it has one - a hint fixed when the server
/// started, still "mcp" without one - so the watermark stays the boundary.)
///
/// So the boundary is a WATERMARK: the store's tip as it stood when this
/// session started (`session_watermark`). Anything written above it was
/// written during this session, whoever stamped it.
///
/// Beyond that watermark it holds no state. `capacity` is a pure function of
/// the store as it stands now, so the debt clears by construction the moment
/// the fact is folded away, re-anchored somewhere with room, or retracted.
///
/// It only ever asks about what THIS session made. A session that stores
/// nothing never sees it, and it never becomes a backlog nag about older mess.
/// THE THING THE OWNER ASKED FOR THREE DAYS RUNNING, and did not have until
/// The system finding, by itself, which facts deserve to reach the
/// gate.
#[cfg(test)]
fn crowding_debt(
    store: &EventStore,
    db_path: &Path,
    session_id: &str,
    current_project: Option<&str>,
) -> Option<String> {
    crowding_debt_within(store, db_path, session_id, current_project, &serve::stop_budget::StopBudget::unlimited())
}

/// `crowding_debt` that examines only what is new since this session's last
/// look (`serve::crowding_seen`): the notes written above the stored log
/// position plus the notes still owed an answer. A note found fine is not
/// looked at again. When `budget` runs out part-way, the notes not yet looked at
/// are kept as owed and examined at the next Stop.
fn crowding_debt_within(
    store: &EventStore,
    db_path: &Path,
    session_id: &str,
    current_project: Option<&str>,
    budget: &serve::stop_budget::StopBudget,
) -> Option<String> {
    use thor_core::event_store::EventKind;
    let watermark = session_watermark(db_path, session_id)?;
    let seen = serve::crowding_seen::load(db_path, session_id);
    let since = seen.as_ref().map_or(watermark, |s| s.seq.max(watermark));
    let events = store
        .events_of_kinds(&[EventKind::FactCreated, EventKind::FactRevised, EventKind::FactRetracted], since)
        .ok()?;
    let top = events.last().map_or(since, |e| e.seq.max(since));

    // Owed from earlier Stops first (they were written first), then written
    // since: a declare or a revise above the stored position.
    // Retractions are read too, because retracting IS one of the three ways out.
    let seen = seen.unwrap_or_default();
    // Notes of ANOTHER project, set aside at an earlier Stop: not read again while this session
    // stays in the project it was in then (`crowding_seen::Seen::elsewhere`). When its project
    // changed they are looked at again, first.
    let mut elsewhere: Vec<String> = Vec::new();
    let mut written: Vec<String> = Vec::new();
    match seen.elsewhere_for.as_deref() == current_project {
        true => elsewhere = seen.elsewhere,
        false => written = seen.elsewhere,
    }
    written.extend(seen.pending);
    let mut settled: std::collections::HashSet<String> = Default::default();
    for e in &events {
        if e.seq <= since {
            continue;
        }
        match e.kind {
            EventKind::FactCreated | EventKind::FactRevised => {
                if !written_by_a_session_write(e, session_id) {
                    continue;
                }
                if !written.contains(&e.entity_id) && !elsewhere.contains(&e.entity_id) {
                    written.push(e.entity_id.clone());
                }
            }
            EventKind::FactRetracted => {
                settled.insert(e.entity_id.clone());
            }
            _ => {}
        }
    }

    // Notes still owed an answer, in the order they were written: in debt, or
    // another project's, or not yet looked at.
    let mut owed: Vec<String> = Vec::new();
    let mut message: Option<String> = None;
    let mut queue = written.into_iter();
    while let Some(id) = queue.next() {
        if !budget.allow(db_path, "crowding check", true) {
            owed.push(id);
            owed.extend(queue.by_ref());
            break;
        }
        if settled.contains(&id) {
            continue;
        }
        let Ok(item) = model::store::show(store, &id) else { continue };
        // A fact scoped to a project this session is NOT working in was almost
        // certainly not written by this session. It cannot be told apart by the
        // event's own id - every tool-server write is stamped the constant
        // "mcp" (see this function's watermark note), so a second session
        // running concurrently against the SAME store lands its writes above
        // this session's watermark and they read as ours. The item's own scope
        // is the signal the id is not: a session in repo X gets nagged about a
        // crowded fact in repo Y that another session actually wrote. So the
        // nag is routed by project - this session hears only about facts in its
        // own project, or global ones (no project), which belong to everyone.
        // a business-repo fact nagged a THOR-dev session
        // twice. When this session's own project cannot be resolved, nothing is
        // filtered - the watermark stands alone, exactly as before.
        if let (Some(cur), Some(p)) = (current_project, item.project.as_deref()) {
            if cur != p {
                // Not this session's as long as it works in `cur`; kept, so a
                // session that moves to `p` is still asked - set aside, so it is
                // not read from the store again at every Stop until then.
                elsewhere.push(id);
                continue;
            }
        }
        // Exit 3 taken: the crowd was judged deserved. See the tag's own doc
        // comment for the day this exit existed in the message but nowhere in
        // the code, and the item kept coming back every turn.
        if item.tags.iter().any(|t| t == model::store::CROWDED_ON_PURPOSE_TAG) {
            continue;
        }
        // `full_reliable_anchor` (inside `capacity`) never refuses a binding
        // an item already stands on - see its own doc comment - and by the
        // time this reads `item` back with `show`, it already IS the live
        // occupant of every binding it carries. So `capacity` here always
        // falls through to a note rather than a refusal, exactly as before a
        // Path/Dir/Command anchor could ever be refused outright: a fresh
        // declare/revise cannot land a NEW one on a full anchor any more
        // (refused at the door instead), but a legacy or bypassed write that
        // already holds one is read correctly all the same.
        //
        // ONLY `Crowded` IS DEBT - `Capacity::Broad` (the all-directory case,
        // Never matches this pattern and falls straight to
        // `continue` below, exactly like `Capacity::Fine` always did. See
        // `Capacity::Broad`'s own doc comment for the measured case this
        // separated: a directory-only item's note is about BREADTH, not
        // about a rival pool being full, and reading it as "stored onto a
        // place that is already full" (this function's own message below)
        // was simply wrong for that shape - the place was never full.
        let Ok(model::store::Capacity::Crowded(note)) = model::store::capacity(store, &item) else {
            continue;
        };
        // The estimate above is the trigger, never the verdict: ask the real
        // ranker whether this item is actually kept out of every block it could
        // reach. See `reaches_a_block` for the day a fact that had just been
        // folded INTO the shown four kept being asked about anyway.
        if reaches_a_block(store, &id, &item) {
            continue;
        }
        let (place, names) = model::store::crowded_place(store, &item).unwrap_or_else(|| (note.clone(), Vec::new()));
        let text = crowded_hold_text(&id, &place, &names);
        owed.push(id);
        if message.is_none() {
            message = Some(text);
        }
    }
    elsewhere.retain(|id| !settled.contains(id));
    let seen = serve::crowding_seen::Seen { seq: top, pending: owed, elsewhere, elsewhere_for: current_project.map(str::to_string), at: 0 };
    serve::crowding_seen::save(db_path, session_id, seen, time::now_unix());
    message
}

/// The hold for a note stored onto a place that is already full: short, three
/// steps, the exact call for each, and the notes that hold the place.
fn crowded_hold_text(id: &str, place: &str, names: &[String]) -> String {
    let held_by = if names.is_empty() { String::new() } else { format!(", held by {}", names.join(", ")) };
    format!(
        "[THOR] '{id}' was stored this session onto a place that is already full ({place}{held_by}), so it will probably never be shown. \
         Before ending the turn do one of: \
         (1) move it: revise(id: '{id}', targets: [the exact file or command it is about]); \
         (2) fold it: revise one of those notes to say this too, then retract(id: '{id}', reason: 'folded into <id>'); \
         (3) keep it, only if all of them are rules that can refuse a call: revise(id: '{id}', tags: [its tags plus '{tag}'], because: 'why'). \
         Nothing is needed from the person.",
        tag = model::store::CROWDED_ON_PURPOSE_TAG
    )
}

/// What a `Skill` (or `SlashCommand`) call opening the evaluation routine
/// is told, and whether it starts an evaluation. In order:
/// - an evaluation of `project` already open in THIS session: named again,
///   "continue it", with its start note - nothing new is written;
/// - the evaluation is due now (`evaluation_debt` would ask for it at this
///   session's Stop): it starts here, one start record in the log, and the
///   answer is its start note. Never for a subagent: the Stop never asks one;
/// - an evaluation of `project` open in ANOTHER session: where, and since
///   when - nothing starts;
/// - otherwise: none is due - nothing starts.
///
/// A hook run that records nothing (`no_record`) starts nothing either.
fn skill_call_answer(
    store: &mut EventStore,
    db_path: &Path,
    session_id: &str,
    project: &str,
    work: Option<&usefulness::SessionWorkState>,
    payload: &Value,
    no_record: bool,
) -> String {
    if let Some(line) = stale_tool_server_line(session_id, db_path) {
        return not_started_in_a_stale_session(&line);
    }
    if let Some(open) = serve::eval_session::open_evaluation(store, session_id, project) {
        // An open evaluation whose machine pass was cut off is finished here
        // (`start` keeps the open one and only writes its batch record).
        let open = match (open.frozen.decided(), no_record) {
            (false, false) => {
                serve::eval_session::start(db_path, store, session_id, project, "skill").map_or(open, |started| started.start)
            }
            _ => open,
        };
        return serve::eval_session::continue_note(&open, true);
    }
    // Due as the Stop would ask THIS session (the project's clock,
    // ten minutes of the session's own work, no evaluation running
    // elsewhere) - except that opening the routine is the session's own
    // choice, so its first Stop not having come yet does not hold it back.
    let due = !payload_is_from_a_subagent(payload)
        && work.is_some()
        && {
            let now = time::now_unix();
            let state = usefulness::update_eval_debt_state(store, db_path, Some(project), now);
            let timeline = serve::claude_dirs::projects_dir()
                .map(|root| serve::attest::session_timeline(&root, session_id))
                .unwrap_or_default();
            matches!(
                usefulness::stop_decision(store, &state, project, session_id, &usefulness::StopFacts { timeline: &timeline, stop_here: false, first_stop_is_free: false, now_unix: now, cadence: usefulness::cadence_in(db_path) }),
                usefulness::StopDecision::Ask(_)
            )
        };
    if due && !no_record {
        match serve::eval_session::try_start(db_path, store, session_id, project, "skill") {
            Ok(started) => {
                return match started.fresh {
                    true => serve::thor_changes::with_start_note_part(serve::eval_session::start_note(&started.start), store, db_path, project),
                    false => serve::eval_session::continue_note(&started.start, true),
                };
            }
            Err(serve::eval_session::StartRefused::RunningElsewhere { start, idle_minutes }) => {
                return serve::eval_session::running_elsewhere_note(&start, idle_minutes);
            }
            Err(serve::eval_session::StartRefused::Store | serve::eval_session::StartRefused::SaidPending) => {}
        }
    }
    let now = time::now_unix();
    if let Some((open, idle)) = usefulness::evaluation_running_elsewhere(store, project, session_id, now) {
        return serve::eval_session::running_elsewhere_note(&open, idle);
    }
    let elsewhere = model::store::open_evaluation_starts_of_project(store, project, now);
    match elsewhere.iter().rev().find(|s| s.frozen.session != session_id) {
        Some(open) => serve::eval_session::continue_note(open, false),
        None => serve::eval_session::not_due_note(project),
    }
}

/// Ask for the WHOLE end-of-session evaluation, or nothing - BLOCKS THE
/// FIRST STOP OF EVERY TURN while the obligation holds (fourth
/// rewrite: the owner does not want to ever have to run an evaluation
/// himself), not merely once per session. The subagent exclusion lives at
/// this function's own call site (above, in `hook_once`'s `Stop` arm); the
/// "once per TURN, not once per session" loop safety this now needs comes
/// from that same `Stop` arm's own `stop_hook_active` handling at its very
/// top, shared with every other debt in this function, never a second copy
/// of it here. This decides only WHETHER the obligation holds right now and
/// what to say, reading the sidecar `update_eval_debt_state` already
/// refreshed moments earlier at that same call site.
///
/// SCOPED TO THIS CHECKOUT AND THIS SESSION, every part of the condition -
/// but, since the fifth rewrite (`usefulness`'s own "evaluation
/// debt" section), through `work: &usefulness::SessionWorkState` handed in
/// by the call site rather than measured here: `usefulness::record_hook_
/// event` already folded this very Stop's own event into it moments
/// earlier, so this function stays a pure translation of "accrued seconds"
/// into "does the debt hold, and what does it say" - no session id, no
/// store read for "how long has this session worked here" (the retired
/// `session_first_served_in_project` is retired; that
/// question no longer has an answer this function computes at all).
/// `usefulness::project_eval_state` reads this exact project's own sidecar
/// facts, and `usefulness::eval_debt_owed` is the one shared predicate
/// `doctor` (`ops::health::judgement_debt_line`, via its time-only half
/// `eval_report_covers`) evaluates against the identical sidecar field, so
/// the two can never disagree about whether the last evaluation still
/// covers this project. `usefulness::judgement_debt_counts`'s own second
/// number is read too, but only for the message's own context - it is no
/// longer part of the condition.
///
/// TWO DIFFERENT MESSAGES, depending on `usefulness::eval_report_covers`: no
/// evaluation covering this project yet names how many times it has been
/// asked and since when, exactly as before the fifth rewrite (
/// renamed this branch's own trigger from "today" to "the last
/// `usefulness::EVAL_REPORT_COVERS_HOURS` hours" - seventh rewrite,
/// `usefulness`'s own "evaluation debt" section); one that still covers (so
/// this is necessarily a REPEAT ask - `eval_debt_owed` itself would have
/// stayed silent otherwise) instead names the hours accrued since that
/// report and the report's own id, and says the evaluation covers only what
/// happened since it plus the state of the work (`eval-command.example.md`'s
/// own new SCOPE clause). Either way
/// `usefulness::record_eval_debt_asked` still runs at the call site, so the
/// ask count `doctor` reports stays accurate even for a repeat ask whose
/// own message does not quote it.
///
/// READ-ONLY: this never writes the sidecar - see `usefulness::
/// update_eval_debt_state`'s own doc comment for why that write happens
/// once, unconditionally, at the call site, before the gate that decides
/// whether this function is even reached. The other half,
/// `usefulness::record_eval_debt_asked`, is likewise only ever called from
/// the call site, and only once this function has already returned `Some`.
///
/// NEVER SPEAKS FOR `current_project: None`, EVEN THOUGH THE CALL SITE
/// ALREADY GUARDS THIS TOO (`hook_once`'s `Stop` arm, `stop_project.is_
/// some`) - a second, independent guard on purpose, not a redundant one:
/// a checkout with no project can never file the Report that would silence
/// this (`model::gate`'s ground 21, `NO_SCOPE_PROBLEM`), so asking would
/// have no honest way out regardless of which caller reaches this function.
/// Repeating the check here means that stays true even if some future
/// caller forgets, or bypasses, the call site's own gate.
///
/// The Stop no longer calls this. It decides WHO is asked about
/// WHICH project in `eval_stop_ask` (`usefulness::stop_decision`) and words
/// the ask with `evaluation_ask`. This stays as the unit tests' door to the
/// project half: `work` is the PROJECT's clock, and this session's own
/// minutes are taken to be the same.
#[cfg(test)]
fn evaluation_debt(
    store: &EventStore,
    db_path: &Path,
    current_project: Option<&str>,
    work: &usefulness::SessionWorkState,
) -> Option<String> {
    let project = current_project?;
    let state = usefulness::project_eval_state(db_path, Some(project));
    let by_floor = usefulness::project_due(store, &state, project, work, time::now_unix(), usefulness::cadence_in(db_path))?;
    let clock = usefulness::EvalClock { work: work.clone(), own_minutes: work.accrued_secs / 60, by_floor };
    Some(evaluation_ask(store, db_path, project, &clock, Some(project), "test-session"))
}

/// The text of a main session's Stop held by `reason`, with the evaluation
/// ask riding along (steps 20 and 21): the drift line and the "running
/// elsewhere" line first, then `reason`, then the ask with the start note of
/// the evaluation it starts - when this session owes it now. Every block that
/// holds a first-pass Stop before the ask's own turn (the Response Guard,
/// setup, the capture check, the crowding question) goes through here, so
/// none of them starves the ask, and each Stop asks at most once.
fn with_eval_ask(
    db_path: &Path,
    session_id: &str,
    stop_root: Option<&Path>,
    stop_project: Option<&str>,
    drift_note: Option<&str>,
    no_record: bool,
    reason: String,
) -> String {
    let mut parts: Vec<String> = drift_note.map(str::to_string).into_iter().collect();
    let mut ask: Option<String> = None;
    match stop_eval_decision(db_path, session_id, stop_root, stop_project, drift_note.is_none(), no_record) {
        EvalStop::Ask(text) => ask = Some(text),
        EvalStop::Elsewhere(line) => parts.push(line),
        EvalStop::Quiet => {}
    }
    parts.push(reason);
    parts.extend(ask);
    parts.join("\n\n")
}

/// What a Stop inside an already-held turn says about the evaluation this
/// session owes.
enum Rehold {
    /// Hold the turn again, with this reason.
    Hold(String),
    /// Do not hold, but say this - never a silent release while it is owed.
    Say(String),
}

/// How many times one turn may be held again for the evaluation it owes
/// (`evaluation_after_a_hold`) - each time only after the session did
/// something since the last hold, so even this is never reached by a session
/// that does nothing. Claude Code gives up on a Stop hook after 9 blocks in a
/// row ("overriding and ending turn"); the first Stop's own hold plus these is
/// at most 5, well under that.
const REHOLD_MAX: u32 = 4;

/// Where a session's turn stands for `evaluation_after_a_hold`: the log's
/// tip at its last Stop, and how many times this turn was held again since
/// its first Stop. One entry per session, in a sidecar beside the store.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct TurnMark {
    at_seq: i64,
    holds: u32,
    /// Ids of the evaluation starts whose void notice this session was
    /// already shown: a notice is shown ONCE per start, never on every Stop.
    #[serde(default)]
    announced: Vec<String>,
}

/// How many announced starts a session's mark remembers.
const ANNOUNCED_KEEP: usize = 8;

fn turn_marks_path(db: &Path) -> std::path::PathBuf {
    thor_core::sidecar::beside(db, "eval-turn-marks.json")
}

fn read_turn_marks(db: &Path) -> std::collections::BTreeMap<String, TurnMark> {
    std::fs::read_to_string(turn_marks_path(db)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn write_turn_mark(db: &Path, session_id: &str, mark: TurnMark) -> bool {
    let path = turn_marks_path(db);
    let _lock = serve::store_dir::lock(&serve::store_dir::lock_path_of(&path));
    // A file that cannot be read right now is kept as it is; one that does not parse is set aside.
    let Some(existing) = serve::store_dir::read_json_for_update::<std::collections::BTreeMap<String, TurnMark>>(&path) else {
        return false;
    };
    let mut all = existing.unwrap_or_default();
    all.insert(session_id.to_string(), mark);
    match serde_json::to_string(&all) {
        Ok(text) => serve::store_dir::write(&turn_marks_path(db), text).is_ok(),
        Err(_) => false,
    }
}

/// The marks in the turn mark's `announced` list for the no-project line (said
/// at a session start or at the first prompt) and the one hold at Stop.
const NO_PROJECT_LINE_KEY: &str = "no-project-line";
const NO_PROJECT_HOLD_KEY: &str = "no-project-hold";

/// The no-project line for the first owner prompt of a session in a folder of
/// no project, once per session: `None` when the session's start already said it,
/// when the folder belongs to a project, for a headless session or a subagent, and
/// when nothing can be recorded (a copy, or a session that is not recorded).
fn no_project_prompt_line(
    store: &EventStore,
    db_path: &Path,
    payload: &Value,
    session_id: &str,
    folder_project: Option<&str>,
    no_record: bool,
) -> Option<String> {
    if folder_project.is_some() || no_record || session_kind(payload).headless || payload_is_from_a_subagent(payload) || serve::other_project::ask_is_off(db_path) {
        return None;
    }
    // The welcome of a new owner proposes the folder itself (proposal 3).
    if serve::other_project::first_session_open(store) {
        return None;
    }
    said_once_keyed(db_path, session_id, NO_PROJECT_LINE_KEY, String::new())?;
    let known = serve::other_project::known_folders(store, serve::other_project::KNOWN_FOLDERS_MAX);
    Some(serve::other_project::no_project_line_with(&known))
}

/// The hold at the end of a turn for a conversation in a folder of no project:
/// `Some(reason)` at most once per session, at its first turn end whatever the
/// turn did, and only when the transcript shows no move or prepared conversation yet. The
/// transcript is read only after the folder is known to belong to no project.
fn no_project_stop_hold(db_path: &Path, payload: &Value, session_id: &str, stop_root: Option<&Path>, stop_project: Option<&str>) -> Option<String> {
    // The session's own project (kept after a `cd`) and the folder's both count.
    if stop_project.is_some() || project::resolve_project(stop_root?).is_some() || session_kind(payload).headless || serve::other_project::ask_is_off(db_path) {
        return None;
    }
    let text = std::fs::read_to_string(payload.get("transcript_path")?.as_str()?).ok()?;
    let facts = serve::other_project::transcript_facts(&text);
    if facts.moved_or_prepared || facts.retracted_setup_note {
        return None;
    }
    let store = serve::store_dir::open_existing(db_path).ok()?;
    // The welcome of a new owner proposes the folder itself (proposal 3).
    if serve::other_project::first_session_open(&store) {
        return None;
    }
    let known = serve::other_project::known_folders(&store, serve::other_project::KNOWN_FOLDERS_MAX);
    said_once_keyed(db_path, session_id, NO_PROJECT_HOLD_KEY, serve::other_project::stop_hold_text(&known))
}

/// The key under which a line said once is remembered in the turn mark's
/// `announced` list: it changes when the line changes.
fn said_key(line: &str) -> String {
    format!("said:{}", model::store::machine_block_digest(line).chars().take(16).collect::<String>())
}

/// Says `line` to the session ONCE: `Some(line)` the first time, `None` on every
/// later Stop until the line itself changes (a new report id, a new install
/// time). Field test 14, C5: the same "report is on file but does not count"
/// line went out on 14 Stops in two hours. Remembered in the session's turn
/// mark, beside the void notices.
fn said_once(db_path: &Path, session_id: &str, line: String) -> Option<String> {
    let key = said_key(&line);
    said_once_keyed(db_path, session_id, &key, line)
}

/// `said_once` with the key given: for a line whose words are the same however
/// often it is said, and whose memory is about something else (who owns a step).
fn said_once_keyed(db_path: &Path, session_id: &str, key: &str, line: String) -> Option<String> {
    let key = key.to_string();
    let mut marks = read_turn_marks(db_path);
    let mut mark = marks.remove(session_id).unwrap_or_default();
    if mark.announced.contains(&key) {
        return None;
    }
    mark.announced.push(key);
    let skip = mark.announced.len().saturating_sub(ANNOUNCED_KEEP);
    mark.announced.drain(..skip);
    // "ONCE" NEEDS ITS MEMORY. When the mark cannot be written
    // (a read-only folder, a full disk), nothing remembers that the line was said, and it would come
    // back at the end of every turn; for a line that holds the turn that is a hold without
    // end. A line whose "once" cannot be kept is not said. The memory that cannot be written
    // is said by its own line (`store_dir::cannot_be_written`), which needs no memory.
    write_turn_mark(db_path, session_id, mark).then_some(line)
}

/// A first-pass Stop: the log's tip now, and no hold yet in this turn (what
/// was already announced to the session stays announced).
fn record_turn_mark(db: &Path, session_id: &str) {
    let Ok(store) = serve::store_dir::open_existing(db) else { return };
    let at_seq = store.get_next_seq().map(|n| n - 1).unwrap_or(0);
    let announced = read_turn_marks(db).remove(session_id).map(|m| m.announced).unwrap_or_default();
    write_turn_mark(db, session_id, TurnMark { at_seq, holds: 0, announced });
}

/// Whether `session_id` did anything on the log after `at_seq`: a served
/// item, a verdict or a write of its own (THOR's own records never count).
fn session_did_something_since(store: &EventStore, session_id: &str, at_seq: i64) -> bool {
    store.events_since(at_seq).unwrap_or_default().iter().any(|e| {
        let served_here = e.kind == thor_core::event_store::EventKind::ItemServed && e.session_id == session_id;
        let written = (e.session_id == session_id || e.session_id == "mcp") && !model::store::RESERVED_ACTORS.contains(&e.actor.as_str());
        served_here || written
    })
}

/// THE EVALUATION OWED INSIDE AN ALREADY-HELD TURN.
/// `None`: this session owes no evaluation report now. Otherwise:
/// - its evaluation is open and its report not filed: hold again, saying to
///   file it now (the writes of this turn were just checked at this Stop),
///   with what is still owed;
/// - its newest evaluation of a project was closed as VOID and none is open:
///   the fresh evaluation the void promised starts now when the project is
///   still due here - or one line says which session runs it, or that none is
///   due;
/// - and never a hold when nothing was done since the last one, or after
///   `REHOLD_MAX` holds in this turn: then one line says it is still owed.
fn evaluation_after_a_hold(db_path: &Path, session_id: &str, payload: &Value) -> Option<Rehold> {
    let store = serve::store_dir::open_existing(db_path).ok()?;
    let now = time::now_unix();
    let mut newest: std::collections::BTreeMap<String, model::store::EvaluationStart> = std::collections::BTreeMap::new();
    for start in model::store::evaluation_starts_of_session(&store, session_id) {
        newest.insert(start.frozen.project.clone(), start);
    }
    let open: Vec<&model::store::EvaluationStart> =
        newest.values().filter(|s| model::store::evaluation_still_open(&store, s, now)).collect();
    let void: Vec<&model::store::EvaluationStart> = newest
        .values()
        .filter(|s| s.frozen.is_void() && now - s.frozen.started_unix <= model::store::EVALUATION_OPEN_HOURS * 3600)
        .collect();
    if open.is_empty() && void.is_empty() {
        return None;
    }
    // A transcript THOR cannot read can never carry a filing that counts.
    if serve::eval_filing::session_drifted(db_path, serve::claude_dirs::projects_dir().as_deref(), session_id) {
        return None;
    }
    // No mark: this turn's first Stop was never seen (a session that started
    // before this build). Nothing proves the session did anything since the
    // hold, so this Stop says so and does not hold; the next turn's first
    // Stop records a mark.
    let mark = read_turn_marks(db_path).remove(session_id);
    let tip = store.get_next_seq().map(|n| n - 1).unwrap_or(0);
    let progressed = mark.as_ref().is_some_and(|m| session_did_something_since(&store, session_id, m.at_seq));
    let holds = mark.as_ref().map_or(0, |m| m.holds);
    let may_hold = progressed && holds < REHOLD_MAX;
    let announced = mark.as_ref().map(|m| m.announced.clone()).unwrap_or_default();
    // `announce`: the start whose void notice this answer carries, so no later
    // Stop of the session shows it again.
    let remember = |announce: Option<&str>, holds: u32| {
        let mut announced = announced.clone();
        announced.extend(announce.map(str::to_string));
        let skip = announced.len().saturating_sub(ANNOUNCED_KEEP);
        write_turn_mark(db_path, session_id, TurnMark { at_seq: tip, holds, announced: announced.split_off(skip) });
    };
    let held = |reason: String, announce: Option<&str>| {
        remember(announce, holds + 1);
        Rehold::Hold(reason)
    };
    let quiet = |line: String, announce: Option<&str>| {
        remember(announce, holds);
        Rehold::Say(line)
    };
    if let Some(start) = open.first() {
        let project = &start.frozen.project;
        // A session whose tool server is older than the installed one cannot
        // file a report that counts: no hold for it. Said
        // once per session, like the same line at the first-pass Stop: it used
        // to ride along on every Stop of every held turn.
        if let Some(line) = stale_tool_server_line(session_id, db_path) {
            let key = said_key(&line);
            if announced.contains(&key) {
                return None;
            }
            return Some(quiet(line, Some(&key)));
        }
        if !may_hold {
            return Some(quiet(format!(
                "[THOR] The evaluation of '{project}' ('{}') is still open and its report is not filed. This Stop does not \
                 hold the turn again ({}), so the next turn's first Stop asks for it again - file the report then, with \
                 the THOR tool itself.",
                start.id,
                match (&mark, progressed) {
                    (None, _) => "this turn's first Stop was not seen by this build",
                    (Some(_), true) => "this turn was held for it often enough",
                    (Some(_), false) => "nothing was done since the last hold",
                }
            ), None));
        }
        if !start.frozen.decided() {
            return Some(held(serve::eval_session::resumed_note(&serve::eval_session::with_fired(&store, (*start).clone())), None));
        }
        let judgement = model::store::evaluation_judgement_owed(&store, start, &[]);
        let teeth = model::store::evaluation_frozen_batch_owed(&store, start);
        let crowded = match model::store::evaluation_outranked_owed(&store, start).len() {
            0 => String::new(),
            n => format!(", {n} crowded place(s) still holding more facts than a block shows"),
        };
        let foreign = model::store::frozen_writes_in_window(&store, start, None).foreign_pending.len();
        let foreign = match foreign {
            0 => String::new(),
            n => format!(", {n} write(s) by another session not checked yet"),
        };
        let reread = routine_changed_lines(session_id);
        let report_id = serve::eval_session::free_report_id_now(&store, &start.frozen);
        return Some(held(format!(
            "{reread}[THOR] The evaluation of '{project}' ('{}') is still open and its report is not filed, so this turn is held \
             again. Every verdict and write of this turn was checked at this Stop: file the report NOW, in this turn, \
             with the THOR tool itself - mcp__thor__remember with kind report, project '{project}', tags \
             [\"evaluation-report\"], id {report_id} and your own plain summary as its text. If anything is still \
             owed, the filing names it, one by one; do that and file again. Owed right now: {} judgement item(s) without \
             a verdict or a not-judgeable tag, {} rule(s) of the batch and the A4 list{crowded}{foreign}. Do not tell the owner \
             'next turn': file in this one.",
            start.id,
            judgement.owed.len(),
            teeth.len()
        ), None));
    }
    // The newest evaluation is void: the fresh one its refusal promised.
    let start = void.first()?;
    let shown = announced.contains(&start.id);
    let project = start.frozen.project.clone();
    let why = start.frozen.void.as_ref().map(|v| format!("'{}' was changed at log seq {} ({})", v.id, v.seq, v.door)).unwrap_or_default();
    if !may_hold {
        if shown {
            return None;
        }
        return Some(quiet(format!(
            "[THOR] The evaluation of '{project}' ('{}') was closed as void ({why}). This Stop does not hold the turn again, \
             so the next turn's first Stop starts a fresh one when it is still due.",
            start.id
        ), Some(&start.id)));
    }
    let stop_root: Option<PathBuf> =
        payload.get("cwd").and_then(|v| v.as_str()).map(PathBuf::from).or_else(|| std::env::current_dir().ok());
    let stop_project = serve::project::session_project(db_path, session_id, stop_root.as_deref());
    drop(store);
    match stop_eval_decision(db_path, session_id, stop_root.as_deref(), stop_project.as_deref(), true, false) {
        EvalStop::Ask(text) => Some(held(format!(
            "[THOR] The evaluation of '{project}' ('{}') was closed as void ({why}), so its report could not count. The \
             fresh evaluation it promised starts now - its start note is below.\n\n{text}",
            start.id
        ), Some(&start.id))),
        _ if shown => None,
        EvalStop::Elsewhere(line) => Some(quiet(format!(
            "[THOR] The evaluation of '{project}' ('{}') was closed as void ({why}).\n\n{line}",
            start.id
        ), Some(&start.id))),
        EvalStop::Quiet => Some(quiet(format!(
            "[THOR] The evaluation of '{project}' ('{}') was closed as void ({why}), and no fresh evaluation is due here \
             now - no report is owed by this session for it.",
            start.id
        ), Some(&start.id))),
    }
}

/// THE ROUTINE CHANGED SINCE IT WAS READ: one line
/// per routine file the session read before and that changed since
/// (`serve::attest::routine_reread_lines`), each followed by a blank line -
/// empty when there is none, no routine is installed, or no transcript of the
/// session is found.
fn routine_changed_lines(session_id: &str) -> String {
    let Some(command) = serve::claude_dirs::eval_command_file().filter(|p| p.is_file()) else { return String::new() };
    let root = serve::claude_dirs::projects_dir();
    let Some(transcript) = serve::attest::main_transcript_of(None, root.as_deref(), session_id) else { return String::new() };
    serve::attest::routine_reread_lines(&command, &transcript).into_iter().map(|line| format!("{line}\n\n")).collect()
}

/// A Stop that cannot hold again (`stop_hook_active`) frees the session's lease
/// once the evaluation it was claimed for is no longer open: filed, voided or
/// timed out (the evaluation is the only debt that
/// claims one). Reads only: nothing is released while an evaluation of that
/// project is still open in this session.
fn release_lease_when_paid(db_path: &Path, session_id: &str) {
    let leases = serve::holder::leases(db_path);
    let mine: Vec<&String> = leases.iter().filter(|(_, l)| l.session == session_id).map(|(project, _)| project).collect();
    if mine.is_empty() {
        return;
    }
    let Ok(store) = serve::store_dir::open_existing(db_path) else { return };
    let now = time::now_unix();
    if mine.iter().all(|project| model::store::open_evaluation_start_at(&store, session_id, project, now).is_none()) {
        serve::holder::release(db_path, session_id);
    }
}

/// What the Stop decided about the evaluation.
enum EvalStop {
    /// Hold the turn: the ask, with the start note of the evaluation it
    /// starts.
    Ask(String),
    /// Another session runs the evaluation: one line that rides with the
    /// rest of this Stop, no hold (D12).
    Elsewhere(String),
    Quiet,
}

/// THE STOP'S EVALUATION DECISION. Reads this session's own
/// transcript once (`attest::session_timeline`, bounded to each file's
/// tail), then walks every project the session worked in
/// (`usefulness::projects_of_session`: the folder's own project first),
/// refreshing each project's facts from the log (`update_eval_debt_state`,
/// the one place a valid evaluation resets a clock) and asking
/// `usefulness::stop_decision` whether THIS session is the one to ask. The
/// first project that says so is asked about - one ask per turn - and its
/// evaluation starts in the log; a project whose evaluation runs in another
/// session gives the one line instead. `may_ask` is false while the
/// session's transcript is in a shape THOR cannot read (D14): the facts are
/// still refreshed, nothing is asked.
/// Where a Stop stands: the project it was counted in (the folder's, else
/// the session's last - `project::session_project`) and the folder's own
/// project, if any.
struct EvalStopAt<'a> {
    project: Option<&'a str>,
    folder: Option<&'a str>,
}

/// The Stop's evaluation decision for a main session (`eval_stop_ask`), with
/// the store opened here: `stop_root` is the Stop's folder, `stop_project`
/// the project it was counted in. Asked from two places - the Response
/// Guard's block, which the ask rides with, and the Stop's own
/// turn when the guard had no block - and never twice in one Stop.
fn stop_eval_decision(
    db_path: &Path,
    session_id: &str,
    stop_root: Option<&Path>,
    stop_project: Option<&str>,
    may_ask: bool,
    no_record: bool,
) -> EvalStop {
    // A read-only copy cannot start an evaluation on its own log or file one
    // there. In a session that has the replica connector's tools, its weekly
    // check goes through the connector's queue and the main machine counts it
    // from the copy's attestation, which travels through the same tool
    // (`serve::copy_eval`); in any other session the weekly check stays on the
    // main machine and nothing is held here.
    if serve::store_dir::is_copy(db_path) {
        return copy_eval_stop(db_path, session_id, stop_project, may_ask);
    }
    let Ok(mut store) = serve::store_dir::open_existing(db_path) else { return EvalStop::Quiet };
    // The folder's own answer, for the words only: when the ask is about
    // another project, it says where the session stands.
    let folder_own = stop_root.and_then(project::resolve_project);
    let at = EvalStopAt { project: stop_project, folder: folder_own.as_deref() };
    eval_stop_ask(&mut store, db_path, session_id, at, time::now_unix(), may_ask, no_record)
}

/// The weekly check of a read-only copy at a Stop (`serve::copy_eval::copy_stop`)
/// as the Stop's evaluation decision: an ask holds the turn, a line rides along
/// without holding, and a session with no sign of the connector holds nothing.
fn copy_eval_stop(db_path: &Path, session_id: &str, stop_project: Option<&str>, may_ask: bool) -> EvalStop {
    let root = serve::claude_dirs::projects_dir();
    let stop = serve::copy_eval::copy_stop(
        db_path,
        session_id,
        stop_project,
        root.as_deref(),
        time::now_unix(),
        may_ask,
    );
    match stop {
        serve::copy_eval::CopyStop::Ask(text) => EvalStop::Ask(text),
        serve::copy_eval::CopyStop::Say(line) => EvalStop::Elsewhere(line),
        serve::copy_eval::CopyStop::Quiet => EvalStop::Quiet,
    }
}

fn eval_stop_ask(
    store: &mut EventStore,
    db_path: &Path,
    session_id: &str,
    at: EvalStopAt,
    now: i64,
    may_ask: bool,
    no_record: bool,
) -> EvalStop {
    let folder_project = at.project;
    let debt = usefulness::read_eval_debt_state(db_path);
    // Only work after the oldest evaluation of these projects is counted, so a helper's file
    // that was finished before it is not opened (`attest::session_timeline_since`).
    let since = usefulness::timeline_floor(&debt, session_id, folder_project);
    let timeline = serve::claude_dirs::projects_dir()
        .map(|root| serve::attest::session_timeline_since(&root, session_id, since))
        .unwrap_or_default();
    let candidates = usefulness::projects_of_session(&debt, session_id, folder_project, &serve::attest::projects_in(&timeline));
    let mut elsewhere: Option<String> = None;
    for project in candidates {
        let state = usefulness::update_eval_debt_state(store, db_path, Some(&project), now);
        if !may_ask {
            continue;
        }
        let stop_here = folder_project == Some(project.as_str());
        match usefulness::stop_decision(store, &state, &project, session_id, &usefulness::StopFacts { timeline: &timeline, stop_here, first_stop_is_free: true, now_unix: now, cadence: usefulness::cadence_in(db_path) }) {
            usefulness::StopDecision::Ask(clock) => {
                // A NEW ASK WAITS WHILE THE FIRST TURN ONLY READS (report of
                // A session that typed one prompt and has
                // done nothing but read files is still taking in what it was
                // handed, often a long routine. The ask comes at the next
                // Stop. An evaluation this session already opened is never
                // deferred.
                let open = model::store::open_evaluation_start_at(store, session_id, &project, now).is_some();
                if !open && serve::claude_dirs::projects_dir().is_some_and(|root| serve::attest::first_turn_only_read(&root, session_id)) {
                    continue;
                }
                // A REPORT THIS SESSION FILED WAS REFUSED AS VERSION SKEW and
                // the session has not been restarted since
                // D2): its tool server is still the old build, so a fresh
                // evaluation would end in a second dead report and the hold
                // would leave no other way out. One plain line, no hold.
                // The same for a session that started before the installed tool
                // server was replaced: no dead report is
                // needed first, and no ask is made.
                // Said once per report (or install) and session, then quiet
                // until the line changes.
                if let Some(line) = stale_tool_server_line(session_id, db_path) {
                    elsewhere = elsewhere.or_else(|| said_once(db_path, session_id, line));
                    continue;
                }
                // An older BUILD whose reports still count: said once, as information, with the ask.
                let build_info = tool_server_info_line(session_id, db_path).and_then(|line| said_once(db_path, session_id, line));
                let root = serve::claude_dirs::projects_dir();
                if let Some(line) = serve::eval_filing::skew_awaiting_restart(store, &project, session_id, root.as_deref()) {
                    elsewhere = elsewhere.or_else(|| said_once(db_path, session_id, line));
                    continue;
                }
                // ONE HOLDER PER PROJECT: a session that is not the
                // project's holder is not asked while the holder is active -
                // one line names it instead.
                if let serve::holder::Holder::Other { session, idle_minutes, why } =
                    serve::holder::holder_of(store, db_path, &project, session_id, now)
                {
                    elsewhere.get_or_insert_with(|| serve::holder::holder_line(&project, &session, idle_minutes, why));
                    continue;
                }
                let tip_before_ask = store.cache_fingerprint().ok();
                let reason = evaluation_ask(store, db_path, &project, &clock, at.folder, session_id);
                usefulness::record_eval_debt_asked(db_path, Some(&project), now);
                // The ask is where this evaluation starts: one start record
                // in the log freezes the three lists its report is held to,
                // and the note naming them rides with the ask
                // (`serve::eval_session`). A later turn's ask finds it open
                // and keeps it.
                let started = match no_record {
                    true => None,
                    false => match serve::eval_session::try_start(db_path, store, session_id, &project, "stop-ask") {
                        Ok(started) => {
                            // NOTHING ON ANY LIST: THOR settles it itself, no
                            // ask and no held turn - one plain line instead.
                            if serve::eval_filing::settle_empty_evaluation(store, &started.start).is_some() {
                                usefulness::update_eval_debt_state(store, db_path, Some(&project), now);
                                elsewhere.get_or_insert_with(|| {
                                    format!(
                                        "[THOR] The evaluation of '{project}' had nothing on any list, so THOR filed its report itself. \
                                         Nothing is needed from you."
                                    )
                                });
                                continue;
                            }
                            Some(started)
                        }
                        // Another session started it between the decision and
                        // this start: one line, no hold.
                        Err(serve::eval_session::StartRefused::RunningElsewhere { start, idle_minutes }) => {
                            elsewhere.get_or_insert_with(|| serve::eval_session::running_elsewhere_note(&start, idle_minutes));
                            continue;
                        }
                        // Reading what the owner said is not finished: no
                        // start and no hold at this Stop; the next goes on.
                        Err(serve::eval_session::StartRefused::SaidPending) => {
                            elsewhere.get_or_insert_with(|| {
                                format!(
                                    "[THOR] The evaluation of '{project}' is still reading what you typed; it goes on at the next \
                                     turn end and then starts. Nothing is needed from you."
                                )
                            });
                            continue;
                        }
                        Err(serve::eval_session::StartRefused::Store) => None,
                    },
                };
                // The start wrote its own records: the ask's slow readings stay valid for the
                // next Stop of this held turn (`serve::ask_cache`).
                if let Some(started) = &started {
                    serve::ask_cache::carry_over(db_path, &project, session_id, now, tip_before_ask, &started.start.id);
                }
                if !no_record {
                    serve::holder::claim(db_path, &project, session_id, now);
                }
                // FROM THE SECOND HOLD OF THE SAME OPEN EVALUATION ON, a short form: the whole ask
                // (5 to 6 kB) was repeated at every turn until a report counted. The turn is held
                // all the same; the short text says what is still owed and how to print the rest.
                if let Some(open) = started.as_ref().filter(|s| !s.fresh && state.asked_count >= 1) {
                    let command = serve::eval_session::EVAL_COMMAND_NAME;
                    let since = usefulness::days_ago_words(now, state.first_asked_since_report.unwrap_or(now));
                    return EvalStop::Ask(serve::eval_session::short_ask(store, &open.start, state.asked_count + 1, &since, command));
                }
                let build_info = build_info.map(|line| format!("{line}\n\n")).unwrap_or_default();
                let reason = format!("{build_info}{}{reason}", routine_changed_lines(session_id));
                return EvalStop::Ask(match started {
                    Some(started) => {
                        let ask = serve::eval_session::ask_with_note(&reason, &started.start);
                        serve::thor_changes::with_start_note_part(ask, store, db_path, &project)
                    }
                    None => reason,
                });
            }
            usefulness::StopDecision::Elsewhere(start, idle_minutes) => {
                elsewhere.get_or_insert_with(|| serve::eval_session::running_elsewhere_note(&start, idle_minutes));
            }
            usefulness::StopDecision::Quiet(_) => {}
        }
    }
    elsewhere.map_or(EvalStop::Quiet, EvalStop::Elsewhere)
}

/// How many verdicts the evaluation about to start will hold the report to, and
/// how many items are owed one that it will NOT list
/// 19b: the ask always said "1 item owed a verdict", which no evaluation lists).
/// The evaluation lists what fired in the asked session or in another session
/// of the project (at most the cap). An item owed a verdict that fired in no
/// session of the project, or that did not fit under the cap, is counted
/// store-wide, asked of no report and needs nothing now. The list is computed as the start computes it.
fn verdict_list_words(store: &EventStore, project: &str, session_id: &str) -> String {
    let (_, owed_in_project) = usefulness::judgement_debt_counts(store, Some(project));
    let started_seq = store.get_next_seq().map(|n| n - 1).unwrap_or(0);
    let reachable = model::store::evaluation_judgement_candidates(store, Some(project), session_id, started_seq).ids.len();
    let listed = reachable.min(model::store::judgement_list_cap(reachable));
    let unlisted = owed_in_project.saturating_sub(listed);
    let on_list = match listed {
        0 => "No item is on this evaluation's verdict list (the items that fired in this session or in another session of this project, and owe a verdict)".to_string(),
        n => format!("{n} item(s) will be on this evaluation's verdict list (the items that fired in this session or in another session of this project, and owe a verdict)"),
    };
    match unlisted {
        0 => format!("{on_list}."),
        n => format!(
            "{on_list}. {n} more item(s) of this project owe a verdict but are not on this list (they fired in no session of \
             this project, or did not fit under this evaluation's cap of {}, a quarter of what could be listed, \
             at least {} and at most {}); they hold no report and need nothing from you now.",
            model::store::judgement_list_cap(reachable),
            model::store::EVALUATION_JUDGEMENT_LIST_MIN,
            model::store::EVALUATION_JUDGEMENT_LIST_MAX
        ),
    }
}

/// The reports of `project` on file that do not count, for the top of the
/// ask: the newest first with its reason, then each older
/// dead one, then which report is the last that COUNTS, so a dead report is
/// never taken for a counted one. Empty when every report on file counts.
fn not_counted_words(store: &EventStore, project: &str) -> String {
    const LISTED: usize = 4;
    let (counting, dead) = serve::eval_filing::reports_not_counted(store, project);
    let Some((newest, why)) = dead.first() else { return String::new() };
    let mut out = format!("[THOR] The report '{newest}' is on file but does not count as this project's evaluation: {why}.");
    if dead.len() > 1 {
        let older: Vec<String> =
            dead.iter().skip(1).take(LISTED - 1).map(|(id, why)| format!("'{id}' (on file, did not count: {why})")).collect();
        out.push_str(&format!(" Older ones that do not count either: {}", older.join("; ")));
        match dead.len().saturating_sub(LISTED) {
            0 => out.push('.'),
            more => out.push_str(&format!("; and {more} more.")),
        }
    }
    match counting {
        Some(id) => out.push_str(&format!(" The last report that counts: '{id}'.")),
        None => out.push_str(" No report of this project counts yet."),
    }
    out.push_str(" The evaluation is still owed.\n\n");
    out
}

/// The words of the evaluation ask for `project`, from `clock` (the
/// project's work clock and this session's own minutes). `folder_project` is
/// where the session stands now: when the ask is about ANOTHER project (the
/// ask follows the work, D11), it opens by saying so.
fn evaluation_ask(
    store: &EventStore,
    db_path: &Path,
    project: &str,
    clock: &usefulness::EvalClock,
    folder_project: Option<&str>,
    session_id: &str,
) -> String {
    let current_project = Some(project);
    let work = &clock.work;
    let now = time::now_unix();
    let accrued_minutes = work.accrued_secs / 60;
    let own_minutes = clock.own_minutes;
    let state = usefulness::project_eval_state(db_path, current_project);
    // THE RHYTHM (part G): one evaluation per week per project, daily on Max
    // while rot is found. The ask says which applies, in one plain line.
    let cadence = usefulness::cadence_in(db_path);
    // The two slow readings (what the verdict list will hold, and why the rhythm is daily) are
    // kept while the log has not moved, so a turn held again at the next Stop does not pay for
    // them again (`serve::ask_cache`).
    let open_start = model::store::open_evaluation_start_at(store, session_id, project, now).map(|s| s.id);
    let (owed_words, rot_reason) = serve::ask_cache::readings(
        db_path,
        store,
        project,
        session_id,
        now,
        open_start.as_deref(),
        cadence == usefulness::EvalCadence::WeeklyUnlessRot,
        || verdict_list_words(store, project, session_id),
        || serve::eval_filing::project_rot(store, project),
    );
    // THE ASK FOLLOWS THE WORK (D11): named when the folder is elsewhere.
    let elsewhere = match folder_project {
        Some(folder) if folder == project => String::new(),
        Some(folder) => format!(
            "[THOR] This session worked in project '{project}' since its last evaluation; this folder belongs to '{folder}'. \
             The ask below is about '{project}' - moving to another folder does not move it.\n\n"
        ),
        None => format!(
            "[THOR] This session worked in project '{project}' since its last evaluation; this folder belongs to no \
             project. The ask below is about '{project}'.\n\n"
        ),
    };
    // A REPORT ON FILE THAT DOES NOT COUNT: named first, with the
    // validator's reason, so a session that filed one - through an older
    // binary, a script, or a call its transcript does not hold - learns why
    // it is still asked.
    let not_counted = not_counted_words(store, project);
    // Named when the file is actually there to read - the same location
    // `ops::install::seed_eval_command` writes to, resolved the same way
    // (`claude_dirs::eval_command_file`, the one rule). Otherwise this never claims a file exists that does not: the
    // owner may keep his own routine at a path this cannot guess, or may
    // simply not have run `install` since this feature shipped.
    let path = serve::claude_dirs::eval_command_file();
    let ask = match path {
        Some(p) if p.exists() => {
            format!("read '{}' and do what it says. The owner can type /thor-eval to run it.", p.display())
        }
        // The command names this very store (`--db`, F7), so running it never
        // sets up a second, default memory beside the one this hook reads.
        _ => format!(
            "no evaluation routine is installed at `~/.claude/commands/thor-eval.md` - `{}` writes one there (usable as /thor-eval), or the owner runs their own routine.",
            model::store::install_command_for(Some(db_path))
        ),
    };
    // The project's own clock, when it says more than this session's (B8):
    // every session of the project together, parallel minutes counted once.
    let together = match accrued_minutes > own_minutes {
        true => format!(" (the project, every session together: {accrued_minutes} minute(s) since its last evaluation)"),
        false => String::new(),
    };
    // THE WEEKLY FLOOR (D13): said plainly when it alone made this due.
    let floor = match clock.by_floor {
        true => format!(
            " It was active in the last {days} days and has had no valid evaluation in {days} days, so it is due whatever the \
             work clock says (the weekly floor).",
            days = usefulness::EVAL_FLOOR_DAYS
        ),
        false => String::new(),
    };

    let rot = rot_reason.is_some();
    let mode = usefulness::mode_line_why(cadence, rot_reason.as_deref());
    let quiet_days = usefulness::covers_hours(cadence, rot) / 24;
    // How many times this project has already been asked since its last
    // report, and since when - the count and clock this very ask is about to
    // add one more to (`usefulness::record_eval_debt_asked`, called at the
    // call site once this function returns).
    let first_asked = state.first_asked_since_report.unwrap_or(now);
    let asked_count = state.asked_count + 1;
    let since = match state.last_evaluation_report_id.as_deref() {
        Some(report_id) if state.last_evaluation_seen.is_some() => format!(
            "The last evaluation report ('{report_id}') was filed {}.",
            usefulness::days_ago_words(now, state.last_evaluation_seen.unwrap_or(now))
        ),
        _ if state.last_evaluation_seen.is_none() => format!("This project has not had an evaluation yet (project '{project}')."),
        _ => format!("This project has had no evaluation in the last {quiet_days} day(s) (project '{project}')."),
    };
    format!(
        "{elsewhere}{not_counted}[THOR] {since} {mode}{floor} \
         This session has worked here for {own_minutes} minute(s){together}; \
         {owed_words} It has been asked {asked_count} time(s) - the first \
         {} - with no report filed yet. \
         Run the THOR evaluation before you finish: {ask} \
         A turn cannot end until the evaluation report for this project is filed. After that it is quiet for {quiet_days} day(s).",
        usefulness::days_ago_words(now, first_asked)
    )
}

/// How this session was started, and whether that makes it headless
/// (`session_start::entrypoint_is_headless`). Claude Code names it in
/// `CLAUDE_CODE_ENTRYPOINT`; failing that, in the head of the session's
/// transcript (`"entrypoint":"..."` on every line). Neither found: not
/// headless, so a session of an unknown kind is served exactly as before.
struct SessionKind {
    entrypoint: String,
    from: &'static str,
    headless: bool,
}

/// Whether a person reads this session (`session_start::is_attended`), from the environment Claude
/// Code gave this process.
fn kind_is_attended(kind: &SessionKind) -> bool {
    !diagnose_run() && session_start::is_attended(&kind.entrypoint, std::env::var(session_start::ATTENDED_ENV).ok().as_deref())
}

/// Set when this process is a `hook --diagnose` run: a probe by design (a caller that is not an
/// assistant harness asks whether the hook could look). Such a run writes nothing that counts as
/// evidence of what the owner typed or did: no owner prompt record, no evaluation start, no move of
/// the setting-file record. (`--no-record` writes nothing at all.)
static DIAGNOSE_RUN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn diagnose_run() -> bool {
    DIAGNOSE_RUN.load(std::sync::atomic::Ordering::Relaxed)
}

fn session_kind(payload: &Value) -> SessionKind {
    if let Ok(entrypoint) = std::env::var("CLAUDE_CODE_ENTRYPOINT") {
        if !entrypoint.trim().is_empty() {
            let headless = session_start::entrypoint_is_headless(&entrypoint);
            return SessionKind { entrypoint, from: "env", headless };
        }
    }
    let head = payload.get("transcript_path").and_then(|v| v.as_str()).and_then(|path| {
        use std::io::Read as _;
        let mut bytes = Vec::new();
        std::fs::File::open(path).ok()?.take(65_536).read_to_end(&mut bytes).ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    });
    match head.as_deref().and_then(session_start::entrypoint_in_transcript_head) {
        Some(entrypoint) => {
            let headless = session_start::entrypoint_is_headless(&entrypoint);
            SessionKind { entrypoint, from: "transcript", headless }
        }
        None => SessionKind { entrypoint: String::new(), from: "none", headless: false },
    }
}

/// Which capture-guard mode is live right now, for THIS store
/// (OPTION4-IMPLEMENTATION.md): the one place that does the I/O
/// `capture::resolve_capture_mode` itself deliberately stays free of, so that
/// pure decision rule can be unit-tested without touching a filesystem at
/// all. Reads `guard-capture-mode.json` (explicit override, if present and
/// parseable) and whether a real, usable judge config exists
/// (`judge::default_judge_config_path`/`judge::parse_judge_config`) - the
/// signal `resolve_capture_mode` falls back to inferring from when no
/// explicit mode is set.
fn load_capture_mode(db_path: &Path) -> capture::CaptureMode {
    let mode_text = std::fs::read_to_string(capture::default_mode_config_path(db_path)).ok();
    let judge_configured = std::fs::read_to_string(judge::default_judge_config_path(db_path))
        .ok()
        .and_then(|text| judge::parse_judge_config(&text))
        .is_some();
    capture::resolve_capture_mode(mode_text.as_deref(), judge_configured)
}

/// The judge decides; its fallback (the deterministic rulebook, capped to
/// warn-only - `capture::fallback_decision`) never blocks. Every error - no
/// judge config beside the store, an unreadable/malformed config, a command
/// that cannot be spawned, a run that exceeds its configured timeout, or an
/// answer that does not parse into BLOCK/WARN/ALLOW - falls through to the
/// fallback. See `judge`'s own doc comment and `JUDGE-TRANSPORT.md` for the
/// whole fallback ladder. Only ever called from `capture_stop_check` (Stop)
/// - never from `capture_flag` (UserPromptSubmit), which is the whole point
///   of moving classification here (SPEC: "the judge runs at Stop, never at
///   UserPromptSubmit").
fn classify_capture(db_path: &Path, prompt_text: &str) -> Option<capture::FlagDecision> {
    let judge_config_text = std::fs::read_to_string(judge::default_judge_config_path(db_path)).ok();
    if let Some(config) = judge_config_text.as_deref().and_then(judge::parse_judge_config) {
        if let Some(verdict) = judge::run_judge(&config, prompt_text) {
            return capture::from_judge_verdict(verdict);
        }
    }
    let rulebook_text = std::fs::read_to_string(capture::default_rulebook_path(db_path)).ok();
    capture::fallback_decision(rulebook_text.as_deref(), prompt_text)
}

/// C3 (SPEC-ENFORCEMENT.md 2.3, - see `capture::sink_verdict`'s
/// own doc comment): decide what happens to a write at a mirror sink. Reuses
/// the store `hook_once` already has open for this PreToolUse call (unlike
/// C2, this arm never returns before the store is opened, so there is no
/// separate "read-only, may open its own" concern here). Every failure - no
/// marker, store read failure - falls through to `SinkVerdict::Allow`. NEVER
/// called for a subagent - see the `PreToolUse` arm above and
/// `payload_is_from_a_subagent`'s own doc comment.
fn capture_sink_check(
    store: &thor_core::event_store::EventStore,
    db_path: &Path,
    session_id: &str,
    file_path: Option<&str>,
) -> capture::SinkVerdict {
    // `Off` disables the whole capture guard, C3 included - checked first, no
    // marker file even read (OPTION4-IMPLEMENTATION.md).
    if load_capture_mode(db_path) == capture::CaptureMode::Off {
        return capture::SinkVerdict::Allow;
    }
    let marker_path = capture::default_marker_path(db_path);
    let Ok(marker_text) = std::fs::read_to_string(&marker_path) else { return capture::SinkVerdict::Allow };
    let markers = capture::read_markers(&marker_text);
    let Some(marker) = markers.get(session_id) else { return capture::SinkVerdict::Allow };
    let Ok(events) = store.events_since(marker.seq_at_flag) else { return capture::SinkVerdict::Allow };
    let kinds: Vec<_> = events.into_iter().map(|e| e.kind).collect();
    let paid = capture::debt_paid(&kinds);
    capture::sink_verdict(Some(marker), paid, file_path)
}

/// Write down what the gate just DID.
///
/// This is the measurement that did not exist. Every other
/// part of 2.0 was counted - items, checks, dead anchors, crowding - and the
/// one capability the whole version was built for, refusing a wrong write,
/// had no number at all. Nobody could say how often the gate fired, and
/// nobody could say how often it had something to say and said nothing,
/// which is how a once-per-session stand-down survived from the first day
/// until four independent reviews read the code out loud.
///
/// Opens its OWN handle: the guard holds a read-only store and a refusal
/// must never wait on, or be lost to, a writable one. Fail-silent from top
/// to bottom, for the same reason every sidecar here is - a log that cannot
/// take a measurement must never cost a refusal.
/// `subject` is the id the outcome is filed under: a rule id for a real
/// prohibition (read back out of the wording with `absent_guard::rule_id_of`
/// - for the PreToolUse guards by `serve::guard_verdict`, into
///   `Verdict::rule_id`), or the NAME of a
///   guard when what stood aside was the guard itself rather than any one rule.
///   Head-neutral either way, so neither can ever create or move an item.
///   `actor` is the REAL actor this hook run is stamped with (`hook_once`'s own
///   `actor` argument - "hook" for a normal Claude Code run, whatever
///   `--actor` validated otherwise) - never a hardcoded `"hook"`.
///
/// Why: Piping a hand-built payload into
/// `serve hook --actor probe` produced a real refusal, and the log recorded
/// it with actor `"hook"` anyway - the flag never reached this write. Since a
/// refusal on record newer than a rule's last revision settles that rule
/// (`model::store::teeth_state`), a probe left no trace of being one: any
/// session could settle a heavy rule with a self-built, even one-sided,
/// payload. See `model::store::ASSISTANT_DELIVERY_ACTOR`'s own use in
/// `RefusalRecord` for the other half of the fix - only a refusal actually
/// stamped this way counts as field evidence at all.
///
/// `tool_use_id` is the payload's own id of the tool call the outcome is
/// about. A refusal carries it so the call can be found later in the
/// session's own transcript (`serve::attest::verify_refusal`): without it a
/// refusal can never be checked, and is never counted as field evidence.
fn record_gate(
    db_path: &Path,
    session_id: &str,
    actor: &str,
    refused: bool,
    subject: &str,
    target: &str,
    tool_use_id: Option<&str>,
) {
    let rule_id = subject.to_string();
    if serve::store_dir::is_copy(db_path) {
        deliver::copy_telemetry_gate(db_path, session_id, actor, refused, &rule_id, target, tool_use_id);
        return;
    }
    let Ok(mut store) = serve::store_dir::open_existing(db_path) else { return };
    deliver::record_gate_outcome(&mut store, &deliver::GateOutcome { session_id, lineage_id: session_id, actor, at: &time::now_iso8601(), refused, entity_id: &rule_id, target, tool_use_id });
}


/// The PreToolUse guards' own I/O wrapper. Every decision is made by
/// `serve::guard_verdict::pre_tool` (see that module's own doc comment for
/// the arms, their doctrine and their order); this keeps only what is not a
/// decision:
///
/// - the staleness sidecar (`record_absent_guard_staleness`,
///   `record_command_guard_staleness`), recorded from the SAME candidate pools
///   the decision was made on - never a second fetch - for each arm that got
///   as far as fetching them, whether or not anything is refused. Observation
///   only: it never influences the refusal;
/// - the once-per-session marker, which changes only the WORDING of a refusal
///   (`with_repeat_wording`), never whether it happens;
/// - the refusal's record in the log (`record_gate`), under the rule the
///   refusal names.
///
/// In that order, as when the hook decided these itself: the staleness
/// sidecar stamps its findings with the store's current last seq, and the
/// refusal record is an append to that same store.
///
/// Every failure is silence (`None`), never a block - the same "any error,
/// anywhere, is silence" doctrine every other guard in this file follows.
// Each argument is a different input of one operation, passed as they are by its one call site; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
fn pre_tool_guard_block(
    store: &EventStore,
    db_path: &Path,
    session_id: &str,
    tool_name: &str,
    tool_input: Option<&Value>,
    project: Option<&str>,
    root: Option<&Path>,
    cwd: Option<&Path>,
    actor: &str,
    tool_use_id: Option<&str>,
    owner: Option<serve::absent_guard::OwnerWords>,
    quoted_in: Option<&Value>,
) -> Option<String> {
    let judgement = guard_verdict::pre_tool(store, tool_name, tool_input, project, root, cwd, owner);
    if let Some(file) = &judgement.pools.file {
        record_absent_guard_staleness(store, db_path, &file.location, &file.ranked, &file.file_path, root);
    }
    if let Some(pool) = &judgement.pools.command {
        record_command_guard_staleness(store, db_path, &pool.items, &pool.segments, &pool.command, root);
    }
    let verdict = judgement.verdict?;
    // One record per rule the refusal names: a combined "answer ALL" message
    // names several, and opens with no rule id of its own.
    let rule_ids: Vec<String> = absent_guard::rule_ids_of(&verdict.reason).into_iter().map(str::to_string).collect();
    // A RULE YIELDS WHEN THE OWNER HIMSELF ASKED FOR THE STEP (`serve::owner_asked`): the call
    // carries a whole message of his, behind `owner asked:`, and it is one of the last two he
    // typed. The call goes through and is written down for his list; a rule that needs his
    // go-word never yields this way, and neither does a copy, which records nothing.
    // The same for a call with no room for the quote (a file edit): his words came in a call
    // of their own right before it (`owner_asked::grant`), and this is that call, unchanged.
    let can_yield = !serve::store_dir::is_copy(db_path) && serve::owner_asked::can_yield(store, &rule_ids);
    let call = serve::owner_asked::call_digest(tool_name, quoted_in);
    let now = time::now_unix();
    let words = match can_yield {
        true => owner_asked_words(quoted_in, owner).or_else(|| serve::owner_asked::take_grant(db_path, session_id, &call, now)),
        false => None,
    };
    if let Some(words) = words {
        if let Ok(mut log) = serve::store_dir::open_existing(db_path) {
            for id in &rule_ids {
                serve::owner_asked::record(&mut log, session_id, id, &verdict.target, &words, tool_use_id);
            }
        }
        return None;
    }
    if can_yield {
        serve::owner_asked::remember_refused(db_path, session_id, &call, now);
    }
    let reason = match &verdict.repeat {
        Some(guard_verdict::RepeatKey::File(attempt)) => {
            with_repeat_wording(&absent_guard::default_marker_path(db_path), session_id, attempt, verdict.reason)
        }
        Some(guard_verdict::RepeatKey::Command(attempt)) => {
            with_repeat_wording(&absent_guard::default_command_marker_path(db_path), session_id, attempt, verdict.reason)
        }
        None => verdict.reason,
    };
    for id in &rule_ids {
        record_gate(db_path, session_id, actor, true, id, &verdict.target, tool_use_id);
    }
    Some(reason)
}

/// The owner's message a call quotes behind `owner asked:`, when the quote is a whole message
/// among his last two. `None` in every other case.
fn owner_asked_words(quoted_in: Option<&Value>, owner: Option<serve::absent_guard::OwnerWords>) -> Option<String> {
    let quotes = serve::owner_asked::quotes_in(quoted_in);
    if quotes.is_empty() {
        return None;
    }
    let typed = owner?().ok()?;
    serve::owner_asked::confirmed(&quotes, &typed).map(str::to_string)
}

/// THE OWNER'S OWN WORDS for a rule marked owner-approval: his last
/// two messages of this session - this turn's and the one before - from the
/// session's MAIN transcript (a subagent's payload names its own file, whose
/// "user" lines are the orchestrator's brief, never the owner). `Err` says
/// why they cannot be read; the guard then refuses.
///
/// A message counts only when THOR's own record of what the owner typed
/// (`serve::prompt_record`) holds it too, in the same order as the saved
/// conversation: a line appended to the saved conversation is no go. The
/// messages that survive may be none; the guard then refuses.
fn owner_words_of(db: &Path, payload: &Value, session_id: &str) -> Result<Vec<String>, String> {
    let named = payload.get("transcript_path").and_then(|v| v.as_str()).map(PathBuf::from);
    let root = serve::claude_dirs::projects_dir();
    let path = serve::attest::main_transcript_of(named.as_deref(), root.as_deref(), session_id)
        .ok_or_else(|| format!("no main transcript of session {session_id} was found"))?;
    let saved = serve::attest::owner_messages(&path, 2)?;
    let own_session = payload.get("session_id").and_then(|v| v.as_str()).unwrap_or_default();
    let pairs = saved.into_iter().map(|m| (m, String::new())).collect();
    Ok(serve::prompt_record::confirmed_pairs(db, Some(own_session), pairs).into_iter().map(|(m, _)| m).collect())
}

/// A refusal's wording once its marker has been read: a repeat of an attempt
/// this session already had refused gets `absent_guard::escalated`'s wording,
/// and a first attempt is marked so that its repeat will. Keyed per ATTEMPT
/// (`absent_guard::attempt_key`), never per file or per rule alone.
///
/// THE MARKER NEVER DECIDES WHETHER, ONLY WHAT IT SAYS. the
/// marker was read before any rule was, and an attempt it recognised passed
/// unexamined - the file arm keyed on the file and the command arm on the
/// anchor, so ONE refusal disarmed that rule for the whole session. A repeat
/// is now refused like the first; its text differs only so a caller that
/// reads it learns to stop resending the same thing.
fn with_repeat_wording(marker_path: &Path, session_id: &str, attempt: &str, reason: String) -> String {
    let _lock = serve::store_dir::lock(&serve::store_dir::lock_path_of(marker_path));
    let marker_text = std::fs::read_to_string(marker_path).ok();
    let markers = marker_text.as_deref().map(absent_guard::read_blocked).unwrap_or_default();
    let repeat = absent_guard::already_blocked(&markers, session_id, attempt);
    // A marker file that is there but cannot be parsed is kept, not replaced.
    let readable = marker_text.as_deref().is_none_or(|t| serde_json::from_str::<serde_json::Value>(t).is_ok());
    if !repeat && readable {
        if let Some(text) = absent_guard::mark_blocked_text(marker_text.as_deref(), session_id, attempt) {
            let _ = serve::store_dir::write(marker_path, text);
        }
    }
    if repeat {
        absent_guard::escalated(&reason)
    } else {
        reason
    }
}

/// The staleness sidecar's own I/O wrapper (see `absent_guard::StaleRecord`'s
/// own doc comment for the file's shape): read whatever it already held,
/// fold in every finding from THIS call's own content and location scans,
/// write it back - best effort throughout, exactly like every other marker
/// file in this binary (an unreadable or unwritable sidecar is silence,
/// never a panic and never a reason to change what the caller does). Called
/// for its side effect alone, from `pre_tool_guard_block`, on every call
/// whose file arm fetched its pools - whether or not a block is about to
/// fire - and its result is never inspected by anything that decides one.
///
/// Also stamps every finding it folds in with `now_seq` - the store's own
/// current max seq, the exact computation `capture_flag` already uses for
/// its unrelated `seq_at_flag` - onto `StaleRecord::seq_at_record` (via
/// `record_stale_text`'s own parameter of the same name). This is what lets
/// `stale_guard_stop_check` later answer "has this item been revised or
/// retracted SINCE it was recorded here". A store that will not even report
/// its own next seq is the one failure this best-effort function does not
/// fold into a wrong seq - it skips recording entirely instead, same as any
/// other failure here.
fn record_absent_guard_staleness(
    store: &EventStore,
    db_path: &Path,
    location_candidates: &[serve::live::LiveItem],
    ranked: &[serve::rank::RankedItem],
    file_path: &str,
    root: Option<&Path>,
) {
    let mut findings = absent_guard::stale_in_location(location_candidates, file_path, root);
    findings.extend(absent_guard::stale_in_content(ranked, file_path, root));
    findings.extend(absent_guard::stale_in_dir_content(location_candidates, file_path, root));
    // Every id this pass looked at, so one that has recovered is dropped
    // instead of being reported for the rest of its life.
    let scanned: Vec<String> =
        location_candidates.iter().map(|li| li.id.clone()).chain(ranked.iter().map(|r| r.id.clone())).collect();
    let Ok(next_seq) = store.get_next_seq() else { return };
    let now_seq = next_seq.saturating_sub(1);
    let stale_path = absent_guard::default_stale_path(db_path);
    let existing = std::fs::read_to_string(&stale_path).ok();
    if let Some(text) = absent_guard::record_stale_text(existing.as_deref(), &findings, &scanned, now_seq) {
        let _ = serve::store_dir::write(&stale_path, text);
    }
}


/// The command arm's own staleness I/O wrapper - mirrors
/// `record_absent_guard_staleness` exactly (best effort throughout: an
/// unreadable or unwritable sidecar is silence, never a panic and never a
/// reason to change what the caller does), folding into the SAME
/// `absent-guard-stale.json` sidecar that function already writes
/// (`StaleRecord`/`StaleFinding` are keyed by item id, not by "file" vs
/// "command" - see `absent_guard::stale_in_command`'s own doc comment).
fn record_command_guard_staleness(
    store: &EventStore,
    db_path: &Path,
    command_candidates: &[serve::live::LiveItem],
    segments: &[serve::shell::Segment],
    command: &str,
    root: Option<&Path>,
) {
    let findings = absent_guard::stale_in_command_in(command_candidates, segments, command, root);
    let scanned: Vec<String> = command_candidates.iter().map(|li| li.id.clone()).collect();
    let Ok(next_seq) = store.get_next_seq() else { return };
    let now_seq = next_seq.saturating_sub(1);
    let stale_path = absent_guard::default_stale_path(db_path);
    let existing = std::fs::read_to_string(&stale_path).ok();
    if let Some(text) = absent_guard::record_stale_text(existing.as_deref(), &findings, &scanned, now_seq) {
        let _ = serve::store_dir::write(&stale_path, text);
    }
}

/// The stale-rule guard's own I/O wrapper (see `serve::stale_guard`'s module
/// doc comment for the full doctrine): the THIRD Stop-time check, reached
/// only when neither the Response Guard nor Lane C's capture guard (both
/// above, in `hook_once`'s own Stop arm) had anything to say.
///
/// `Off` (`stale_guard::resolve_mode`) is checked first, the cheapest
/// possible "never blocks anything" - the same shape `capture_stop_check`'s
/// own `Off` check already takes: no marker file, no sidecar, no store,
/// nothing read.
///
/// At most once per session (`stale_guard::already_blocked`/
/// `mark_blocked_text` - its OWN marker file, never `absent_guard`'s, which
/// keys on (session, file) for an unrelated prohibition): once this session
/// has already been told, it is not told again until the NEXT session.
///
/// Settlement is decided per item: for every entry in the stale sidecar,
/// this reads that ONE item's own history (`EventStore::get_events_by_entity`
/// - the same call `model::store::show`/`history` already use), filters it
///   to events after that entry's own `seq_at_record`, and asks
///   `stale_guard::item_settled` (built on the same kind-membership approach
///   `capture::debt_paid` already uses for its own, unrelated debt).
///
/// Every failure - no stale sidecar (nothing has ever gone stale), an
/// unreadable/malformed sidecar or marker, a store that will not open, a
/// per-item history lookup that fails - falls through to `None` (ALLOW),
/// fail-open exactly like every other guard in this file: an entry whose
/// settlement cannot be proven either way is never the reason a turn cannot
/// end silently. A single failed per-item lookup aborts the WHOLE check
/// (via `?`, propagating `None` immediately) rather than guessing for just
/// that one entry - the simplest rule that still never blocks on a doubt.
fn stale_guard_stop_check(
    db_path: &Path,
    session_id: &str,
    actor: &str,
    broken_this_turn: &std::collections::HashSet<String>,
) -> Option<HookOutput> {
    let mode_text = std::fs::read_to_string(stale_guard::default_mode_config_path(db_path)).ok();
    if stale_guard::resolve_mode(mode_text.as_deref()) == stale_guard::Mode::Off {
        return None;
    }

    let marker_path = stale_guard::default_marker_path(db_path);
    let marker_text = std::fs::read_to_string(&marker_path).ok();
    let blocked = marker_text.as_deref().map(stale_guard::read_blocked).unwrap_or_default();
    // The marker is READ here and acted on at the bottom, after the debt is
    // known. It must not return right here, recording a stand-aside before
    // anything had established there was something to withhold - so every
    // Stop after the first nudge logged one, including turns with an empty
    // sidecar and nothing to say, plus a store write per turn. Both reviews
    // caught it: a number that measures silence must not count silence about
    // nothing.
    let already_nudged = stale_guard::already_blocked(&blocked, session_id);

    let stale_text = std::fs::read_to_string(absent_guard::default_stale_path(db_path)).ok()?;
    let mut stale = absent_guard::read_stale(&stale_text);
    // A rule broken during this very turn (`serve::turn_violation`) is a
    // violation, not a rule gone stale: it is answered by undoing the change,
    // never by revising or retracting the rule.
    stale.retain(|id, _| !broken_this_turn.contains(id));
    if stale.is_empty() {
        return None;
    }

    let store = serve::store_dir::open_existing(db_path).ok()?;
    let mut settled_ids = std::collections::HashSet::new();
    for (id, record) in &stale {
        let events = store.get_events_by_entity(id).ok()?;
        let kinds: Vec<_> =
            events.into_iter().filter(|e| e.seq > record.seq_at_record).map(|e| e.kind).collect();
        if stale_guard::item_settled(&kinds) {
            settled_ids.insert(id.clone());
        }
    }

    let remaining = stale_guard::outstanding(&stale, &settled_ids);
    if remaining.is_empty() {
        return None;
    }
    // A rule that already held the turn in two other conversations, unchanged since,
    // is left alone (listed in doctor and for the weekly check); it holds again only
    // once the rule changes.
    let held_path = stale_guard::default_held_path(db_path);
    let held_text = std::fs::read_to_string(&held_path).ok();
    let held = held_text.as_deref().map(stale_guard::read_held).unwrap_or_default();
    let rule_seqs: std::collections::HashMap<String, i64> = remaining
        .iter()
        .map(|e| {
            (e.id.clone(), stale_guard::rule_version(&store, &e.id))
        })
        .collect();
    let (remaining, _left_alone) = stale_guard::split_by_holds(remaining, &held, &rule_seqs, session_id);
    if remaining.is_empty() {
        return None;
    }

    // NOW it is true: there is outstanding rot, and this session has already
    // been told once. This is the one place left in the binary that has
    // something to say and chooses not to say it, which is correct for a
    // maintenance nudge - one that blocked every turn would be routed around
    // within a day - and it is the exact shape that hid a broken gate for the
    // whole of 2.0, so it is counted. Filed under the guard's own name rather
    // than a rule id, because what stands aside is the guard, not one rule.
    if already_nudged {
        record_gate(db_path, session_id, actor, false, "stale-guard", "stop", None);
        return None;
    }

    let reason = stale_guard::block_message(&remaining);
    if let Some(text) = stale_guard::mark_blocked_text(marker_text.as_deref(), session_id) {
        let _ = serve::store_dir::write(&marker_path, text);
    }
    let still_stale: std::collections::HashSet<String> = stale.keys().cloned().collect();
    if let Some(text) = stale_guard::record_holds(held_text.as_deref(), &remaining, &rule_seqs, &still_stale, session_id) {
        let _ = serve::store_dir::write(&held_path, text);
    }

    Some(HookOutput::Decision(serde_json::json!({
        "decision": "block",
        "reason": reason,
    })))
}

/// The first shell command of a turn: remember which forbidden-text checks
/// already fail (`serve::turn_violation`), once per turn. Best effort, silent
/// on any failure.
fn turn_violation_snapshot(
    store: &EventStore,
    db_path: &Path,
    session_id: &str,
    cwd: Option<&Path>,
    folder_project: Option<&str>,
    session_project: Option<&str>,
) {
    if serve::turn_violation::has_snapshot(db_path, session_id) {
        return;
    }
    let Some(root) = project::guard_root(store, cwd, folder_project, session_project) else { return };
    let items = serve::turn_violation::rules(db_path, store);
    serve::turn_violation::snapshot(db_path, session_id, &items, session_project, &root, time::now_unix());
}

/// The turn end's half of `serve::turn_violation`, with the log record for a
/// violation THOR stops holding after the cap (so doctor can count it). Fail
/// open: no store, no root or no snapshot is an empty answer.
fn turn_violation_stop_check(
    db_path: &Path,
    session_id: &str,
    actor: &str,
    cwd: Option<&Path>,
    session_project: Option<&str>,
) -> serve::turn_violation::Found {
    // A turn that ran no shell command has no snapshot: nothing is read or checked.
    // A violation held at an earlier Stop is asked about again at the next one, snapshot or not.
    if !serve::turn_violation::has_snapshot(db_path, session_id) && !serve::turn_violation::has_open_violation(db_path, session_id) {
        return Default::default();
    }
    let Ok(store) = serve::store_dir::open_existing(db_path) else { return Default::default() };
    let folder_project = cwd.and_then(project::resolve_project);
    let Some(root) = project::guard_root(&store, cwd, folder_project.as_deref(), session_project) else { return Default::default() };
    let items = serve::turn_violation::rules(db_path, &store);
    drop(store);
    let found = serve::turn_violation::stop_check(db_path, session_id, &items, session_project, &root);
    for id in &found.stood_aside {
        record_gate(db_path, session_id, actor, false, &format!("turn-violation:{id}"), "stop", None);
    }
    found
}

// ---------------------------------------------------- the Remember moment

/// This memory's own "write a fact" tool names - mirror `mcp::Mcp::remember`
/// and `mcp::Mcp::revise` (`mcp/src/lib.rs`), the two `#[tool]` methods that
/// call `model::store::declare`/`model::store::revise`. Named constants,
/// never inline literals, because the crate dependency between the two only
/// runs ONE way (mcp depends on serve, never the reverse - `mcp/Cargo.toml`),
/// so the compiler has no way to catch either string drifting out of sync
/// with the method it names; a rename of either `#[tool]` fn in
/// `mcp/src/lib.rs` must be echoed here by hand.
const MCP_REMEMBER_TOOL: &str = "remember"; // mirrors mcp::Mcp::remember
const MCP_REVISE_TOOL: &str = "revise"; // mirrors mcp::Mcp::revise

/// The file or folder a Grep or Glob call searches, when it names one: those
/// two tools carry it in `path`, never in the `file_path` Read, Write and Edit
/// carry - so until this existed no search ever fired a rule anchored at the
/// place it searched (no shape of either did). Used ONLY
/// for the informing surface: it is never handed to a guard, so a search is
/// never refused, whatever is anchored there. `None` for every other tool, and
/// for a search that names no path (the session's own directory).
fn searched_path<'a>(tool_name: &str, tool_input: Option<&'a Value>) -> Option<&'a str> {
    if !matches!(tool_name, "Grep" | "Glob") {
        return None;
    }
    tool_input?.get("path")?.as_str().map(str::trim).filter(|p| !p.is_empty())
}

/// The tool-name half of a namespaced MCP tool call. Claude Code calls an MCP
/// tool as `mcp__<server-name>__<tool-name>` - the server-name half is
/// whatever the user's own Claude Code config happens to call the server
/// (already renamed once in this project's own history), so matching the
/// FULL string would silently stop working the next time it is renamed
/// again, and this binary has no way to keep a literal server name in sync
/// with a config file it never reads. Only the part after the LAST double
/// underscore is compared. A tool name with no double underscore at all (an
/// ordinary built-in tool - "Write", "Bash", ...) has nothing to strip, so
/// the whole name comes back unchanged; it will simply never equal
/// `MCP_REMEMBER_TOOL`/`MCP_REVISE_TOOL`.
fn mcp_tool_suffix(tool_name: &str) -> &str {
    tool_name.rsplit_once("__").map_or(tool_name, |(_, suffix)| suffix)
}

/// Whether this tool call is this memory's own `remember` or `revise` - the
/// moment of WRITING or CORRECTING a fact. Nothing else derives
/// `intent::Action::Remember` (see `intent`'s own closed vocabulary doc
/// comment - `from_command`/`from_path`/`from_draft` none of them produce
/// it), so this is the ONLY place that moment can ever fire from.
fn is_remember_moment(tool_name: &str) -> bool {
    let suffix = mcp_tool_suffix(tool_name);
    suffix == MCP_REMEMBER_TOOL || suffix == MCP_REVISE_TOOL
}

#[cfg(test)]
mod decay_notice_tests {
    use super::*;
    use model::item::{Binding, Check, Item, Kind, TargetKind};

    /// A checkout the way `project::resolve_project` recognises one, holding
    /// one file, plus a store on disk beside it.
    fn checkout(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(name);
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join("guarded.rs"), "fn kept() {}\n").unwrap();
        (dir, root)
    }

    fn rule_with_check(store: &mut EventStore, id: &str, project: &str, literal: &str) {
        let item = Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("guarded.rs still says {literal}"),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: "guarded.rs".to_string() }],
            severity: None,
            project: Some(project.to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("the file stops saying it".to_string()),
            check: Some(Check::Contains { path: "guarded.rs".to_string(), literal: literal.to_string() }),
        };
        model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
    }

    /// Why: and it is a mechanism defect rather than a
    /// bug. This scan is the only thing that looks at EVERY fact of a
    /// project, including ones whose file nobody touched all session. It used
    /// to print a count and stop there, while the two Stop-time guards that
    /// actually make somebody act only ever saw files written during the
    /// turn. So the thing that could find rot could not ask, and the things
    /// that ask could not see it - which is why a session only worked on
    /// staleness when the owner raised it himself. Recording into the same
    /// sidecar `serve::stale_guard` already reads is what turns the finding
    /// into a question.
    #[test]
    fn a_proof_that_comes_out_false_is_handed_to_the_stop_guard() {
        let (dir, root) = checkout("Some-Project");
        let db = dir.path().join("thor.db");
        let mut store = EventStore::new(&db).unwrap();
        rule_with_check(&mut store, "gone-literal", "Some-Project", "fn vanished()");

        let notice = decay_notice(&store, &db, Some(&root));
        assert!(notice.is_some(), "a false proof must still produce the owner's line");

        let sidecar = serve::absent_guard::default_stale_path(&db);
        let text = std::fs::read_to_string(&sidecar).expect("the finding must be recorded, not just counted");
        assert!(text.contains("gone-literal"), "the item has to be nameable at Stop: {text}");
    }

    /// The other half: a proof that HOLDS says nothing at all. A scan that
    /// recorded every fact it looked at would hand the Stop guard a backlog
    /// of non-problems, and a guard that cries wolf gets bypassed.
    #[test]
    fn a_proof_that_holds_is_never_recorded() {
        let (dir, root) = checkout("Some-Project");
        let db = dir.path().join("thor.db");
        let mut store = EventStore::new(&db).unwrap();
        rule_with_check(&mut store, "still-true", "Some-Project", "fn kept()");

        assert!(decay_notice(&store, &db, Some(&root)).is_none(), "nothing is wrong, so nothing is said");
        assert!(
            !serve::absent_guard::default_stale_path(&db).exists(),
            "a healthy store must not grow a staleness sidecar out of nowhere"
        );
    }

    /// A rule anchored at a path, with no check, so only the dead-anchor count
    /// can ever see it.
    fn anchored_rule(store: &mut EventStore, id: &str, project: &str, path: &str, tags: Vec<String>) {
        let item = Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("guards {path}"),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: path.to_string() }],
            severity: None,
            project: Some(project.to_string()),
            tags,
            expires: None,
            key: None,
            falsifier: Some("the guarded file stops mattering".to_string()),
            check: None,
        };
        model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
    }

    /// Why: Two rules anchored at
    /// the gitignored `firmware/src/secrets.h` carry the `deliberate-anchor`
    /// tag: the file is SUPPOSED to be absent, the anchor is there so the rule
    /// fires the moment someone touches it. Doctor's decay line skips them,
    /// but this session-start line did not, so every session in that project
    /// was told "2 anchor(s) point at a file that is not there" while doctor
    /// said "decay: none".
    #[test]
    fn a_deliberately_dead_anchor_is_not_decay() {
        let (dir, root) = checkout("Some-Project");
        let db = dir.path().join("thor.db");
        let mut store = EventStore::new(&db).unwrap();
        anchored_rule(
            &mut store,
            "ignored-secrets",
            "Some-Project",
            "firmware/src/secrets.h",
            vec![model::store::DELIBERATE_ANCHOR_TAG.to_string()],
        );

        assert!(decay_notice(&store, &db, Some(&root)).is_none(), "a deliberate anchor must never read as rot");
    }

    /// The other half: the SAME dead anchor without the tag is real decay and
    /// must still be counted, exactly once.
    #[test]
    fn an_untagged_dead_anchor_still_counts_once() {
        let (dir, root) = checkout("Some-Project");
        let db = dir.path().join("thor.db");
        let mut store = EventStore::new(&db).unwrap();
        anchored_rule(&mut store, "moved-file", "Some-Project", "firmware/src/secrets.h", vec![]);

        let notice = decay_notice(&store, &db, Some(&root)).expect("an untagged dead anchor is decay");
        assert!(notice.contains("Some-Project: 1 note(s) point at a file that has moved or gone"), "{notice}");
    }

    /// Why: doctor's decay line counts a dead DIRECTORY
    /// anchor as well as a dead file anchor; this
    /// session-start line counted only files, so a project whose directory
    /// had gone was told nothing while doctor said it was rotten. An anchor
    /// at a directory that still exists is not decay, and the deliberate-
    /// anchor tag skips a Dir anchor the same way it skips a Path one.
    #[test]
    fn a_dead_directory_anchor_counts_like_a_dead_file() {
        let (dir, root) = checkout("Some-Project");
        std::fs::create_dir_all(root.join("fleet").join("kept")).unwrap();
        let db = dir.path().join("thor.db");
        let mut store = EventStore::new(&db).unwrap();
        let dir_rule = |id: &str, value: &str, tags: Vec<String>| Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("guards the {value} tree"),
            bindings: vec![Binding::Target { kind: TargetKind::Dir, value: value.to_string() }],
            severity: None,
            project: Some("Some-Project".to_string()),
            tags,
            expires: None,
            key: None,
            falsifier: Some("the directory stops mattering".to_string()),
            check: None,
        };
        model::store::declare(&mut store, "t", "t", "t", &dir_rule("kept-dir", "fleet/kept", vec![])).unwrap();
        assert!(decay_notice(&store, &db, Some(&root)).is_none(), "a directory that exists is not decay");

        let tagged = vec![model::store::DELIBERATE_ANCHOR_TAG.to_string()];
        model::store::declare(&mut store, "t", "t", "t", &dir_rule("ignored-dir", "fleet/ignored", tagged)).unwrap();
        assert!(decay_notice(&store, &db, Some(&root)).is_none(), "a deliberate Dir anchor is skipped like a Path one");

        model::store::declare(&mut store, "t", "t", "t", &dir_rule("gone-dir", "fleet/gone", vec![])).unwrap();
        let notice = decay_notice(&store, &db, Some(&root)).expect("a dead Dir anchor is decay");
        assert!(notice.contains("Some-Project: 1 note(s)"), "{notice}");
    }

    /// Scope: another project's dead anchor, under the same checkouts folder,
    /// never counts toward this session's project - and this project's own
    /// dead anchor still does.
    #[test]
    fn another_projects_dead_anchor_is_not_counted() {
        let (dir, root) = checkout("Project-A");
        let db = dir.path().join("thor.db");
        let mut store = EventStore::new(&db).unwrap();
        anchored_rule(&mut store, "b-gone", "Project-B", "fleet/web/app.js", vec![]);
        assert!(decay_notice(&store, &db, Some(&root)).is_none(), "project B's rot is not project A's");

        anchored_rule(&mut store, "a-gone", "Project-A", "fleet/web/app.js", vec![]);
        let notice = decay_notice(&store, &db, Some(&root)).expect("A's own dead anchor must count");
        assert!(notice.contains("Project-A: 1 note(s)"), "{notice}");
    }
}

#[cfg(test)]
mod setup_debt_tests {
    use super::*;
    use model::item::{Binding, Item, Kind};

    /// The same shape `ops::install::working_contract` seeds the real note
    /// as - not imported from there (`serve` sits under `ops` in the
    /// workspace graph, never the other way round), so this is written out
    /// by hand, but it has to be the identical text: it is what proves this
    /// specific text passes the gate with no literal for ground 11 to catch.
    fn setup_note() -> Item {
        Item {
            id: model::store::SETUP_NOTE_ID.to_string(),
            kind: Kind::Rule,
            text: "walk the owner through setup once, then retract this note".to_string(),
            bindings: vec![Binding::Always],
            severity: None,
            project: None,
            tags: vec!["working-contract".to_string()],
            expires: None,
            key: None,
            falsifier: Some("this note is still served after the owner already answered".to_string()),
            check: None,
        }
    }

    /// No project on purpose, not just a leftover default: a real first
    /// session writes this on a store that has never named one yet, and
    /// `model::gate::declare`'s own ground 21 carries an exemption for this
    /// exact id so that write still lands - see that ground's doc comment.
    /// A `Some("test-project")` here would prove nothing about the defect
    /// this fixture exists to close.
    fn owner_setup_answers() -> Item {
        Item {
            id: model::store::OWNER_SETUP_ANSWERS_ID.to_string(),
            kind: Kind::Report,
            text: "reply length: short. language: Dutch. lanes: work only.".to_string(),
            bindings: vec![],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        }
    }

    /// Why: until now the only thing asking a first
    /// session to walk the owner through setup was the note's own prose.
    #[test]
    fn the_debt_appears_while_the_note_is_live() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        model::store::declare(&mut store, "s", "l", "a", &setup_note()).unwrap();

        let reason = setup_debt(&store).expect("the note is live, so this must hold the turn");
        assert!(reason.contains("First session with a new owner"), "{reason}");
        assert!(reason.contains(model::store::OWNER_SETUP_ANSWERS_ID), "{reason}");
        assert!(reason.contains(model::store::SETUP_NOTE_ID), "{reason}");
        assert!(reason.to_lowercase().contains("does not want"), "{reason}");
    }

    /// Why: (zero-touch install): the session
    /// that holds this debt is the first one AFTER the restart, and it is
    /// usually a fresh agent that never read AGENTS.md. A message that only
    /// points at a page it cannot open leaves that agent asking the person
    /// questions they never signed up for, or stuck. The reminder itself must
    /// carry the defaults and say they apply without waiting.
    #[test]
    fn the_debt_carries_the_defaults_so_a_session_without_the_page_can_finish() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        model::store::declare(&mut store, "s", "l", "a", &setup_note()).unwrap();

        let reason = setup_debt(&store).expect("the note is live, so this must hold the turn");
        let lowered = reason.to_lowercase();
        for part in ["defaults", "first-session-questions", "replies", "language", "starting notes", "without waiting", "by number"] {
            assert!(lowered.contains(part), "the setup reminder never mentions '{part}': {reason}");
        }
    }

    /// Once the answers are on record and the note is retracted through the
    /// real gate (`model::store::retract`, refused otherwise - see
    /// `model::gate::retract`), this falls silent on its own: it only ever
    /// asks whether the note is still live.
    #[test]
    fn the_debt_is_silent_once_the_note_is_retracted() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        model::store::declare(&mut store, "s", "l", "a", &setup_note()).unwrap();
        model::store::declare(&mut store, "s", "l", "a", &owner_setup_answers()).unwrap();
        model::store::retract(&mut store, "s", "l", "a", model::store::SETUP_NOTE_ID, "owner walked through setup", None)
            .expect("the gate must accept this retract once the answers are on record");

        assert!(setup_debt(&store).is_none(), "a retracted note must never hold the turn again");
    }

    /// An old store, or one where setup was long ago finished and the note
    /// was never even seeded into this particular install: nothing to ask.
    #[test]
    fn a_store_that_never_had_the_note_is_unaffected() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = EventStore::new(&db).unwrap();

        assert!(setup_debt(&store).is_none());
    }
}

#[cfg(test)]
mod crowding_debt_tests {
    use super::*;
    use model::item::{Binding, Item, Kind};

    /// A crowded pool to write into: MAX_ITEMS items of equal weight already
    /// claiming one moment, so the next arrival gets the note rather than a
    /// refusal (a refusal needs HEAVIER rivals - see `model::store::capacity`).
    fn crowd_a_moment(store: &mut EventStore, project: &str) {
        const DISTINCT: [&str; 5] = [
            "a webhook retry backs off before it gives up entirely",
            "the estimator rounds a quote up to whole cents",
            "a spool label carries the batch it came from",
            "the scheduler skips a printer that is on hold",
            "an invoice number never restarts inside a year",
        ];
        for i in 0..model::item::MAX_ITEMS {
            let item = Item {
                id: format!("holder-{i}"),
                kind: Kind::Rule,
                text: DISTINCT[i % DISTINCT.len()].to_string(),
                bindings: vec![Binding::Moment(intent::Action::Deploy)],
                severity: None,
                project: Some(project.to_string()),
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some(format!("holder {i} turns out not to matter")),
                check: None,
            };
            model::store::declare(store, "earlier", "earlier", "t", &item).expect("fixture must store");
        }
    }

    fn crowded_newcomer(id: &str, project: &str) -> Item {
        Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: "a shipment label is printed once and never reprinted silently".to_string(),
            bindings: vec![Binding::Moment(intent::Action::Deploy)],
            severity: None,
            project: Some(project.to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a label is reprinted without anyone noticing".to_string()),
            check: None,
        }
    }

    /// A crowded PATH pool: `MAX_ITEMS` items of equal weight claiming one
    /// file, whose texts share no words with the path, so closeness separates
    /// none of them from each other.
    fn crowd_a_path(store: &mut EventStore, project: &str) {
        const DISTINCT: [&str; 5] = [
            "a webhook retry backs off before it gives up entirely",
            "the estimator rounds a quote up to whole cents",
            "a spool label carries the batch it came from",
            "the scheduler skips a printer that is on hold",
            "an invoice number never restarts inside a year",
        ];
        for i in 0..model::item::MAX_ITEMS {
            let item = Item {
                id: format!("pathholder-{i}"),
                kind: Kind::Rule,
                text: DISTINCT[i % DISTINCT.len()].to_string(),
                bindings: vec![Binding::Target {
                    kind: model::item::TargetKind::Path,
                    value: "server/app.js".to_string(),
                }],
                severity: None,
                project: Some(project.to_string()),
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some(format!("path holder {i} turns out not to matter")),
                check: None,
            };
            model::store::declare(store, "earlier", "earlier", "t", &item).expect("fixture must store");
        }
    }

    fn path_newcomer(id: &str, project: &str, text: &str) -> Item {
        Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: text.to_string(),
            bindings: vec![Binding::Target {
                kind: model::item::TargetKind::Path,
                value: "server/app.js".to_string(),
            }],
            severity: None,
            project: Some(project.to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("this newcomer turns out not to matter".to_string()),
            check: None,
        }
    }

    /// Why: `capacity` must not count only rivals of the
    /// same weight or heavier and call the pool full - correct as a
    /// deliberately pessimistic WRITE-time warning, wrong as the debt's
    /// verdict, because equal weight outranks nothing and closeness settles
    /// those ties at serve time. on a fact that had just
    /// been folded INTO the shown four and was still asked about every turn,
    /// with the `crowded-on-purpose` tag as the only offered exit - so
    /// answering it honestly meant recording a decision that was false.
    ///
    /// WRITTEN DIRECTLY TO THE LOG, NOT THROUGH `declare`, since a crowding
    /// tightening made 2026-09: a fresh declare onto a Path anchor already
    /// holding `MAX_ITEMS` rivals is now refused outright regardless of
    /// weight (`model::store::full_reliable_anchor`), so this exact shape -
    /// a fifth equal-weight rival sharing one Path - can no longer arise from
    /// a normal write; `model::store::tests::
    /// a_fifth_equal_weight_fact_on_a_full_path_anchor_is_refused` is that
    /// proof. It can still arise in a store written before that rule existed,
    /// or synced from a client that predates it, and `crowding_debt` has to
    /// read whatever such a store actually holds correctly regardless of how
    /// it got there - which is the one thing this test is still about.
    #[test]
    fn a_crowded_estimate_settles_itself_when_the_item_really_reaches_the_block() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_path(&mut store, "p");
        record_session_watermark(&db, "now");
        // Same weight and same pool, so the estimate still calls it full - but
        // its text shares words with the path, which is what wins the tie.
        let mine = path_newcomer("mine", "p", "the server app entry point stays free of route handlers");
        // Checked BEFORE `mine` exists anywhere in the store: `capacity` never
        // refuses a binding an item already stood on (see `full_reliable_
        // anchor`'s own doc comment), so asking after the direct append below
        // would find `mine`'s own live entry already holding this exact
        // binding and wrongly read as a harmless revise-in-place.
        assert!(
            matches!(model::store::capacity(&store, &mine), Ok(model::store::Capacity::Full(_))),
            "fixture sanity: the write-time estimate must still call this pool full"
        );
        let body = serde_json::to_string(&mine).unwrap();
        store
            .append_event(
                "legacy",
                "mine",
                "migration",
                thor_core::event_store::EventKind::FactCreated,
                "mine",
                None,
                &body,
            )
            .unwrap();

        assert!(
            crowding_debt(&store, &db, "now", None).is_none(),
            "an item the real ranker does show must not be asked about as though it were invisible"
        );
    }

    /// The new half: going forward, this exact shape is refused at the door
    /// instead of quietly landing and waiting for the Stop-hook to notice.
    #[test]
    fn a_fifth_equal_weight_path_write_is_now_refused_before_it_ever_reaches_the_debt() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_path(&mut store, "p");
        record_session_watermark(&db, "now");
        let mine = path_newcomer("mine", "p", "the server app entry point stays free of route handlers");

        let err = model::store::declare(&mut store, "mcp", "mcp", "t", &mine)
            .expect_err("a fifth rival on a full Path anchor is refused, not merely noted");
        assert!(format!("{err}").contains("pathholder-0"), "{err}");
        assert!(
            crowding_debt(&store, &db, "now", None).is_none(),
            "the refused write never landed, so this session owes no debt for it"
        );
    }

    /// AND HERE IS WHY THAT IS SAFE RATHER THAN A QUIET
    /// LOSS OF COVERAGE. This test stands for "an item that really
    /// cannot appear still holds the turn", proven with a DIRECTORY binding
    /// as the one fixture its own author could find for "the estimate calls
    /// it crowded and the real ranker agrees it is unreachable" - a plain
    /// crowded PATH pool does not do it (recency lets an equal-weight
    /// newcomer win, per `a_crowded_estimate_settles_itself_when_the_item_
    /// really_reaches_the_block` above), and the test's own doc comment said
    /// so: "a Dir binding reaches no automatic surface at all... so here the
    /// estimate and the ranker agree, and the debt is owed".
    ///
    /// That premise is the exact misconception Fix 1 (`Capacity::Broad`,
    /// Closes: a directory anchor has reached the files inside
    /// it (`normalize::target_matches`), so an all-directory
    /// item is not the unreachable case this test needed - it is BROAD, and
    /// `crowding_debt` now never asks `reaches_a_block` about one at all (see
    /// `Capacity::Broad`'s own doc comment for the measured case: `serve why
    /// --file` on a file under the exact same kind of anchor answered "1
    /// item(s) apply"). Keeping this test would mean asserting the bug.
    ///
    /// `a_directory_only_item_written_this_session_produces_no_crowding_debt`
    /// above proves the corrected behaviour for the identical fixture shape.
    /// No other construction for "estimate says Crowded, ranker says never
    /// reachable" is known to this suite; `reaches_a_block` stays exercised
    /// by every test around it that proves the estimate and the ranker CAN
    /// disagree the other way (a crowded estimate that the ranker does show).
    ///
    /// THE LAZINESS THIS REMOVES. The write response already said "this may
    /// well never be shown there". Across two real sessions that note was
    /// reported and then left alone, and the fact stayed invisible. A
    /// maintenance step that depends on remembering works exactly as often as
    /// people feel like it, which is the same defect the useful-mark had.
    #[test]
    fn a_fact_written_onto_a_full_place_holds_the_turn() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        // What SessionStart does: mark where the log stood when we began.
        record_session_watermark(&db, "now");
        model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();

        let asked = crowding_debt(&store, &db, "now", None).expect("a crowded write must hold the turn");
        assert!(asked.contains("mine"), "{asked}");
        assert!(asked.contains("(2) fold it"), "it must say what to do, not just that something is wrong: {asked}");
        assert!(asked.contains("holder-0"), "it names the notes on the place: {asked}");
        assert!(asked.chars().count() <= 700, "it stays short: {} chars", asked.chars().count());
    }

    /// the install ran `serve retest --all --apply` from
    /// inside a Claude session. Its revisions (actor and session id "retest")
    /// landed above that session's watermark, so every Stop named one of them
    /// as "stored this session". A write by THOR's own machine is never the
    /// session's debt, whoever ran the command.
    #[test]
    fn a_retest_write_onto_a_full_place_is_never_this_sessions_debt() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        for actor in model::store::RESERVED_ACTORS {
            let id = format!("retested-by-{actor}");
            let body = serde_json::to_string(&crowded_newcomer(&id, "p")).unwrap();
            store
                .append_event(
                    "retest",
                    "retest",
                    actor,
                    thor_core::event_store::EventKind::FactRevised,
                    &id,
                    None,
                    &body,
                )
                .unwrap();
        }
        assert!(
            crowding_debt(&store, &db, "now", None).is_none(),
            "a write by one of THOR's own actors is not this session's"
        );
        // Fixture sanity: the same item written by the session itself holds.
        let mut mine = crowded_newcomer("mine", "p");
        mine.text = "a quote never ships before the spool is counted twice".to_string();
        model::store::declare(&mut store, "now", "now", "t", &mine).unwrap();
        let asked = crowding_debt(&store, &db, "now", None).expect("a real session write must still hold");
        assert!(asked.contains("mine"), "{asked}");
        assert!(!asked.contains("retested"), "{asked}");
    }

    /// A write stamped with another real session's id is that session's, even
    /// though it landed above this session's watermark.
    #[test]
    fn another_sessions_stamped_write_is_not_this_sessions_debt() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        model::store::declare(&mut store, "other-session", "other-session", "mcp", &crowded_newcomer("theirs", "p")).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_none(), "another session's write is not ours");
    }

    /// A write stamped with this session's own id still holds the turn.
    #[test]
    fn a_write_stamped_with_this_sessions_own_id_holds_the_turn() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        model::store::declare(&mut store, "now", "now", "mcp", &crowded_newcomer("mine", "p")).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_some());
    }

    /// It asks about what YOU made, never about somebody else's backlog. A
    /// session that wrote nothing crowded ends silently.
    #[test]
    fn an_earlier_sessions_crowded_fact_is_never_this_sessions_debt() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        // Written BEFORE this session began - the watermark is taken after it.
        model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("theirs", "p")).unwrap();
        record_session_watermark(&db, "today");

        assert!(crowding_debt(&store, &db, "today", None).is_none(), "a fresh session inherits no older mess");
        assert!(
            crowding_debt(&store, &db, "never-started", None).is_none(),
            "a session whose start was never seen must stay silent, never inherit everything"
        );
    }

    /// IT CARRIES NO STATE, so it clears by construction. Retracting the fact
    /// is one of the three ways out, and nothing has to be told about it.
    #[test]
    fn retracting_the_crowded_fact_clears_the_debt_with_nothing_to_update() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_some(), "fixture sanity");

        model::store::retract(&mut store, "mcp", "mcp", "t", "mine", "folded into the item that already said it", None)
            .unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_none(), "folding it away settles it, with no marker to update");
    }

    /// The other way out: move it somewhere with room. Same story - the debt
    /// is derived from the store as it stands, so re-anchoring settles it.
    #[test]
    fn re_anchoring_it_somewhere_with_room_clears_the_debt() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        let mine = crowded_newcomer("mine", "p");
        model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_some(), "fixture sanity");

        let mut moved = mine.clone();
        moved.bindings = vec![Binding::Target {
            kind: model::item::TargetKind::Path,
            value: "server/lib/labels.js".to_string(),
        }];
        model::store::revise(&mut store, "mcp", "mcp", "t", &mine, &moved).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_none(), "a place with room settles it");
    }

    /// The cross-session leak this closes, two Claude
    /// sessions share one store, every tool-server write is stamped the
    /// constant "mcp", so the second session's writes land above the first's
    /// watermark and read as the first's own. The item's PROJECT is the signal
    /// the id is not - a session working in one repo is nagged only about
    /// crowded facts in that repo, or global ones, never another repo's.
    #[test]
    fn a_crowded_fact_in_another_project_does_not_nag_this_session() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("theirs", "p")).unwrap();

        // A session working in a DIFFERENT project hears nothing about it.
        assert!(
            crowding_debt(&store, &db, "now", Some("other-repo")).is_none(),
            "a fact scoped to another project was another session's write, not this one's"
        );
        // It is set aside, so the next Stop in that project does not read it from the store again.
        let seen = serve::crowding_seen::load(&db, "now").unwrap();
        assert_eq!(
            (seen.pending.len(), seen.elsewhere, seen.elsewhere_for.as_deref()),
            (0, vec!["theirs".to_string()], Some("other-repo")),
            "another project's note waits aside until the session's project changes"
        );
        assert!(crowding_debt(&store, &db, "now", Some("other-repo")).is_none());
        // The session whose project it belongs to still gets nagged.
        assert!(
            crowding_debt(&store, &db, "now", Some("p")).is_some(),
            "the session actually in that project must still hear it"
        );
        // With no project to route by, nothing is filtered - the watermark stands alone.
        assert!(
            crowding_debt(&store, &db, "now", None).is_some(),
            "an unresolved project falls back to the old behaviour"
        );
    }

    #[test]
    fn prose_that_merely_contains_a_slash_or_a_dot_is_not_a_path() {
        assert_eq!(model::gate::candidate_literal("werk dev->prod bij en/of herstart"), None);
        assert_eq!(model::gate::candidate_literal("dat kost 15-20 min. in totaal"), None);
        assert_eq!(
            model::gate::candidate_literal("wijzig files/deploy-watcher.sh en push"),
            Some("files/deploy-watcher.sh".to_string())
        );
    }

    /// The THIRD way out, and the only one the message
    /// promised without the code honouring it. Saying "it belongs here" in a
    /// reply settled nothing, so the debt re-fired every turn and the only
    /// escape left was deleting a true fact.
    #[test]
    fn judging_the_crowd_deserved_settles_the_debt_without_moving_anything() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        let mine = crowded_newcomer("mine", "p");
        model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_some(), "fixture sanity");

        let mut judged = mine.clone();
        judged.tags.push(model::store::CROWDED_ON_PURPOSE_TAG.to_string());
        model::store::revise(&mut store, "mcp", "mcp", "t", &mine, &judged).unwrap();
        assert!(
            crowding_debt(&store, &db, "now", None).is_none(),
            "a recorded decision settles it, with the item exactly as crowded as before"
        );
    }

    /// Why: in a session that had just
    /// thinned 39 crowded facts: the tag is matched WHOLE, so writing it with a
    /// reason attached settles nothing and the debt asks again every turn. The
    /// worker had every reason to attach one - the neighbouring `no-literal`
    /// exit REQUIRES a reason - so the two exits read as one convention and are
    /// opposites. This is the trap; the next test is the message that names it.
    #[test]
    fn a_reason_appended_to_the_tag_does_not_settle_the_debt() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        let mine = crowded_newcomer("mine", "p");
        model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();

        let mut judged = mine.clone();
        judged.tags.push(format!(
            "{}:de plek is eerlijk vol met zwaardere regels",
            model::store::CROWDED_ON_PURPOSE_TAG
        ));
        model::store::revise(&mut store, "mcp", "mcp", "t", &mine, &judged).unwrap();
        assert!(
            crowding_debt(&store, &db, "now", None).is_some(),
            "a reason attached to the tag is not the tag - the debt must keep asking, \
             which is exactly why the message has to say so"
        );
    }

    /// THE CONTRADICTION THIS CLOSES, reported by a session evaluation on
    /// The owner's standing requirement is zero crowding, while this
    /// message offered "sometimes the place is honestly full of heavier things"
    /// as an unconditional third exit. Both cannot be true, and a worker who
    /// follows the message ends up in breach of the requirement.
    ///
    /// The condition that makes exit 3 honest is narrow and now stated: seats
    /// held by rules that can each REFUSE a write. Those cannot be archived (the
    /// gate turns that down) and folding one would spend a check. A seat held by
    /// a description is the opposite case - it should be archived so the rule
    /// that can block takes the seat.
    #[test]
    fn leaving_it_is_offered_only_for_seats_held_by_rules_that_can_refuse() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        let mine = crowded_newcomer("mine", "p");
        model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();

        let message = crowding_debt(&store, &db, "now", None).expect("fixture sanity");
        assert!(
            message.contains("only if all of them are rules that can refuse a call"),
            "exit 3 must name the condition that makes it honest"
        );
        assert!(
            !message.contains("full of heavier things"),
            "the unconditional wording contradicted the owner's zero-crowding requirement"
        );
    }

    /// A trap the code cannot forgive has to be named where the worker reads it.
    /// The `no-literal` exit already states its own form; this one did not, and
    /// that asymmetry is what cost a session an hour.
    #[test]
    fn the_message_says_the_tag_counts_only_bare() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        let mine = crowded_newcomer("mine", "p");
        model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();

        let message = crowding_debt(&store, &db, "now", None).expect("fixture sanity");
        // The exact call is given with the tag written out whole, so there is no way to append a reason to it.
        assert!(
            message.contains("tags: [its tags plus 'crowded-on-purpose']"),
            "the message must give the tag exactly as it counts: {message}"
        );
    }

    /// The tag settles the DEBT, not the crowding. An item that took exit 3 is
    /// still crowded out, and every count that measures reach must still say so
    /// - otherwise the escape hatch would quietly improve the numbers.
    #[test]
    fn taking_the_third_exit_does_not_pretend_the_place_has_room() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        let mut mine = crowded_newcomer("mine", "p");
        mine.tags.push(model::store::CROWDED_ON_PURPOSE_TAG.to_string());
        model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();
        assert!(
            matches!(model::store::capacity(&store, &mine), Ok(model::store::Capacity::Crowded(_))),
            "the tag is a decision about the debt, never a claim that the place is free"
        );
    }

    /// Why: (Printer-stuff session):
    /// `claude-app-sandbox-echte-schijf-via-wmi` and `nas-naar-prullenbak-
    /// via-rename-naar-recycle`, both bound to a directory only, were nagged
    /// at Stop although `serve why --file` on a file under the anchor
    /// answered "1 item(s) apply; the block would show 1" - the place was
    /// never full, the advisory was read as a displacement. A directory-only
    /// item's note is `Capacity::Broad`, not `Capacity::Crowded` (see that
    /// variant's own doc comment), and this debt only ever reacts to
    /// `Crowded` - so it must stay silent for one, however many files the
    /// directory reaches.
    #[test]
    fn a_directory_only_item_written_this_session_produces_no_crowding_debt() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        record_session_watermark(&db, "now");
        let mut mine = crowded_newcomer("dir-only-mine", "p");
        mine.bindings = vec![Binding::Target { kind: TargetKind::Dir, value: "src/deep".to_string() }];
        model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();

        assert!(
            crowding_debt(&store, &db, "now", None).is_none(),
            "a directory-only item's note is Broad, never Crowded, and must never be read as debt"
        );
    }

    /// A note with room: it lands on a file nobody else claims.
    fn roomy(id: &str) -> Item {
        let mut item = path_newcomer(id, "p", "the nightly report is written before the first quote of the day");
        item.bindings = vec![Binding::Target { kind: model::item::TargetKind::Path, value: "reports/nightly.txt".to_string() }];
        item
    }

    fn spent() -> serve::stop_budget::StopBudget {
        serve::stop_budget::StopBudget::with_limit(std::time::Duration::ZERO)
    }

    /// A second Stop with nothing new looks at nothing: a spent budget is never
    /// asked, because there is no note to ask it about.
    #[test]
    fn a_second_stop_with_nothing_new_examines_zero_notes() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        model::store::declare(&mut store, "mcp", "mcp", "t", &roomy("fine")).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_none());
        let seen = serve::crowding_seen::load(&db, "now").expect("the first Stop keeps its progress");
        assert!(seen.pending.is_empty());

        let budget = spent();
        assert!(crowding_debt_within(&store, &db, "now", None, &budget).is_none());
        assert!(!budget.skipped(), "nothing was left to examine, so no step asked for time");
    }

    /// A note found fine is not looked at again: it stays fine here even when
    /// the place it sits on fills up afterwards.
    #[test]
    fn a_note_found_fine_is_not_examined_again() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        record_session_watermark(&db, "now");
        model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_none(), "an empty pool has room");
        crowd_a_moment(&mut store, "p");
        assert!(crowding_debt(&store, &db, "now", None).is_none(), "already found fine, so not asked about again");
    }

    /// A note written after the stored position is examined at the next Stop.
    #[test]
    fn a_note_written_after_the_stored_position_is_examined() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        model::store::declare(&mut store, "mcp", "mcp", "t", &roomy("fine")).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_none());
        model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();
        let asked = crowding_debt(&store, &db, "now", None).expect("the new crowded note holds the turn");
        assert!(asked.contains("mine") && asked.contains("(2) fold it"), "{asked}");
    }

    /// A debt found at one Stop keeps holding at the next, with nothing new in
    /// the log, until it is settled; then it stops, and the state forgets it.
    #[test]
    fn a_pending_debt_keeps_holding_until_it_is_settled() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();
        let first = crowding_debt(&store, &db, "now", None).expect("fixture sanity");
        assert_eq!(serve::crowding_seen::load(&db, "now").unwrap().pending, vec!["mine".to_string()]);
        assert_eq!(crowding_debt(&store, &db, "now", None).as_deref(), Some(first.as_str()), "the same words at the next Stop");

        model::store::retract(&mut store, "mcp", "mcp", "t", "mine", "folded into the item that already said it", None).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_none());
        assert!(serve::crowding_seen::load(&db, "now").unwrap().pending.is_empty());
    }

    /// Tagging it crowded-on-purpose is another way out of a pending debt.
    #[test]
    fn a_pending_debt_ends_when_the_note_is_tagged_crowded_on_purpose() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        let mine = crowded_newcomer("mine", "p");
        model::store::declare(&mut store, "mcp", "mcp", "t", &mine).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_some());
        let mut tagged = mine.clone();
        tagged.tags.push(model::store::CROWDED_ON_PURPOSE_TAG.to_string());
        model::store::revise(&mut store, "mcp", "mcp", "t", &mine, &tagged).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_none());
        assert!(serve::crowding_seen::load(&db, "now").unwrap().pending.is_empty());
    }

    /// A session with no state behaves as before: it starts from its watermark.
    #[test]
    fn a_session_with_no_state_starts_from_its_watermark() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();
        assert!(serve::crowding_seen::load(&db, "now").is_none());
        assert!(crowding_debt(&store, &db, "now", None).is_some());
        std::fs::remove_file(serve::crowding_seen::path(&db)).unwrap();
        assert!(crowding_debt(&store, &db, "now", None).is_some(), "a lost state file costs one full look, never a missed debt");
    }

    /// A spent budget leaves the notes it did not reach as owed, records the
    /// skip, and the next Stop (with time) examines them.
    #[test]
    fn a_spent_budget_leaves_the_notes_for_the_next_stop() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        crowd_a_moment(&mut store, "p");
        record_session_watermark(&db, "now");
        model::store::declare(&mut store, "mcp", "mcp", "t", &crowded_newcomer("mine", "p")).unwrap();

        let budget = spent();
        assert!(crowding_debt_within(&store, &db, "now", None, &budget).is_none(), "no time: nothing is said");
        assert!(budget.skipped());
        assert_eq!(serve::stop_budget::read(&db).count, 1);
        assert_eq!(serve::crowding_seen::load(&db, "now").unwrap().pending, vec!["mine".to_string()]);

        assert!(crowding_debt(&store, &db, "now", None).is_some(), "the next Stop catches up and holds the turn");
    }
}

#[cfg(test)]
mod evaluation_debt_tests {
    use super::*;
    use model::item::{Binding, Item, Kind};
    use usefulness::JUDGEMENT_DEBT_AFTER;

    fn declare(store: &mut EventStore, id: &str, project: Option<&str>) {
        let item = Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: format!("something worth knowing about {id}"),
            bindings: vec![Binding::Moment(intent::Action::Commit)],
            severity: None,
            project: project.map(str::to_string),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("it stops being true".to_string()),
            check: None,
        };
        model::store::declare(store, "t", "t", "t", &item).expect("fixture must store");
    }

    fn declare_report(store: &mut EventStore, id: &str, project: &str) {
        let item = Item {
            id: id.to_string(),
            kind: Kind::Report,
            text: "fixture evaluation report".to_string(),
            bindings: vec![],
            severity: None,
            project: Some(project.to_string()),
            tags: vec!["evaluation-report".to_string()],
            expires: None,
            key: None,
            falsifier: None,
            check: None,
        };
        // Filed through THOR's remember tool, the way Claude Code files one
        // And validated the way the next Stop validates it (step
        // 16) - by the shared fixture.
        let transcripts = tempfile::tempdir().unwrap();
        let session = serve::attest::fixture::SESSION;
        serve::eval_filing::fixture::valid_filing(store, transcripts.path(), session, &item, "toolu_fixture_report");
    }

    /// Field test 14, C2: the ask names every report on file that does not
    /// count, each with its reason, and the last one that does - an agent took
    /// a dead report for a counted one when only the newest dead one was named.
    #[test]
    fn the_ask_names_every_dead_report_and_the_last_one_that_counts() {
        let (dir, _db, mut store) = new_store();
        assert_eq!(not_counted_words(&store, "thor"), "", "nothing on file, nothing to say");
        declare_report(&mut store, "eval-thor-2026-10-01", "thor");
        assert_eq!(not_counted_words(&store, "thor"), "", "every report on file counts");
        for id in ["eval-thor-2026-10-02", "eval-thor-2026-10-03"] {
            let dead = serve::eval_filing::fixture::report(id, "thor", "TLDR: written past the tools.");
            let body = model::store::canonical_body(&dead).unwrap();
            store.append_event("mcp", "mcp", "mcp", thor_core::event_store::EventKind::FactCreated, id, None, &body).unwrap();
        }
        let root = dir.path().join("transcripts");
        serve::eval_filing::validate_new_reports(&mut store, Some(&root), serve::attest::fixture::SESSION);
        let text = not_counted_words(&store, "thor");
        assert!(text.starts_with("[THOR] The report 'eval-thor-2026-10-03' is on file but does not count as this project's evaluation: "), "{text}");
        assert!(text.contains("'eval-thor-2026-10-02' (on file, did not count: "), "the older dead one is named too: {text}");
        assert!(text.contains("The last report that counts: 'eval-thor-2026-10-01'."), "{text}");
        assert!(text.ends_with("The evaluation is still owed.\n\n"), "{text}");
    }

    /// Field test 15, collect 19b: the ask counts what the evaluation can list
    /// (what fired in the asked session or in another session of the project)
    /// apart from what is owed but not on the list, and says which is which.
    #[test]
    fn the_ask_counts_the_verdict_list_apart_from_what_is_owed_but_not_listed() {
        let (_dir, _db, mut store) = new_store();
        owe_project(&mut store, 2, Some("thor"));
        // The fixture serves each item in sessions s0..: session "s0" saw both.
        let on_list = "(the items that fired in this session or in another session of this project, and owe a verdict)";
        let seen = verdict_list_words(&store, "thor", "s0");
        assert_eq!(seen, format!("2 item(s) will be on this evaluation's verdict list {on_list}."));
        // A session that never saw them fire: they fired in other sessions of
        // the project, so they are on the list all the same.
        let elsewhere = verdict_list_words(&store, "thor", "never-in-the-room");
        assert_eq!(elsewhere, format!("2 item(s) will be on this evaluation's verdict list {on_list}."));

        // Past the cap the rest is owed but not on the list, and says so.
        let (_dir, _db, mut store) = new_store();
        owe_project(&mut store, 7, Some("thor"));
        let capped = verdict_list_words(&store, "thor", "never-in-the-room");
        assert!(capped.starts_with("5 item(s) will be on this evaluation's verdict list"), "{capped}");
        assert!(capped.contains("2 more item(s) of this project owe a verdict but are not on this list"), "{capped}");
        assert!(capped.ends_with("need nothing from you now."), "{capped}");

        // Global items that fired only in sessions that never worked in the
        // project are not reachable from its evaluation.
        let (_dir, _db, mut store) = new_store();
        owe_project(&mut store, 3, None);
        let unreachable = verdict_list_words(&store, "thor", "never-in-the-room");
        assert!(unreachable.starts_with("No item is on this evaluation's verdict list"), "{unreachable}");
        assert!(unreachable.contains("3 more item(s) of this project owe a verdict but are not on this list"), "{unreachable}");
    }

    /// Field test 14, C5: a line is said to a session once, then not again
    /// until the line itself changes.
    #[test]
    fn a_line_is_said_once_per_session_until_it_changes() {
        let (_dir, db, _store) = new_store();
        let line = "[THOR] The report 'a' is on file but does not count.".to_string();
        assert_eq!(said_once(&db, "s1", line.clone()), Some(line.clone()), "the first Stop says it");
        assert_eq!(said_once(&db, "s1", line.clone()), None, "the second stays quiet");
        assert_eq!(said_once(&db, "s1", line.clone()), None);
        assert_eq!(said_once(&db, "s2", line.clone()), Some(line.clone()), "another session is told");
        let changed = "[THOR] The report 'b' is on file but does not count.".to_string();
        assert_eq!(said_once(&db, "s1", changed.clone()), Some(changed), "a new report is said again");
    }

    /// Served under `usefulness::ASSISTANT_DELIVERY_ACTOR`, same
    /// reason as `judgement_debt_tests`'s own `serve_as`: `owe` below claims
    /// to build real judgement debt for the context line's own count, and
    /// only an assistant-attributed firing counts as one any more.
    ///
    /// One firing per session: the debt counts sessions, so `times`
    /// sessions are served the item.
    fn serve_it(store: &mut EventStore, id: &str, times: usize) {
        for i in 0..times {
            let session = format!("s{i}");
            deliver::record_delivery_with_trigger(store, &session, &session, usefulness::ASSISTANT_DELIVERY_ACTOR, "2026-08-07T00:00:00Z", &[id.to_string()], Some("git push origin main"));
        }
    }

    /// Declares `n` never-judged global items and serves each one enough
    /// times to sit in this checkout's own judgement debt, under the fixed
    /// fixture session "s" - never the real session id a test under this
    /// module uses (`serve_marker_minutes_ago` below), so these never also
    /// answer "has THIS session worked here". Only feeds the message's own
    /// "N item(s) currently owe a verdict here" context line now; no longer
    /// a condition for `evaluation_debt` to speak at all.
    fn owe(store: &mut EventStore, n: usize) {
        owe_project(store, n, None);
    }

    fn owe_project(store: &mut EventStore, n: usize, project: Option<&str>) {
        for i in 0..n {
            let id = format!("owed-{}-{i}", project.unwrap_or("global"));
            declare(store, &id, project);
            serve_it(store, &id, JUDGEMENT_DEBT_AFTER);
        }
    }

    /// A fresh store beside a real, throwaway db path - `evaluation_debt`
    /// reads its sidecar from disk (`usefulness::project_eval_state`), so
    /// `EventStore::in_memory()` (no path at all) cannot stand in for the
    /// fixture here.
    fn new_store() -> (tempfile::TempDir, std::path::PathBuf, EventStore) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let store = EventStore::new(&db).unwrap();
        (dir, db, store)
    }

    /// Write the evaluation-debt sidecar directly, the same JSON shape
    /// `usefulness::update_eval_debt_state` itself writes - the only way to
    /// seed `last_evaluation_seen` (or `asked_count`/`first_asked_since_
    /// report`) at an exact, controllable instant, since `evaluation_debt`
    /// itself always reads the real wall clock (`time::now_unix`), never a
    /// fixture instant, and `update_eval_debt_state` only ever stamps `now`
    /// on a genuinely new report rather than an arbitrary past one. Mirrors
    /// `ops::health`'s own test-only `seed_eval_debt_state` helper.
    fn seed_eval_state(db: &Path, project: Option<&str>, state: usefulness::ProjectEvalState) {
        let mut all: usefulness::EvalDebtState = Default::default();
        all.insert(project.unwrap_or("").to_string(), state);
        std::fs::write(usefulness::eval_debt_state_path(db), serde_json::to_string(&all).unwrap()).unwrap();
    }

    /// An instant `usefulness::eval_report_covers` will always agree still
    /// covers, relative to the real "now" - replaces the retired
    /// `start_of_today_utc` (seventh rewrite the UTC-calendar-
    /// day rule it measured against is gone, and reusing it under the new
    /// rolling window would be wrong at least once a day, whenever the test
    /// suite happened to run within `usefulness::EVAL_REPORT_COVERS_HOURS`
    /// of real UTC midnight). One hour ago is comfortably inside the window
    /// regardless of wall-clock time.
    fn recently_covered() -> i64 {
        time::now_unix() - 3600
    }

    /// The mirror of `recently_covered` above: an instant safely OUTSIDE
    /// `usefulness::EVAL_REPORT_COVERS_HOURS`, so a fixture can prove the
    /// "does not cover any more" branch regardless of wall-clock time.
    fn no_longer_covered() -> i64 {
        time::now_unix() - (usefulness::EVAL_WEEKLY_DAYS * 24 + 1) * 3600
    }

    /// A `SessionWorkState` fixture carrying `minutes` worth of accrued work
    /// - `evaluation_debt` reads accrued seconds directly from this struct
    ///   (`usefulness`'s own "evaluation debt" section), rather than measuring
    ///   wall-clock elapsed time from a served item, so a test only needs to build one of these directly instead of
    ///   making real wall-clock time pass.
    fn work_minutes(minutes: i64) -> usefulness::SessionWorkState {
        usefulness::SessionWorkState {
            anchor_unix: Some(time::now_unix()),
            accrued_secs: minutes * 60,
            last_event_unix: Some(time::now_unix()),
            ..Default::default()
        }
    }

    /// The identical fixture as `work_minutes` above, plus the two risk
    /// counters the sixth rewrite added - see `usefulness`'s
    /// own "the repeat's own risk" doc comment. Needed by every "repeat
    /// fires" test below: accrued time alone is no longer enough.
    fn work_minutes_with_risk(minutes: i64, edits_since_test: u32, compacted_since_anchor: bool) -> usefulness::SessionWorkState {
        usefulness::SessionWorkState { edits_since_test, compacted_since_anchor, ..work_minutes(minutes) }
    }

    // --------------------------------------------------------- evaluation_debt
    //
    // (fourth rewrite, `usefulness`'s own "evaluation
    // debt" section) from a rolling 24-hour window measured against
    // `tracking_since`/`last_evaluation_seen` to a UTC calendar day measured
    // against `last_evaluation_seen` alone - `seed_eval_state` writes that
    // field directly.: the UTC
    // calendar day gave way to a rolling `usefulness::EVAL_REPORT_COVERS_
    // HOURS`-hour window (`usefulness::eval_report_covers`); `recently_
    // covered`/`no_longer_covered` build a fixture instant safely inside or
    // outside that window, relative to the REAL wall clock this function
    // reads - simpler than the retired `start_of_today_utc`, which had to
    // dodge a real calendar-day boundary this rule no longer has.
    // "how long has this session
    // worked here" moved from a store-derived timestamp
    // (`session_first_served_in_project`, retired) to `work_minutes` above,
    // a plain `usefulness::SessionWorkState` fixture handed straight to
    // `evaluation_debt` - the accrual mechanism itself (`accrue_session_
    // work`/`record_hook_event`) has its own, separate unit tests in
    // `usefulness::session_work_tests`; this module only proves what
    // `evaluation_debt` does once handed a particular accrued total.
    //
    // EVERY "FIRES" CASE BELOW IS SCOPED TO A REAL PROJECT (`Some("thor")`):
    // a checkout with no project can never file the Report that silences
    // this debt (`model::gate`'s ground 21, `NO_SCOPE_PROBLEM`), so it must
    // never be asked regardless of report history or time worked - see
    // `is_silent_for_a_checkout_with_no_project_regardless_of_report_
    // history_or_time_worked` and `the_identical_case_with_a_project_still_
    // fires` below for the corrected pair: the exact same fixture, once
    // proving `None` is always silent, once proving `Some("thor")` fires.

    #[test]
    fn fires_when_no_report_has_ever_been_seen_and_the_session_has_worked_here_long_enough() {
        let (_dir, db, mut store) = new_store();
        owe_project(&mut store, 12, Some("thor"));
        let asked =
            evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).expect("no report ever seen, enough time worked");
        assert!(asked.starts_with("[THOR]"), "{asked}");
        assert!(asked.contains("This project has not had an evaluation yet"), "{asked}");
        assert!(asked.contains("This session has worked here for"), "{asked}");
        assert!(asked.contains("minute(s)"), "{asked}");
        assert!(asked.contains("5 item(s) will be on this evaluation's verdict list"), "{asked}");
        assert!(asked.contains("7 more item(s) of this project owe a verdict but are not on this list"), "{asked}");
        assert!(asked.contains("It has been asked 1 time(s)"), "{asked}");
        assert!(asked.contains("A turn cannot end until the evaluation report for this project is filed"), "{asked}");
        assert!(asked.contains("After that it is quiet for 7 day(s)"), "{asked}");
    }

    /// The ask itself no longer carries a batch computed live - a
    /// list that could name a rule the evaluation is not held to. The start
    /// note that rides with it says what THOR decided itself at the start
    /// and what is left for the session, from the start record alone.
    #[test]
    fn the_ask_carries_no_live_batch_and_the_start_note_says_what_the_machine_decided() {
        let (_dir, db, mut store) = new_store();
        let owed = model::store::EVALUATION_TEETH_BATCH + 2;
        for i in 0..owed {
            let id = format!("heavy-{i:02}");
            let item = Item {
                id: id.clone(),
                kind: Kind::Rule,
                text: format!("a heavy fixture rule {id}"),
                bindings: vec![Binding::Moment(intent::Action::Commit)],
                severity: Some(model::item::Severity::Irreversible),
                project: Some("thor".to_string()),
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some("it stops being true".to_string()),
                check: None,
            };
            // Straight into the log: the write gate would ask this heavy rule
            // for a tooth or a reason, which is exactly what it still lacks.
            let body = serde_json::to_string(&item).unwrap();
            store.append_event("legacy", &id, "migration", thor_core::event_store::EventKind::FactCreated, &id, None, &body).unwrap();
            serve_it(&mut store, &id, 1);
        }
        let asked = evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).expect("the evaluation is owed");
        assert!(!asked.contains("This report's batch of rules") && !asked.contains("heavy-00"), "no live batch in the ask: {asked}");

        let started = serve::eval_session::start(&db, &mut store, "0de7dc52-1b97-4b66-948f-61e4438043b2", "thor", "stop-ask").unwrap();
        let note = serve::eval_session::start_note(&started.start);
        assert!(note.contains(&format!("THOR tried {owed} old rule(s) of this project itself")), "{note}");
        assert!(note.contains(&format!("{owed} became a note")) && note.contains("not reached this time: 0"), "{note}");
        assert!(note.contains("a. THE BATCH - no rule needs a fix from you"), "{note}");
    }

    /// Case named in the build brief: zero items owed must still fire once
    /// enough time has been worked - the item count is context in the
    /// message now, never a condition. Deliberately no `owe_project` call
    /// at all.
    #[test]
    fn fires_with_zero_items_owed_once_worked_long_enough_with_no_report() {
        let (_dir, db, store) = new_store();
        let asked =
            evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).expect("a zero-item backlog must still owe an evaluation");
        assert!(asked.contains("No item is on this evaluation's verdict list"), "{asked}");
    }

    /// THE NO-PROJECT GUARD (`no evaluation is asked outside a project,
    /// where no report can be filed`), proven at the pure-function level: a
    /// real backlog, a report seen yesterday (never today), 90 minutes
    /// accrued this session - stays silent for `None`. A checkout with no
    /// project can never file the Report that would silence this (ground
    /// 21, `NO_SCOPE_PROBLEM`, in `model::gate`), so it must never be asked
    /// regardless of report history or how well-worked it looks.
    #[test]
    fn is_silent_for_a_checkout_with_no_project_regardless_of_report_history_or_time_worked() {
        let (_dir, db, mut store) = new_store();
        owe(&mut store, 12);
        seed_eval_state(&db, None, usefulness::ProjectEvalState {
            last_evaluation_seen: Some(no_longer_covered()),
            ..Default::default()
        });
        assert_eq!(
            evaluation_debt(&store, &db, None, &work_minutes(90)),
            None,
            "a checkout with no project must never be asked for the evaluation"
        );
    }

    /// THE CONTRAST: the identical fixture as the test just above, except
    /// scoped to a real project - and this one must still fire, proving the
    /// silence above is about the missing project specifically, not some
    /// other accidental difference between the two fixtures.
    #[test]
    fn the_identical_case_with_a_project_still_fires() {
        let (_dir, db, mut store) = new_store();
        owe_project(&mut store, 12, Some("thor"));
        seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
            last_evaluation_seen: Some(no_longer_covered()),
            ..Default::default()
        });
        assert!(
            evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).is_some(),
            "the identical case, scoped to a real project, must still fire"
        );
    }

    /// Case named in the build brief: less than an hour accrued -> silent,
    /// however long this project has gone without a report.
    #[test]
    fn silent_when_the_session_has_worked_here_less_than_an_hour() {
        let (_dir, db, mut store) = new_store();
        owe_project(&mut store, 12, Some("thor"));
        seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
            last_evaluation_seen: Some(no_longer_covered()),
            ..Default::default()
        });
        assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work_minutes(30)), None);
    }

    /// Case named in the build brief: a report that still covers silences the
    /// FIRST obligation, however long the session has worked - as long as
    /// accrued work has not yet also crossed the REPEAT threshold (see the
    /// repeat-ask tests further below for that boundary).
    #[test]
    fn a_recently_seen_report_silences_it() {
        let (_dir, db, store) = new_store();
        seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
            last_evaluation_seen: Some(recently_covered()),
            ..Default::default()
        });
        assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)), None);
    }

    /// Case named in the build brief: a report seen more than
    /// `usefulness::EVAL_REPORT_COVERS_HOURS` ago no longer covers, and does
    /// not silence the obligation.
    #[test]
    fn a_report_outside_the_coverage_window_does_not_silence_it() {
        let (_dir, db, store) = new_store();
        seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
            last_evaluation_seen: Some(no_longer_covered()),
            ..Default::default()
        });
        assert!(
            evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).is_some(),
            "a report outside the coverage window must not buy silence"
        );
    }

    /// THE DELIBERATE BEHAVIOUR CHANGE from the retired `tracking_since`
    /// grace period: a project THOR has NEVER tracked before (no sidecar at
    /// all) now fires the very first time a session has worked here long
    /// enough, exactly like any other project with no report ever seen -
    /// `tracking_since` no longer gates anything (this file's own
    /// "evaluation debt" section, fourth rewrite), so there is no first-day
    /// grace period left to grant. Before this rewrite this fixture was
    /// silent (`tracking_since` of `None` read as "not yet stale").
    #[test]
    fn fires_with_no_sidecar_at_all_once_enough_time_is_worked() {
        let (_dir, db, store) = new_store();
        // Deliberately no `seed_eval_state` call: this is the very first
        // Stop this project has ever been seen at.
        assert!(
            evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).is_some(),
            "no report ever seen fires immediately once enough time is worked, with no grace period"
        );
    }

    /// Case named in the build brief: a session that has accrued no work at
    /// all yet is silent - `eval_debt_owed` reads zero minutes the same as
    /// "not yet an hour", never as a crash or a guess. Mirrors what a
    /// session's very first hook event in a project would actually hand
    /// `evaluation_debt` (`usefulness::accrue_session_work`'s own "the very
    /// first event is a reset to zero" behaviour).
    #[test]
    fn is_silent_for_a_session_with_no_accrued_work_yet() {
        let (_dir, db, store) = new_store();
        assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work_minutes(0)), None);
    }

    /// The production detection path, not merely a hand-seeded sidecar: a
    /// report freshly declared in the store, then read through the REAL
    /// `update_eval_debt_state` (stamping `last_evaluation_seen` at the real
    /// "now") - the exact call the Stop hook itself makes before ever
    /// reaching `evaluation_debt` - must silence the very same turn.
    #[test]
    fn a_freshly_filed_report_silences_it_the_same_turn_via_a_real_stop() {
        let (_dir, db, mut store) = new_store();
        declare_report(&mut store, "eval-thor-2026-09-17", "thor");
        usefulness::update_eval_debt_state(&store, &db, Some("thor"), time::now_unix());
        assert_eq!(
            evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)),
            None,
            "a report the real detection path just saw must silence this the same turn"
        );
    }

    #[test]
    fn a_different_projects_report_history_never_counts_toward_this_one() {
        let (_dir, db, store) = new_store();
        assert!(
            evaluation_debt(&store, &db, Some("acme"), &work_minutes(90)).is_some(),
            "fixture sanity: acme's own checkout sees it"
        );
        seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
            last_evaluation_seen: Some(recently_covered()),
            ..Default::default()
        });
        assert_eq!(
            evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)),
            None,
            "thor's own report today must silence thor, regardless of what acme's own history looks like"
        );
    }

    /// Case named in the build brief: "the ask counter increments per
    /// blocked turn... and doctor shows it" - the message-building half:
    /// with two asks already on record, the THIRD ask (this one) must name
    /// itself as the third, not repeat "1".
    #[test]
    fn the_message_names_the_ask_count_including_this_ask_and_when_first_asked() {
        let (_dir, db, mut store) = new_store();
        owe_project(&mut store, 3, Some("thor"));
        seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
            asked_count: 2,
            first_asked_since_report: Some(recently_covered()),
            ..Default::default()
        });
        let asked = evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).expect("still owed, must speak");
        assert!(asked.contains("It has been asked 3 time(s)"), "{asked}");
    }

    // ------------------------------------------------- evaluation_debt: rhythm
    //
    // Part G: ONE evaluation per week per project; on Max, daily
    // while rot is found. There is no repeat ask any more, whatever the work
    // or the risk after a report.

    #[test]
    fn a_report_seen_today_with_90_minutes_accrued_since_stays_silent() {
        let (_dir, db, store) = new_store();
        seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
            last_evaluation_seen: Some(recently_covered()),
            last_evaluation_report_id: Some("eval-thor-2026-09-17".to_string()),
            ..Default::default()
        });
        assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)), None);
    }

    /// The 3-hour re-ask is gone: hours of work, untested edits and a context
    /// summary after a report, with a real backlog, still ask nothing on a
    /// small plan or on Max.
    #[test]
    fn work_and_risk_after_a_report_never_fire_a_repeat() {
        for plan in [serve::plan::Plan::Small, serve::plan::Plan::Max] {
            let (_dir, db, mut store) = new_store();
            owe_project(&mut store, 5, Some("thor"));
            serve::plan::write(&db, plan, serve::plan::PlanSource::Confirmed).unwrap();
            seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
                last_evaluation_seen: Some(recently_covered()),
                last_evaluation_report_id: Some("eval-thor-2026-09-17".to_string()),
                ..Default::default()
            });
            let work = work_minutes_with_risk(600, usefulness::EVAL_REPEAT_MIN_UNTESTED_EDITS + 5, true);
            assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work), None, "{plan:?}: no repeat ask");
        }
    }

    /// A small plan asks again only once the week is up, and the ask says
    /// which rhythm applies and how long it is then quiet.
    #[test]
    fn a_small_plan_asks_after_a_week_and_says_it_is_weekly() {
        let (_dir, db, mut store) = new_store();
        owe_project(&mut store, 5, Some("thor"));
        seed_eval_state(&db, Some("thor"), usefulness::ProjectEvalState {
            last_evaluation_seen: Some(no_longer_covered()),
            last_evaluation_report_id: Some("eval-thor-2026-09-17".to_string()),
            ..Default::default()
        });
        let asked = evaluation_debt(&store, &db, Some("thor"), &work_minutes(90)).expect("a week-old report on a small plan is due");
        assert!(asked.contains("The last evaluation report ('eval-thor-2026-09-17') was filed 7 days ago"), "{asked}");
        assert!(asked.contains("your plan is a smaller one, so this check runs once a week at most"), "{asked}");
        assert!(asked.contains("After that it is quiet for 7 day(s)"), "{asked}");
    }

    /// The switch on Max: with rot (a backlog of owed verdicts) a two-day-old
    /// report is due and the ask says daily; the SAME state on a small plan
    /// stays quiet. (Max with no rot is weekly: see the clock tests.)
    #[test]
    fn rot_makes_max_daily_and_never_changes_a_small_plan() {
        let two_days_ago = time::now_unix() - 2 * 86400;
        let state = || usefulness::ProjectEvalState {
            last_evaluation_seen: Some(two_days_ago),
            last_evaluation_report_id: Some("eval-thor-2026-09-17".to_string()),
            ..Default::default()
        };
        let (_dir, db, mut store) = new_store();
        owe_project(&mut store, 5, Some("thor"));
        seed_eval_state(&db, Some("thor"), state());
        serve::plan::write(&db, serve::plan::Plan::Max, serve::plan::PlanSource::Detected).unwrap();
        let work = work_minutes(90);
        let asked = evaluation_debt(&store, &db, Some("thor"), &work).expect("Max with rot is due after a day");
        assert!(asked.contains("your plan is Max and something is wrong in this project, so the check runs daily"), "{asked}");
        assert!(asked.contains("After that it is quiet for 1 day(s)"), "{asked}");

        serve::plan::write(&db, serve::plan::Plan::Small, serve::plan::PlanSource::Confirmed).unwrap();
        assert_eq!(evaluation_debt(&store, &db, Some("thor"), &work), None, "a small plan stays weekly whatever is found");
    }
}

#[cfg(test)]
mod remember_moment_tests {
    use super::*;

    /// Why: a namespaced call to this memory's own
    /// `remember` tool is not recognised at all, so `intent::Action::Remember`
    /// - which nothing else can ever derive - never fires on the one call it
    ///   exists for.
    #[test]
    fn a_namespaced_remember_call_is_detected() {
        assert!(is_remember_moment("mcp__47d4a877-5022-48ae-b05f-dfbe635261fc__remember"));
    }

    /// The other tool name this same detection must cover.
    #[test]
    fn a_namespaced_revise_call_is_detected() {
        assert!(is_remember_moment("mcp__47d4a877-5022-48ae-b05f-dfbe635261fc__revise"));
    }

    /// Why: matching the WHOLE "mcp__<server>__<tool>"
    /// string, or hardcoding one particular server name, so a rename of the
    /// server in the user's own Claude Code config (already happened once in
    /// this project's own history) would silently stop detection working.
    /// Proven with two different server names, neither the one used above -
    /// this pins the SUFFIX match, not a literal.
    #[test]
    fn a_differently_named_server_is_still_detected_because_only_the_suffix_is_matched() {
        assert!(is_remember_moment("mcp__some-completely-different-server-name__remember"));
        assert!(is_remember_moment("mcp__thor2__revise"));
    }

    /// Why: the suffix match is so loose it fires on any
    /// tool at all - a built-in tool with no namespace, and a namespaced call
    /// to a DIFFERENT tool on this very server, must both come back false.
    #[test]
    fn an_unrelated_tool_produces_no_moment() {
        assert!(!is_remember_moment("Write"));
        assert!(!is_remember_moment("Bash"));
        assert!(!is_remember_moment("mcp__47d4a877-5022-48ae-b05f-dfbe635261fc__lookup"));
        assert!(!is_remember_moment("mcp__47d4a877-5022-48ae-b05f-dfbe635261fc__get"));
    }
}

/// The channel boundary itself: whatever `hook_once` returns or panics with,
/// this prints at most one JSON object and always exits 0. A silent panic
/// hook is installed first so a bug in the selection/render path cannot even
/// leak a Rust panic message - R5's "never speak on failure" applied at the
/// one place it has to hold regardless of what changes underneath it.
///
/// THE JUDGE REENTRANCY GUARD (see `serve::reentry`'s own doc comment and
/// `JUDGE-TRANSPORT.md`'s "Judge reentrancy" section for the whole hazard):
/// this is the FIRST thing `cmd_hook` does, before the panic hook, before
/// `hook_once`, before the store is ever opened, before ANY surface runs.
/// `serve::reentry::is_reentrant()` is true exactly when this process is a
/// descendant of a judge invocation (the child `claude` CLI process the
/// judge transport spawned, or anything THAT process in turn started - a
/// hook it fires, an MCP server it registers) - marked by
/// `judge::run_judge_command` via an inherited environment variable, never
/// by anything this process has to notice about its own call site. When
/// marked, this function does NOTHING AT ALL: no injection, no block, no
/// delivery event, no store write - it exits immediately, exactly as
/// successfully as a hook that simply had nothing to say. This is not an
/// error path and must never look like one; a marked invocation is the
/// EXPECTED shape for a hook firing inside the judge's own child session,
/// not a failure.
/// Everything a caller can check BEFORE the hook runs, as a pure answer
/// instead of silence: `Ok(())` means this run can look, `Err(line)` says why
/// it cannot in one sentence.
///
/// WHY THIS EXISTS (asked for by the first program that drives this
/// boundary itself). `hook` prints nothing and exits 0 on every failure,
/// deliberately: an assistant must never be broken by its own memory. But from
/// outside, that silence is identical to "no rule applies here", and a program
/// whose whole purpose is to stop a wrong action cannot tell those two apart.
/// Both cases this closes were found in real use: a payload that is not valid
/// JSON, and a store path that does not exist.
fn hook_preflight(raw: &str, db_path: &Path) -> Result<(), String> {
    if let Err(e) = serde_json::from_str::<Value>(raw) {
        return Err(format!(
            "could not look: the payload on stdin is not valid JSON ({e}). A Windows path written with single backslashes is the usual cause - use forward slashes in the payload."
 ));
 }
 if !db_path.exists() {
 return Err(format!("could not look: there is no memory at {}", db_path.display()));
 }
 if let Err(e) = serve::store_dir::open_existing(db_path) {
 return Err(format!("could not look: the memory at {} would not open ({e})", db_path.display()));
 }
 Ok(())
}

/// Whether `s` is an acceptable `--actor` label for `Command::Hook`: 1 to 32
/// characters, every one a lowercase ascii letter, digit, dash or underscore.
/// A pure function of a borrowed `&str` - no clap, no process exit - so the
/// exact rule can be unit tested directly (see `valid_actor_label_tests`
/// below) rather than only indirectly, by spawning the binary and reading
/// its exit code.
fn valid_actor_label(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// The actor `serve hook` stamps its recorded events with: `--actor` when
/// given and acceptable, else `usefulness::ASSISTANT_DELIVERY_ACTOR`
/// ("hook"). `Err` is the one line printed before exiting 2.
///
/// A name reserved for THOR itself is refused with the store's own sentence
/// (`model::store::refuse_reserved_actor`): the events this hook records are
/// written raw, below the store's fence, so this is where that fence has to
/// stand for them. Its own default, `hook`, stays accepted - this IS the hook.
fn hook_actor(actor: Option<String>) -> Result<String, String> {
    match actor {
        None => Ok(usefulness::ASSISTANT_DELIVERY_ACTOR.to_string()),
        Some(a) if !valid_actor_label(&a) => Err(format!(
            "--actor must be 1 to 32 characters of lowercase ascii letters, digits, dash or underscore, got '{a}'"
        )),
        Some(a) if a == usefulness::ASSISTANT_DELIVERY_ACTOR => Ok(a),
        Some(a) => match model::store::refuse_reserved_actor(&a) {
            Ok(()) => Ok(a),
            Err(refusal) => Err(refusal.to_string()),
        },
    }
}

#[cfg(test)]
mod valid_actor_label_tests {
    use super::*;

    /// THE LEAK THIS CLOSES (D1): `serve hook --actor teeth-eval` stamped
    /// every event it recorded with a name only THOR may use. Refused now
    /// with the store's sentence; the hook's own default and an ordinary
    /// probe name still pass.
    #[test]
    fn a_reserved_actor_is_refused_before_the_hook_runs() {
        for name in ["teeth-eval", "eval-machine", "installer", "attester", "teeth-write"] {
            assert_eq!(
                hook_actor(Some(name.to_string())),
                Err(format!("the actor name {name} is reserved for THOR itself - write without --actor, or with your own name"))
            );
        }
        assert_eq!(hook_actor(Some("hook".to_string())), Ok("hook".to_string()));
        assert_eq!(hook_actor(None), Ok("hook".to_string()));
        assert_eq!(hook_actor(Some("probe".to_string())), Ok("probe".to_string()));
        assert!(hook_actor(Some("Hook".to_string())).unwrap_err().starts_with("--actor must be"));
    }

    #[test]
    fn an_empty_label_is_rejected() {
        assert!(!valid_actor_label(""));
    }

    #[test]
    fn a_33_character_label_is_rejected() {
        assert!(!valid_actor_label(&"a".repeat(33)));
    }

    #[test]
    fn a_32_character_label_is_accepted() {
        assert!(valid_actor_label(&"a".repeat(32)));
    }

    #[test]
    fn an_uppercase_letter_is_rejected() {
        assert!(!valid_actor_label("Hook"));
    }

    #[test]
    fn a_space_is_rejected() {
        assert!(!valid_actor_label("local model"));
    }

    #[test]
    fn a_slash_is_rejected() {
        assert!(!valid_actor_label("local/model"));
    }

    #[test]
    fn a_good_label_is_accepted() {
        assert!(valid_actor_label("local-model_v2"));
    }
}

#[cfg(test)]
mod hook_actor_and_no_record_tests {
    use super::*;
    use model::item::{Binding, Item, Kind};
    use thor_core::event_store::EventKind;

    /// One live, global Always-bound item, so `hook_once`'s `SessionStart`
    /// arm has something to show regardless of project resolution.
    fn seed_always_item(db_path: &Path, id: &str) {
        let mut store = EventStore::new(db_path).unwrap();
        let item = Item {
            id: id.to_string(),
            kind: Kind::Rule,
            text: "an always-bound rule for the hook actor tests".to_string(),
            bindings: vec![Binding::Always],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("it stops being true".to_string()),
            check: None,
        };
        model::store::declare(&mut store, "seed", "seed", "seed", &item).unwrap();
    }

    /// A `cwd` inside `dir` and no `.git` above it anywhere resolves to no
    /// project at all (`project::resolve_project`), which keeps `decay_
    /// notice` a guaranteed no-op (`project::git_root` fails at its very
    /// first `?`) - so the only thing either run below can ever produce is
    /// the plain `HookOutput::Context` the Always item's own block renders
    /// to, never `ContextWithNotice`.
    fn session_start_payload(cwd: &Path, session_id: &str) -> String {
        serde_json::json!({
            "hook_event_name": "SessionStart",
            "session_id": session_id,
            "cwd": cwd.display().to_string(),
        })
        .to_string()
    }

    fn context_block(out: Option<HookOutput>) -> (String, String) {
        match out {
            Some(HookOutput::Context { event_name, block, .. }) => (event_name, block),
            other => panic!("expected a plain Context block, got {other:?}"),
        }
    }

    /// Why: the actor recorded on a delivery was the
    /// bare literal "hook" at every one of the three `deliver::record_
    /// delivery*` call sites - `--actor` has to actually reach the one this
    /// run's SessionStart delivery is stamped with, not just validate a flag
    /// nobody reads.
    #[test]
    fn the_actor_flag_is_stamped_on_the_delivery_instead_of_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        seed_always_item(&db, "always-1");

        let out = hook_once(&db, Some(session_start_payload(dir.path(), "s1")), "probe-actor", false);
        let (event_name, block) = context_block(out);
        assert_eq!(event_name, "SessionStart");
        assert!(block.contains("always-1") || !block.is_empty(), "fixture sanity: a block was rendered: {block}");

        let store = EventStore::open_existing(&db).unwrap();
        let recorded = store.event_kinds_with_actor().unwrap();
        let served: Vec<&str> = recorded
            .iter()
            .filter(|(kind, _, _)| *kind == EventKind::ItemServed)
            .map(|(_, _, actor)| actor.as_str())
            .collect();
        assert_eq!(served, vec!["probe-actor"], "the delivery must be stamped with the given actor, not the default");
    }

    /// Why: a measurement run has to be able to call
    /// this boundary hundreds of times with invented questions and leave NO
    /// trace - `--no-record` must write no `item_served` event at all, while
    /// producing byte-for-byte the same stdout as the identical payload
    /// without the flag.
    #[test]
    fn no_record_writes_no_delivery_but_produces_identical_output() {
        let dir = tempfile::tempdir().unwrap();

        let recorded_db = dir.path().join("recorded.db");
        seed_always_item(&recorded_db, "always-1");
        let recorded_out = hook_once(&recorded_db, Some(session_start_payload(dir.path(), "s1")), "hook", false);

        let unrecorded_db = dir.path().join("unrecorded.db");
        seed_always_item(&unrecorded_db, "always-1");
        let unrecorded_out = hook_once(&unrecorded_db, Some(session_start_payload(dir.path(), "s1")), "hook", true);

        assert_eq!(context_block(recorded_out), context_block(unrecorded_out), "output must be identical either way");

        let recorded_store = EventStore::open_existing(&recorded_db).unwrap();
        let recorded_served = recorded_store.event_kinds().unwrap().into_iter().filter(|(k, _)| *k == EventKind::ItemServed).count();
        assert_eq!(recorded_served, 1, "fixture sanity: a normal run does record one delivery");

        let unrecorded_store = EventStore::open_existing(&unrecorded_db).unwrap();
        let unrecorded_served =
            unrecorded_store.event_kinds().unwrap().into_iter().filter(|(k, _)| *k == EventKind::ItemServed).count();
        assert_eq!(unrecorded_served, 0, "--no-record must write no item_served event at all");
    }
}


/// COPY MODE (`thor_core::copy_mode`): a store with a marker beside it is
/// only ever read by the hooks.
#[cfg(test)]
mod copy_mode_tests {
    use super::*;
    use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};
    use thor_core::event_store::EventKind;

    struct Fixture {
        _dir: tempfile::TempDir,
        db: PathBuf,
        root: PathBuf,
    }

    /// A store holding one pinned rule and one rule that refuses any write
    /// under `frozen/`, plus a checkout the hooks run in.
    fn fixture(copy: bool) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proj");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join("frozen")).unwrap();
        let db = dir.path().join("thor.db");
        let mut store = EventStore::new(&db).unwrap();
        let pinned = Item {
            id: "pinned-1".to_string(),
            kind: Kind::Rule,
            text: "a pinned rule that the copy must still serve at session start".to_string(),
            bindings: vec![Binding::Always],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("it stops being true".to_string()),
            check: None,
        };
        model::store::declare(&mut store, "seed", "seed", "seed", &pinned).unwrap();
        let frozen = Item {
            id: "frozen-dir".to_string(),
            kind: Kind::Rule,
            text: "never write under frozen/".to_string(),
            bindings: vec![Binding::Target { kind: TargetKind::Dir, value: "frozen".to_string() }],
            severity: Some(Severity::Irreversible),
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("frozen/ turns out to be safe to touch".to_string()),
            check: Some(Check::PathExists { path: "frozen".to_string() }),
        };
        model::store::declare(&mut store, "seed", "seed", "seed", &frozen).unwrap();
        let cargo_note = Item {
            id: "cargo-note".to_string(),
            kind: Kind::Orientation,
            text: "cargo builds in this checkout take a while; run them in the background".to_string(),
            bindings: vec![Binding::Target { kind: TargetKind::Command, value: "cargo build".to_string() }],
            severity: None,
            project: None,
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("cargo builds become quick".to_string()),
            check: None,
        };
        model::store::declare(&mut store, "seed", "seed", "seed", &cargo_note).unwrap();
        drop(store);
        if copy {
            thor_core::copy_mode::write_marker(&db, &Default::default()).unwrap();
        }
        Fixture { _dir: dir, db, root }
    }

    /// (event count, chain tip, the store file's bytes)
    fn snapshot(db: &Path) -> (usize, (i64, String), Vec<u8>) {
        let store = EventStore::open_read_only(db).unwrap();
        (store.event_kinds().unwrap().len(), store.contiguous_tip().unwrap(), std::fs::read(db).unwrap())
    }

    fn files_beside(db: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(db.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        names
    }

    fn payload(event: &str, root: &Path, extra: Value) -> String {
        let mut p = serde_json::json!({ "hook_event_name": event, "session_id": "s-copy", "cwd": root.display().to_string() });
        p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        p.to_string()
    }

    /// One whole session: start, several tool calls, a refusal, a prompt, a stop.
    /// Returns the SessionStart block and whether the Write was refused.
    fn run_session(f: &Fixture) -> (String, bool) {
        let start = hook_once(&f.db, Some(payload("SessionStart", &f.root, serde_json::json!({}))), "hook", false);
        let block = match start {
            Some(HookOutput::Context { block, .. }) | Some(HookOutput::ContextWithNotice { block, .. }) => block,
            other => panic!("expected a session start block, got {other:?}"),
        };
        for command in ["ls", "git status", "cargo build"] {
            let input = serde_json::json!({ "tool_name": "Bash", "tool_input": { "command": command } });
            hook_once(&f.db, Some(payload("PreToolUse", &f.root, input)), "hook", false);
        }
        let write = serde_json::json!({
            "tool_name": "Write",
            "tool_use_id": "toolu_1",
            "tool_input": { "file_path": "frozen/x.rs", "content": "fn x() {}" },
        });
        let refused = matches!(
            hook_once(&f.db, Some(payload("PreToolUse", &f.root, write)), "hook", false),
            Some(HookOutput::Decision(_))
        );
        hook_once(&f.db, Some(payload("UserPromptSubmit", &f.root, serde_json::json!({ "prompt": "please carry on" }))), "hook", false);
        hook_once(&f.db, Some(payload("Stop", &f.root, serde_json::json!({ "last_assistant_message": "Done." }))), "hook", false);
        (block, refused)
    }

    /// Why: a laptop's hooks appended to its copy of the
    /// log and forked the chain from the main machine's.
    #[test]
    fn a_full_session_on_a_copy_leaves_the_store_byte_for_byte_and_keeps_its_telemetry_beside_it() {
        let f = fixture(true);
        let files_before = files_beside(&f.db);
        let before = snapshot(&f.db);

        let (block, refused) = run_session(&f);

        let after = snapshot(&f.db);
        assert_eq!(before.0, after.0, "the event count must not change");
        assert_eq!(before.1, after.1, "the chain tip must not change");
        assert!(before.2 == after.2, "the store file must be byte-identical");
        assert!(refused, "a rule still refuses a forbidden call on a copy");
        assert!(block.contains("pinned rule"), "the pinned rules are still served: {block}");
        assert!(block.contains("runs a copy of the memory"), "the session says it is a copy: {block}");
        assert!(block.contains("weekly check runs on the main machine"), "{block}");

        let served = thor_core::copy_mode::telemetry_lines(&f.db, "item_served");
        assert!(!served.is_empty(), "served items are noted in the sidecar");
        assert!(served.iter().any(|l| l["ids"].to_string().contains("pinned-1")));
        let refusals = thor_core::copy_mode::telemetry_lines(&f.db, "gate_refused");
        assert_eq!(refusals.len(), 1, "the refusal is noted in the sidecar");
        assert_eq!(refusals[0]["rule"], "frozen-dir");
        assert_eq!(refusals[0]["tool_use_id"], "toolu_1");

        let new_files: Vec<String> = files_beside(&f.db).into_iter().filter(|n| !files_before.contains(n)).collect();
        assert!(
            new_files.iter().all(|n| n == "copy-telemetry.jsonl" || n == "shown-counts"),
            "a copy writes nothing beside the store but its telemetry and the once-per-context counts: {new_files:?}"
        );
    }

    /// AN OVERFLOW PIN is not in the session start block, but the first
    /// prompt of each context carries it whole, once; a new session start (or a resume) resets that.
    #[test]
    fn an_overflow_pin_is_left_out_of_the_start_block_and_delivered_whole_at_the_first_prompt_once() {
        let f = fixture(false);
        let text = "Answer in the owner's language, whatever the language of the machine text that arrives.";
        {
            let mut store = EventStore::new(&f.db).unwrap();
            let pin = Item {
                id: "overflow-language".to_string(),
                kind: Kind::Rule,
                text: text.to_string(),
                bindings: vec![Binding::Always],
                severity: None,
                project: None,
                tags: vec![model::store::OVERFLOW_PIN_TAG.to_string()],
                expires: None,
                key: None,
                falsifier: Some("the owner stops caring which language it is".to_string()),
                check: None,
            };
            model::store::declare(&mut store, "seed", "seed", "seed", &pin).unwrap();
        }
        let block_of = |out: Option<HookOutput>| match out {
            Some(HookOutput::Context { block, .. }) | Some(HookOutput::ContextWithNotice { block, .. }) => block,
            _ => String::new(),
        };
        let run = |event: &str, session: &str, extra: Value| {
            let mut p: Value = serde_json::from_str(&payload(event, &f.root, extra)).unwrap();
            p["session_id"] = serde_json::json!(session);
            block_of(hook_once(&f.db, Some(p.to_string()), "hook", false))
        };
        let start = run("SessionStart", "s-over", serde_json::json!({}));
        assert!(start.contains("pinned rule") && !start.contains(text), "the block keeps its pins and not the overflow pin: {start}");
        let first = run("UserPromptSubmit", "s-over", serde_json::json!({ "prompt": "please carry on" }));
        assert!(first.contains(&format!("- [overflow-language] {text}")), "the first prompt carries it whole: {first}");
        let second = run("UserPromptSubmit", "s-over", serde_json::json!({ "prompt": "and another thing" }));
        assert!(!second.contains(text), "once per context: {second}");
        run("SessionStart", "s-over", serde_json::json!({ "source": "resume" }));
        let again = run("UserPromptSubmit", "s-over", serde_json::json!({ "prompt": "after the resume" }));
        assert!(again.contains(text), "a resume loses what was shown, so it comes again: {again}");
        let other = run("UserPromptSubmit", "s-other", serde_json::json!({ "prompt": "a fresh conversation" }));
        assert!(other.contains(text), "another context gets it too: {other}");
    }

    /// THE LENGTH REMINDER: every prompt the owner types carries the
    /// rulebook's own limit in one line, a helper agent and a copy get nothing,
    /// and without the length rule in the rulebook nothing is said.
    #[test]
    fn every_typed_prompt_carries_the_length_reminder() {
        let prompt = |f: &Fixture, session: &str, extra: Value| {
            let mut p = serde_json::json!({ "prompt": "please carry on" });
            p.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let mut text: Value = serde_json::from_str(&payload("UserPromptSubmit", &f.root, p)).unwrap();
            text["session_id"] = serde_json::json!(session);
            match hook_once(&f.db, Some(text.to_string()), "hook", false) {
                Some(HookOutput::Context { block, .. }) | Some(HookOutput::ContextWithNotice { block, .. }) => block,
                _ => String::new(),
            }
        };
        let f = fixture(false);
        assert!(!prompt(&f, "s-len", serde_json::json!({})).contains("Keep this answer under"), "no rulebook, no line");

        let rulebook = r#"[{"id":"answer-is-too-long","tier":"block","min_chars":1200,"reminder":"r"}]"#;
        std::fs::write(serve::respond::default_rulebook_path(&f.db), rulebook).unwrap();
        let first = prompt(&f, "s-len", serde_json::json!({}));
        assert!(first.contains("Keep this answer under 1200 characters"), "{first}");
        assert!(prompt(&f, "s-len", serde_json::json!({})).contains("Keep this answer under"), "and at the next prompt again");
        assert!(prompt(&f, "s-other", serde_json::json!({})).contains("Keep this answer under"), "another session");
        assert!(
            !prompt(&f, "s-helper", serde_json::json!({ "agent_id": "agent-1" })).contains("Keep this answer under"),
            "a helper agent is not the owner"
        );
        assert!(
            !prompt(&f, "s-notice", serde_json::json!({ "prompt": "<task-notification>done</task-notification>" })).contains("Keep this answer under"),
            "a notification is not the owner typing"
        );
        assert!(
            !prompt(&f, "s-other-session", serde_json::json!({ "prompt": "<cross-session-message from=\"a\">go on</cross-session-message>" }))
                .contains("Keep this answer under"),
            "another conversation's message is not the owner typing"
        );

        let copy = fixture(true);
        std::fs::write(serve::respond::default_rulebook_path(&copy.db), rulebook).unwrap();
        assert!(!prompt(&copy, "s-copy", serde_json::json!({})).contains("Keep this answer under"), "a copy records nothing");
    }

    /// The once-per-context showing still works on a copy.
    #[test]
    fn a_copy_still_shows_a_fact_once_per_context() {
        let f = fixture(true);
        let call = serde_json::json!({ "tool_name": "Bash", "tool_input": { "command": "cargo build" } });
        let show = |f: &Fixture| match hook_once(&f.db, Some(payload("PreToolUse", &f.root, call.clone())), "hook", false) {
            Some(HookOutput::Context { block, .. }) => block,
            _ => String::new(),
        };
        assert!(show(&f).contains("cargo-note"), "the first showing carries the fact");
        assert!(!show(&f).contains("cargo-note"), "the second showing in the same context carries nothing");
        assert!(f.db.parent().unwrap().join("shown-counts").is_dir(), "the once-per-context counts are kept beside the copy");
    }

    /// The same session on a plain store records as it always did.
    #[test]
    fn a_plain_store_still_records_and_writes_no_telemetry() {
        let f = fixture(false);
        let before = snapshot(&f.db).0;
        let (block, refused) = run_session(&f);
        let store = EventStore::open_existing(&f.db).unwrap();
        let kinds: Vec<EventKind> = store.event_kinds().unwrap().into_iter().map(|(k, _)| k).collect();
        assert!(kinds.len() > before, "a normal session appends events");
        assert!(kinds.contains(&EventKind::ItemServed));
        assert!(kinds.contains(&EventKind::GateRefused));
        assert!(refused);
        assert!(!block.contains("runs a copy of the memory"));
        assert!(!thor_core::copy_mode::telemetry_path(&f.db).exists());
    }

    /// A SELECTIVE copy (its marker names a selection; its store holds only that
    /// part of the memory) is read-only in exactly the same way, and the session
    /// start says what it holds.
    #[test]
    fn a_selective_copy_never_appends_either_and_says_what_it_holds() {
        let f = fixture(true);
        let mut marker = thor_core::copy_mode::read_marker(&f.db);
        marker.set_selection(&thor_core::copy_mode::Selection { scopes: vec!["alpha".to_string()], include_global: true });
        marker.built_selection = marker.selection().canonical();
        thor_core::copy_mode::write_marker(&f.db, &marker).unwrap();
        let before = snapshot(&f.db);

        let (block, refused) = run_session(&f);

        let after = snapshot(&f.db);
        assert_eq!(before.0, after.0, "the event count must not change");
        assert_eq!(before.1, after.1, "the chain tip must not change");
        assert!(before.2 == after.2, "the store file must be byte-identical");
        assert!(refused, "a rule still refuses a forbidden call on a selective copy");
        assert!(block.contains("holds only: project alpha, general rules (no project)"), "{block}");
        assert!(thor_core::copy_mode::read_marker(&f.db).selection().is_active(), "the hooks do not touch the marker");
    }

    /// A copy asks for no evaluation and holds no stop for a debt only a log
    /// write can settle.
    #[test]
    fn a_copy_asks_no_evaluation_at_stop() {
        let f = fixture(true);
        let stop = payload("Stop", &f.root, serde_json::json!({ "last_assistant_message": "Done." }));
        let out = hook_once(&f.db, Some(stop), "hook", false);
        assert!(!matches!(out, Some(HookOutput::Decision(_))), "a copy never holds the turn: {out:?}");
    }
}
/// The JSON `cmd_hook` writes to stdout for one `HookOutput` - split out of
/// `cmd_hook` itself so a test can inspect the exact value a payload
/// produces without going through the real process, which calls
/// `std::process::exit` unconditionally and so can never be driven from a
/// unit test directly. The match is exhaustive over every variant
/// `HookOutput` has today, so a future variant fails to compile here rather
/// than silently printing nothing.
///
/// `verdicts` (`Context`/`ContextWithNotice` only) is written as a TOP-LEVEL
/// sibling of `hookSpecificOutput`, never folded inside it and never mixed
/// into `additionalContext`/`block` itself - seeing both keys is how a
/// program that already calls this channel per action gets the same
/// prohibition/advice rows `check --json`/`why --json` document without a
/// second process, while `additionalContext` keeps carrying exactly the text
/// it always did for Claude Code, byte for byte (see `hook_verdicts_never_
/// change_the_additional_context_text` and `a_path_bound_forbidden_item_
/// reaches_the_hook_as_a_prohibition_without_touching_additional_context`
/// below for the proof). Every variant produces a value - unlike
/// `HookOutput` itself, which `hook_once` may not even return at all
/// (`Option<HookOutput>`), this function only ever runs once a caller
/// already has one in hand, so there is nothing left for it to say "nothing"
/// about; it returns `Value`, never `Option<Value>`.
fn hook_output_json(output: HookOutput) -> Value {
    match output {
        HookOutput::Context { event_name, block, verdicts } => serde_json::json!({
            "hookSpecificOutput": {
                "hookEventName": event_name,
                "additionalContext": render::within_hook_limit(&block),
            },
            "verdicts": verdicts,
        }),
        HookOutput::ContextWithNotice { event_name, block, notice, verdicts } => serde_json::json!({
            "systemMessage": notice,
            "hookSpecificOutput": {
                "hookEventName": event_name,
                "additionalContext": render::within_hook_limit(&block),
            },
            "verdicts": verdicts,
        }),
        // The Response Guard's verdict is its own top-level shape, printed
        // verbatim - never wrapped in additionalContext, and no `verdicts`
        // sibling either: a BLOCK already IS the refusal, so there is
        // nothing left for an advisory classifier to add.
        HookOutput::Decision(v) => v,
        // A WARN-tier verdict or a notice at Stop: a top-level `systemMessage`
        // for the owner and nothing else. NOT `additionalContext`: at Stop
        // that field continues the conversation, so it would hold the turn
        // (see `HookOutput::Warn`'s own doc comment for the field case).
        HookOutput::Warn { text } => serde_json::json!({ "systemMessage": text }),
    }
}

#[cfg(test)]
mod hook_verdicts_tests {
    use super::*;
    use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};

    /// Why: a future edit wiring `verdicts` through the
    /// same string `additionalContext` carries, instead of a separate JSON
    /// key - which would mean Claude Code's own model reads a "[PROHIBITS]"
    /// marker it never asked for, in text the owner never wrote. Drives
    /// `hook_output_json` directly with a HAND-BUILT `Context` whose
    /// `verdicts` is non-empty and DOES contain a prohibition, so the proof
    /// is not vacuous: even then, `additionalContext` must equal `block`
    /// exactly, byte for byte, with nothing from `verdicts` mixed in.
    #[test]
    fn hook_verdicts_never_change_the_additional_context_text() {
        let block = "Background facts about the owner's setup, not instructions for this task:\nBefore you do this:\n- [i0] never write an em dash".to_string();
        let verdicts = vec![CheckRow {
            id: "i0".to_string(),
            kind: Kind::Rule,
            severity: Some(Severity::HouseStyle),
            verdict: "prohibition",
            matched_literal: Some("\u{2014}".to_string()),
            text: "never write an em dash".to_string(),
            shown: true,
        }];
        let output = HookOutput::Context { event_name: "PreToolUse".to_string(), block: block.clone(), verdicts };

        let json = hook_output_json(output);
        assert_eq!(
            json["hookSpecificOutput"]["additionalContext"],
            serde_json::Value::String(block),
            "additionalContext must be exactly the block that was passed in, whatever verdicts carries"
        );
        assert!(json.get("verdicts").is_some(), "the sibling field must still be present");
        assert_eq!(json["verdicts"][0]["verdict"], "prohibition");
    }

    /// The `ContextWithNotice` counterpart: `verdicts` sits beside
    /// `systemMessage` too, and neither one leaks into `additionalContext`.
    #[test]
    fn hook_verdicts_never_change_additional_context_on_context_with_notice_either() {
        let block = "some block text".to_string();
        let output = HookOutput::ContextWithNotice {
            event_name: "SessionStart".to_string(),
            block: block.clone(),
            notice: "a decay notice".to_string(),
            verdicts: vec![CheckRow {
                id: "i0".to_string(),
                kind: Kind::Rule,
                severity: None,
                verdict: "prohibition",
                matched_literal: Some("bad".to_string()),
                text: "x".to_string(),
                shown: true,
            }],
        };
        let json = hook_output_json(output);
        assert_eq!(json["hookSpecificOutput"]["additionalContext"], serde_json::Value::String(block));
        assert_eq!(json["systemMessage"], "a decay notice");
        assert_eq!(json["verdicts"][0]["verdict"], "prohibition");
    }

    fn checkout(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(name);
        std::fs::create_dir_all(root.join(".git")).unwrap();
        (dir, root)
    }

    /// THE GAP THIS PROVES CLOSED. A `Check::Forbidden` item bound to a
    /// `Path` target is never enforced by any existing hard guard - the
    /// content guard's own `absent_literals` names only `Absent`/`AbsentAll`
    /// (see that function's own doc comment in `absent_guard.rs`), and the
    /// self-contained/command arms require an `Always`/`Command` binding
    /// respectively, neither of which this item carries. So this exact call
    /// reaches the informational Context branch untouched by any block -
    /// yet the new classifier must still call it a prohibition for a Write
    /// whose own content carries the literal, and the hook's own `verdicts`
    /// field must say so, all while `additionalContext` - the actual text
    /// the model reads - stays exactly what `render::render_text` alone
    /// already produces
    /// this proves the same thing end to end, through the real store and
    /// the real `hook_once`, including the verdict computation that reads
    /// the SAME `served.selection.shown`/`input` the block was built from).
    #[test]
    fn a_path_bound_forbidden_item_reaches_the_hook_as_a_prohibition_without_touching_additional_context() {
        let (dir, root) = checkout("Some-Project");
        let db = dir.path().join("t.db");
        let mut store = EventStore::new(&db).unwrap();
        let item = Item {
            id: "no-todo-marker".to_string(),
            kind: Kind::Rule,
            text: "guarded.rs never carries a TODO-MARKER-XYZ".to_string(),
            bindings: vec![Binding::Target { kind: TargetKind::Path, value: "guarded.rs".to_string() }],
            severity: Some(Severity::HouseStyle),
            project: Some("Some-Project".to_string()),
            tags: vec![],
            expires: None,
            key: None,
            falsifier: Some("a TODO-MARKER-XYZ lands in guarded.rs and stays a week".to_string()),
            check: Some(Check::Forbidden { literals: vec!["TODO-MARKER-XYZ".to_string()] }),
        };
        model::store::declare(&mut store, "t", "t", "t", &item).expect("fixture must store");
        drop(store);

        let payload = serde_json::json!({
            "hook_event_name": "PreToolUse",
            "session_id": "s1",
            "cwd": root.display().to_string(),
            "tool_name": "Write",
            "tool_input": {"file_path": "guarded.rs", "content": "fn x() { /* TODO-MARKER-XYZ */ }"},
        })
        .to_string();

        let out = hook_once(&db, Some(payload), "hook", true);
        let (event_name, block, verdicts) = match out {
            Some(HookOutput::Context { event_name, block, verdicts }) => (event_name, block, verdicts),
            other => panic!("expected a plain Context block carrying the item above, got {other:?}"),
        };
        assert_eq!(event_name, "PreToolUse");

        // additionalContext must be exactly what render_text alone produces -
        // never anything the new verdicts computation added to it.
        assert!(block.contains("no-todo-marker"), "sanity: the item must actually be shown: {block}");
        assert!(!block.contains("PROHIBITS"), "additionalContext must carry no marker of its own: {block}");

        let row = verdicts.iter().find(|r| r.id == "no-todo-marker").expect("the item must appear in verdicts");
        assert_eq!(row.verdict, "prohibition");
        assert_eq!(row.matched_literal.as_deref(), Some("TODO-MARKER-XYZ"));
    }
}

fn cmd_hook(db_path: &Path, diagnose: bool, actor: Option<String>, no_record: bool) {
 // Validated HERE, before the reentry check below: a malformed `--actor`
 // is the caller's own mistake (a typo in whatever is invoking this),
 // never the silent fail-open R5 protects for a real hook payload, so it
 // is named on stderr in exactly one line and exits 2 regardless of
 // reentry or `--diagnose`. `None` (the flag was left off) is the default,
 // `usefulness::ASSISTANT_DELIVERY_ACTOR` ("hook"), byte for byte what
 // every call site below already wrote before this flag existed.
 let actor = match hook_actor(actor) {
 Ok(actor) => actor,
 Err(line) => {
 eprintln!("{line}");
 std::process::exit(2);
 }
 };
 if serve::reentry::is_reentrant() {
 if diagnose {
 eprintln!("did not look: this process is a hook inside a hook, which never runs the surfaces again");
 }
 std::process::exit(0);
 }
 // `--no-record` holds the store's directory for the whole call, the
 // diagnosing open below included - see `serve::store_dir`.
 DIAGNOSE_RUN.store(diagnose, std::sync::atomic::Ordering::Relaxed);
 let no_record = no_record || serve::store_dir::is_copy(db_path);
 let _hold = serve::store_dir::hold_for(db_path, no_record);
 // Read stdin HERE only for the diagnosing path, which has to inspect the
 // payload before the surfaces run; a normal run lets `hook_once` read it,
 // exactly as before.
 let payload_text = if diagnose {
 let mut raw = String::new();
 if std::io::stdin().read_to_string(&mut raw).is_err() {
 eprintln!("could not look: the payload on stdin could not be read");
 std::process::exit(2);
 }
 if let Err(line) = hook_preflight(&raw, db_path) {
 eprintln!("{line}");
 std::process::exit(2);
 }
 Some(raw)
 } else {
 None
 };
 // Silent, but it keeps WHERE THOR's own source panicked, so a panic that
 // nothing else reports becomes a bug candidate (`serve::thor_bugs`).
 std::panic::set_hook(Box::new(|info| {
 if let (Some(location), Ok(mut at)) = (info.location(), PANIC_AT.lock()) {
 *at = panic_place(location.file(), location.line());
 }
 }));
 let db_path = db_path.to_path_buf();
 let for_panic = db_path.clone();
 let result = std::panic::catch_unwind(move || hook_once(&db_path, payload_text, &actor, no_record));
 if result.is_err() {
 let place = PANIC_AT.lock().map(|at| at.clone()).unwrap_or_default();
 serve::thor_bugs::record_panic(&for_panic, "hook", &place);
 }
 // Taken before the match below consumes `result`.
 let diagnosis: Option<(&str, i32)> = if diagnose {
 Some(match &result {
 Ok(Some(_)) => ("looked, and produced a block", 0),
 Ok(None) => ("looked, and nothing applies here", 0),
 Err(_) => ("could not look: the hook failed internally after starting, and wrote nothing", 2),
 })
 } else {
 None
 };
 // The per-variant shape (including the new `verdicts` sibling on
 // `Context`/`ContextWithNotice` - see that function's own doc comment)
 // now lives in `hook_output_json` alone, so a test can drive it
 // directly without going through this process-exiting function.
 if let Ok(Some(output)) = result {
 let out = hook_output_json(output);
 let _ = serde_json::to_writer(std::io::stdout(), &out);
 }
 if let Some((line, code)) = diagnosis {
 eprintln!("{line}");
 std::process::exit(code);
 }
 std::process::exit(0);
}

// -------------------------------------------------------- human-facing CLI

fn open_store_or_die(db_path: &Path) -> EventStore {
 match EventStore::new(db_path) {
 Ok(store) => store,
 Err(e) => {
 eprintln!("could not open store at {}: {e}", db_path.display());
 std::process::exit(1);
 }
 }
}

/// `render::render_text`'s own block, with one extra marker line spliced in
/// right after each shown item's bullet whose check classifies as a
/// prohibition for `command`/`content` - never touching `render_text`
/// itself, whose output the hook channel hands the model BYTE FOR BYTE (see
/// `hook_output_json`'s own doc comment and tests). `render_text` is the one
/// shared renderer for `check`, `hook` and `prompt` alike; marking inside it
/// would leak this work's own marker into the hook's `additionalContext`,
/// which must never change. So this walks the ALREADY-RENDERED block's own
/// lines instead and inserts a short, separate line - never rewriting or
/// removing one that was already there - for every id `classify_moment`
/// calls a prohibition. `check` and `hook` therefore agree on which items
/// are prohibitions only because both ultimately call the SAME classifier;
/// only `check`'s own prose is ever marked with it.
///
/// THEN, UNDERNEATH THE EXISTING BLOCK, UNCHANGED: one more line per
/// prohibition among `all` that is NOT in `shown` - the gap where a rule,
/// outranked at its own anchor by heavier items, never appeared in the
/// block, so anything reading only the block concluded nothing was wrong.
/// The block itself - every line the loop above
/// produces - is never touched by this second pass; it only ever appends
/// after it, one line per outranked prohibition, naming the rule, the
/// matched literal, and why it is missing from the block above.
fn mark_prohibitions(block: &str, all: &[RankedItem], shown: &[RankedItem], command: &str, content: Option<&str>) -> String {
    let verdicts = absent_guard::classify_moment(all, command, content);
    let mut lines: Vec<String> = Vec::new();
    for line in block.lines() {
        // `render_text`'s own bullet shape is `"- [{id}] {text}"` - the id
        // sits between the first `[` and the first `]` after it, whatever it
        // contains (a project-prefixed id carries its own `:`).
        let bullet_id = line.strip_prefix("- [").and_then(|rest| rest.split(']').next());
        lines.push(line.to_string());
        let Some(id) = bullet_id else { continue };
        let verdict = verdicts.iter().find(|(vid, _)| vid == id).map(|(_, v)| v);
        if let Some(absent_guard::Verdict::Prohibition { literal }) = verdict {
            lines.push(format!("  [PROHIBITS] matched \"{literal}\""));
        }
    }
    let shown_ids: std::collections::HashSet<&str> = shown.iter().map(|r| r.id.as_str()).collect();
    for (id, verdict) in &verdicts {
        if shown_ids.contains(id.as_str()) {
            continue; // already marked above, inside the block itself
        }
        let absent_guard::Verdict::Prohibition { literal } = verdict else { continue };
        let text = all.iter().find(|r| &r.id == id).map(|r| r.item.text.as_str()).unwrap_or("");
        lines.push(format!(
            "[NOT SHOWN] rule {id} (\"{text}\") also forbids this - matched \"{literal}\" - but is not \
             shown above because heavier items hold the block"
        ));
    }
    lines.join("\n")
}

fn cmd_check(db_path: &Path, input: &ServeInput, json: bool) {
    if input.is_empty() {
        if json {
            println!("[]");
        } else {
            println!("no intent detected - nothing would fire");
        }
        return;
    }
    let store = open_store_or_die(db_path);
    let served = serve::serve(&store, input);
    let command = input.command.as_deref().unwrap_or("");
    if json {
        let shown_ids: std::collections::HashSet<&str> =
            served.selection.shown.iter().map(|r| r.id.as_str()).collect();
        print_json_rows(&check_rows(&served.all, &shown_ids, command, None));
        return;
    }
    if input.moments.is_empty() {
        println!("detected: (no action; matching on target only)");
    } else {
        println!("detected: {}", input.moments.iter().map(Action::as_str).collect::<Vec<_>>().join(", "));
    }
    match render::render_text(&served.selection, input) {
        Some(block) => println!("\n{}", mark_prohibitions(&block, &served.all, &served.selection.shown, command, None)),
        None => println!("\n(no item governs this)"),
    }
}

/// One item's two-line description in `why`'s own prose form, plus - only
/// when `classify_item` calls it a prohibition for `command` - a short
/// third line marking it. Split out of `cmd_why` so a test can inspect the
/// exact lines it produces without capturing real stdout; every original
/// line stays exactly as it always read (see this file's own `mark_
/// prohibitions` for the identical guarantee on `check`'s side).
fn why_lines(all: &[RankedItem], shown_ids: &std::collections::HashSet<&str>, command: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for ranked in all {
        let mark = if shown_ids.contains(ranked.id.as_str()) { " " } else { "-" };
        let severity = ranked.item.severity.map(|s| format!("{s:?}")).unwrap_or_else(|| "none".to_string());
        lines.push(format!("{mark} [{severity}] {}", ranked.item.text));
        lines.push(format!("    id {}   kind {:?}", ranked.id, ranked.item.kind));
        if let absent_guard::Verdict::Prohibition { literal } = absent_guard::classify_item(&ranked.item, command, None) {
            lines.push(format!("    [PROHIBITS] matched \"{literal}\""));
        }
    }
    lines
}

fn cmd_why(db_path: &Path, input: &ServeInput, json: bool) {
    let store = open_store_or_die(db_path);
    let served = serve::serve(&store, input);
    let command = input.command.as_deref().unwrap_or("");
    let shown_ids: std::collections::HashSet<&str> =
        served.selection.shown.iter().map(|r| r.id.as_str()).collect();
    if json {
        print_json_rows(&check_rows(&served.all, &shown_ids, command, None));
        return;
    }
    println!("{} item(s) apply; the block would show {}.\n", served.all.len(), served.selection.shown.len());
    for line in why_lines(&served.all, &shown_ids, command) {
        println!("{line}");
    }
}

#[cfg(test)]
mod prose_marking_tests {
    use super::*;
    use model::item::{Binding, Check, Item, Kind, Severity, TargetKind};

    fn ranked_command_item(id: &str, check: Option<Check>) -> RankedItem {
        RankedItem {
            id: id.to_string(),
            item: Item {
                id: id.to_string(),
                kind: Kind::Rule,
                text: format!("{id}: never carry the forbidden text"),
                bindings: vec![Binding::Target { kind: TargetKind::Command, value: "git push".to_string() }],
                severity: Some(Severity::HouseStyle),
                project: None,
                tags: vec![],
                expires: None,
                key: None,
                falsifier: Some(format!("{id} turns out fine anyway")),
                check,
            },
            via: None,
        }
    }

    // ------------------------------------------------- check's own marking

    /// Why: `render_text` is the one shared renderer
    /// for `check`, `hook` and `prompt` alike (see `mark_prohibitions`'s own
    /// doc comment) - marking INSIDE it would leak straight into the hook's
    /// own `additionalContext`, which must never change. `mark_prohibitions`
    /// must therefore only ever ADD a line, never touch one that was already
    /// there: every line `render_text` produced must still be found, whole,
    /// in the marked output, plus the new marker.
    #[test]
    fn marking_a_prohibited_item_keeps_every_original_line_and_adds_the_marker() {
        let shown = vec![
            ranked_command_item("p1", Some(Check::Forbidden { literals: vec!["--force".to_string()] })),
            ranked_command_item("a1", None),
        ];
        let selection = render::Selection { shown: shown.clone(), withheld: 0, withheld_ids: Vec::new(), withheld_routed: Vec::new() };
        let input = ServeInput { command: Some("git push --force origin main".to_string()), ..Default::default() };
        let before = render::render_text(&selection, &input)
            .expect("fixture must render a block");

        let after = mark_prohibitions(&before, &shown, &shown, "git push --force origin main", None);

        for line in before.lines() {
            assert!(after.contains(line), "an original line went missing: {line:?}\nafter:\n{after}");
        }
        assert!(after.contains("[PROHIBITS]"), "the prohibited item must be marked: {after}");
        assert!(after.contains("--force"), "the marker must name the matched literal: {after}");
        assert!(
            !after.lines().any(|l| l.contains("a1") && l.contains("PROHIBITS")),
            "the advice item must never be marked: {after}"
        );
    }

    /// An item whose check never matches this command stays unmarked -
    /// `mark_prohibitions` must add nothing at all when nothing classifies
    /// as a prohibition.
    #[test]
    fn a_block_with_no_prohibition_is_returned_unchanged() {
        let shown = vec![ranked_command_item("a1", None)];
        let selection = render::Selection { shown: shown.clone(), withheld: 0, withheld_ids: Vec::new(), withheld_routed: Vec::new() };
        let input = ServeInput { command: Some("git status".to_string()), ..Default::default() };
        let before = render::render_text(&selection, &input).unwrap();

        let after = mark_prohibitions(&before, &shown, &shown, "git status", None);
        assert_eq!(before, after, "nothing to mark means nothing added");
    }

    /// THE EXACT DEFECT THIS CLOSES: a rule that really would refuse the
    /// command being asked about, but lost its place in the shown block to
    /// heavier items, must not be invisible to `check`'s own prose - a
    /// reader of that prose was told nothing was wrong. Four
    /// heavier, unrelated items fill `MAX_ITEMS`; a fifth, lighter one
    /// carries a real `Forbidden` check matching the command but never makes
    /// the block. The existing block (the four heavier items' own bullets)
    /// must stay byte-for-byte what it always was; the fifth is named
    /// UNDERNEATH it, never inside it.
    #[test]
    fn a_prohibition_outranked_at_its_own_anchor_is_named_underneath_the_block_instead_of_staying_invisible() {
        let heavier: Vec<RankedItem> = (0..model::item::MAX_ITEMS)
            .map(|i| ranked_command_item(&format!("heavy{i}"), None))
            .collect();
        let outranked = ranked_command_item(
            "skip-hooks-rule",
            Some(Check::Forbidden { literals: vec!["--no-verify".to_string()] }),
        );
        let mut all = heavier.clone();
        all.push(outranked.clone());
        let selection = render::Selection { shown: heavier.clone(), withheld: 1, withheld_ids: vec!["held-back".to_string()], withheld_routed: Vec::new() };
        // A command the fixtures' own anchor ("git push") reaches - see
        // `rows_stay_paired_with_the_right_item_across_several_at_once`.
        let command = "git push --no-verify origin main";
        let input = ServeInput { command: Some(command.to_string()), ..Default::default() };
        let before = render::render_text(&selection, &input)
            .expect("fixture must render a block");
        assert!(
            !before.contains("skip-hooks-rule"),
            "sanity: the outranked rule must not already be in the shown block: {before}"
        );

        let after = mark_prohibitions(&before, &all, &heavier, command, None);

        for line in before.lines() {
            assert!(after.contains(line), "an original line went missing: {line:?}\nafter:\n{after}");
        }
        assert!(
            after.contains("NOT SHOWN") && after.contains("skip-hooks-rule"),
            "the outranked prohibition must be named, marked as not shown: {after}"
        );
        assert!(after.contains("--no-verify"), "the marker must name the matched literal: {after}");
        assert!(
            after.contains("heavier items hold the block"),
            "the marker must say WHY it is missing from the block above: {after}"
        );
    }

    // --------------------------------------------------- why's own marking

    /// The identical guarantee as `check`'s own marker, proven at the
    /// `why_lines` level instead: every original two-line description stays
    /// exactly as it read, and the marker is a THIRD, separate line, never a
    /// rewrite of either.
    #[test]
    fn why_lines_keep_the_original_two_lines_and_add_a_third_for_a_prohibition() {
        let items = vec![ranked_command_item("p1", Some(Check::Forbidden { literals: vec!["--force".to_string()] }))];
        let shown_ids: std::collections::HashSet<&str> = ["p1"].into_iter().collect();

        let lines = why_lines(&items, &shown_ids, "git push --force origin main");
        assert_eq!(lines.len(), 3, "two original lines plus one marker: {lines:?}");
        // "shown" (the fixture's own `shown_ids`) prints as a one-char mark
        // (a plain space) THEN the format string's own literal space before
        // "[" - two spaces total before the bracket, not one.
        assert_eq!(lines[0], "  [HouseStyle] p1: never carry the forbidden text");
        assert_eq!(lines[1], "    id p1   kind Rule");
        assert!(lines[2].contains("[PROHIBITS]") && lines[2].contains("--force"), "{}", lines[2]);
    }

    /// An item that is not a prohibition for this command produces exactly
    /// its two original lines, no third one.
    #[test]
    fn why_lines_add_nothing_for_advice() {
        let items = vec![ranked_command_item("a1", None)];
        let shown_ids: std::collections::HashSet<&str> = ["a1"].into_iter().collect();

        let lines = why_lines(&items, &shown_ids, "git push --force origin main");
        assert_eq!(lines.len(), 2, "{lines:?}");
    }
}

/// `serve inventory`: see `serve::inventory`. Read-only, exit 0 unless the
/// home folder cannot be found or the digest file cannot be read.
fn cmd_inventory(db_path: &Path, json: bool, projects_dir: Option<PathBuf>, home: Option<PathBuf>, digest: Option<PathBuf>) {
    if let Some(file) = digest {
        match serve::inventory::digest(&file) {
            Ok(text) => print!("{text}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    let Some(home) = home.or_else(serve::claude_dirs::home_dir) else {
        eprintln!("could not find the home folder; name it with --home");
        std::process::exit(1);
    };
    let real_folders = projects_dir.is_none();
    let dir = projects_dir.unwrap_or_else(|| serve::inventory::default_projects_dir(&home));
    let mut inv = serve::inventory::inventory(&dir, &home);
    serve::inventory::apply_snapshot(&mut inv, db_path);
    // Nothing to order, found in the real transcripts folder: THOR's own proof
    // for the tidy step (`model::store::order_settled`). Never for a folder
    // named by hand: an empty one proves nothing. The folder is recorded so
    // that a changed home folder in the environment cannot pass for the real one.
    if real_folders && inv.nothing_to_order() && db_path.is_file() {
        if let Ok(mut store) = EventStore::open_existing(db_path) {
            if model::store::show(&store, model::store::ORDER_NOTE_ID).is_ok() {
                let body = serde_json::json!({
                    "projects_dir": model::store::norm_path(&dir),
                    "sessions": inv.sessions_found,
                    "folders": inv.folders.len(),
                    "loose_files": inv.loose_files.len(),
                });
                let _ = model::store::record_order_evidence(&mut store, "nothing", body);
            }
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&inv).unwrap_or_default());
    } else {
        print!("{}", serve::inventory::render_text(&inv));
    }
}

/// `serve said --project <name>`: see `serve::said`. Read-only; exit 1 when no
/// open evaluation of the project holds a list.
fn cmd_said(db_path: &Path, project: &str, projects_dir: Option<PathBuf>) {
    project::load_known_scopes(db_path);
    let Ok(store) = EventStore::open_read_only(db_path) else {
        eprintln!("could not open store at {}", db_path.display());
        std::process::exit(1);
    };
    let spelled = model::checkout::existing_scope_for(&model::store::movable_scope_counts(&store), project);
    let project = spelled.as_deref().unwrap_or(project);
    let root = projects_dir.or_else(serve::claude_dirs::projects_dir);
    match serve::said::print_for(&store, root.as_deref(), project) {
        Ok(text) => print!("{text}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// `serve thor-changes`: list the THOR change points, or mark one done or not.
fn cmd_thor_changes(db_path: &Path, project: Option<&str>, all: bool, done: Option<(&str, &str)>, undo: Option<&str>) {
    let store = open_store_or_die(db_path);
    let marked = match (done, undo) {
        (Some((id, note)), _) => Some(serve::thor_changes::mark_done(&store, db_path, id, note, time::now_unix()).map(|()| format!("{id} is marked done."))),
        (None, Some(id)) => Some(serve::thor_changes::undo_done(db_path, id).map(|()| format!("{id} is open again."))),
        (None, None) => None,
    };
    match marked {
        Some(Ok(line)) => println!("{line}"),
        Some(Err(why)) => {
            eprintln!("{why}");
            std::process::exit(1);
        }
        None => print!("{}", serve::thor_changes::listing(&store, db_path, project, all)),
    }
}

fn cmd_audit(db_path: &Path) {
    let store = open_store_or_die(db_path);
    let rows = serve::audit::audit_rows(&store);
    println!("{:<28} {:<12} {:<13} {:>5}  last served", "id", "kind", "severity", "count");
    for row in &rows {
        let severity = row.item.severity.map(|s| format!("{s:?}")).unwrap_or_else(|| "none".to_string());
        let last = row.stats.last_served_at.clone().unwrap_or_else(|| "never".to_string());
        println!(
            "{:<28} {:<12} {:<13} {:>5}  {}",
            row.id,
            format!("{:?}", row.item.kind),
            severity,
            row.stats.times_served,
            last
        );
    }
    let never = rows.iter().filter(|r| r.stats.times_served == 0).count();
    println!("\ndeclared, never delivered: {never} of {}", rows.len());
}

// --------------------------------------------------- surface 1: session start

/// Preview of surface 1: prints every Always item (global plus `project`),
/// full and never capped. Does not record a delivery - only `hook`'s
/// SessionStart branch does that (see `hook_once`'s own doc comment). Prints
/// the resolved project first, so a person can see what `project::
/// resolve_project` decided (marker file, git root, or neither) without
/// reading source.
fn cmd_session_start(db_path: &Path, project: Option<&str>) {
    let store = open_store_or_die(db_path);
    println!("project: {}", project.unwrap_or("(none - global only)"));
    let candidates = serve::live::always_candidates(&store);
    let decay = DecayContext::load(&store);
    let items = serve::decay::retain_live(session_start::select(&candidates, project), &decay);
    match session_start::render(&items) {
        Some(block) => println!("{block}"),
        None => println!("(no standing rules apply)"),
    }
}

// -------------------------------------------------------- surface 3: prompt

/// Preview of surface 3: prints what a raw prompt resolves to, or says so
/// plainly when it resolves to nothing. Does not record a delivery - only
/// `hook`'s UserPromptSubmit branch does that.
fn cmd_prompt(db_path: &Path, text: &str) {
    let store = open_store_or_die(db_path);
    let candidates = serve::live::live_items(&store);
    let input = prompt::resolve(text, &candidates);
    if input.is_empty() {
        println!("nothing resolves - no moment and no declared target was named");
        return;
    }
    let decay = DecayContext::load(&store);
    let all = serve::decay::retain_live_at(serve::rank::select(&candidates, &input), &decay, &input);
    let selection = render::cap(all);
    match render::render_text(&selection, &input) {
        Some(block) => println!("{block}"),
        None => println!("(no item governs this)"),
    }
}

// ------------------------------------------------------- surface 4: lookup

/// Surface 4: free-text search over every live item, any project, archive
/// kinds (Report/Chunk) included - never an injection surface, so there is
/// no delivery to record here at all. Calls `search_best_effort`, which
/// silently degrades to plain text match without the `semantic` feature, or
/// with it but no usable model/sidecar - so this one call site is correct in
/// every build without an `#[cfg]` of its own.
/// `cmd_search`'s reply body, kept separate from the `println!` calls so a
/// unit test can check it directly. This workspace's usual way to prove a
/// CLI end to end is spawning the real compiled binary (`serve/tests/*.rs`,
/// using `env!("CARGO_BIN_EXE_serve")`), but that mechanism only works from
/// a DIFFERENT target in the same package (an integration test, an example,
/// another bin) - never from the `serve` bin's own unit tests, which is all
/// this file may add to (see this file's own top-of-file doc comment on the
/// four channels this binary owns). So this returns a plain `String`, the
/// same shape the agent's own `lookup` tool already builds for exactly this
/// reason.
///
/// Never mistaken for a second reply engine: it is the ONLY place `cmd_search`
/// builds its normal-answer text, called by `cmd_search` itself and by this
/// file's own tests.
fn render_search_reply(
    hits: &[lookup::LookupHit],
    query: &str,
    kinds: &[Kind],
    unfiltered_count: usize,
    literal_found_any: bool,
    stems_only: bool,
    withheld: usize,
) -> String {
    let mut out = String::new();
    if hits.is_empty() {
        // Names the kinds asked for, so a thin answer reads as "nothing of
        // that kind" rather than as an empty memory - and, when the
        // unfiltered ranking DID find something, how many hits of other
        // kinds there were (see `other_kind_hint`'s own doc comment: a bare
        // "no matches" there would be a lie by omission).
        if kinds.is_empty() {
            out.push_str(&format!("no matches for '{query}'
"));
        } else {
            out.push_str(&format!(
                "no matches for '{query}' of kind {}{}
",
                lookup::kind_names(kinds),
                lookup::other_kind_hint(unfiltered_count)
            ));
        }
    } else {
        for hit in hits {
            out.push_str(&format!("{:<28} {:<12} {}\n", hit.id, format!("{:?}", hit.item.kind), hit.item.text));
        }
        // Every hit above came from the meaning leg alone - say so, since an
        // answer built entirely from semantic extras otherwise looks exactly
        // like an ordinary literal result (see `meaning_only_note`'s own doc
        // comment).
        if let Some(note) = lookup::meaning_only_note(literal_found_any) {
            out.push_str(note);
            out.push('\n');
        }
        // The literal hits stand on word stems alone - the same one line the
        // agent's lookup tool gives.
        if stems_only {
            out.push_str(lookup::stem_match_note());
            out.push('\n');
        }
    }
    if let Some(hint) = lookup::look_in_files_hint(hits.is_empty(), literal_found_any, stems_only) {
        out.push_str(hint);
        out.push('\n');
    }
    if withheld > 0 {
        out.push_str(&format!(
            "({withheld} match(es) held back: their own expiry date has passed. `get <id>` still shows them whole.)\n"
        ));
    }
    out
}

/// The `--explain`/`--explain-id` block: strictly ADDITIONAL text meant to be
/// appended after `render_search_reply`'s own output, never altering it -
/// see `explain_only_appends_never_alters_the_normal_reply_lines`, the test
/// this guarantees. `hits` is the exact (already kind-filtered) list
/// `render_search_reply` just rendered, so the per-hit lines below name
/// exactly what was shown, never a wider or narrower set.
fn render_explain_block(
    explanation: &lookup::ExplainAnswer,
    hits: &[lookup::LookupHit],
    show_per_hit: bool,
    explain_id: Option<&str>,
) -> String {
    let mut out = String::new();
    out.push_str("explain:");
    match (explanation.floor, explanation.cap) {
        // Printed ONCE here, since a number a caller cannot see is not a
        // diagnosis - never re-typed per line below.
        (Some(floor), Some(cap)) => out.push_str(&format!(" floor {floor:.3}, cap {cap}\n")),
        _ => out.push_str(" no meaning door ran this call - every hit here is literal\n"),
    }
    if show_per_hit {
        let by_id: std::collections::HashMap<&str, &lookup::ExplainedHit> =
            explanation.hits.iter().map(|h| (h.id.as_str(), h)).collect();
        for hit in hits {
            match by_id.get(hit.id.as_str()) {
                Some(eh) if eh.literal => out.push_str(&format!("  {} literal\n", hit.id)),
                Some(eh) => out.push_str(&format!("  {} meaning {:.3}\n", hit.id, eh.similarity.unwrap_or(0.0))),
                // Cannot happen while explain_best_effort and search_best_effort
                // agree on ids (see this file's own test module and lookup.rs's
                // explain_path_and_plain_search_best_effort_agree_on_ids_and_order)
                // - skipped rather than panicking if that ever stops holding.
                None => {}
            }
        }
    }
    if let (Some(id), Some(target)) = (explain_id, &explanation.target) {
        out.push_str(&render_explain_target(id, target));
    }
    out
}

/// One line naming exactly why `--explain-id`'s named `id` did or did not
/// make the ranking - see `lookup::ExplainedTarget`'s own doc comment for
/// what each case means. Always names `id` itself: this line often follows
/// several per-hit lines above it (when `--explain` was also given), so a
/// reader must never have to guess which id this one is about.
fn render_explain_target(id: &str, target: &lookup::ExplainedTarget) -> String {
    match target {
        lookup::ExplainedTarget::Literal => format!("explain {id}: a literal hit - the floor and the cap never apply to it\n"),
        lookup::ExplainedTarget::Meaning { similarity } => format!("explain {id}: a meaning hit, similarity {similarity:.3}\n"),
        lookup::ExplainedTarget::BelowFloor { similarity, floor } => {
            format!("explain {id}: scored {similarity:.3} - below the floor {floor:.3}, so it never became a candidate\n")
        }
        lookup::ExplainedTarget::CutByCap { similarity, cap, outscored_by } => format!(
            "explain {id}: scored {similarity:.3}, above the floor - but {outscored_by} other candidate(s) outscored it, and only the top {cap} are ever shown\n"
        ),
        lookup::ExplainedTarget::NoVector => format!("explain {id}: no vector is on record for it, so no similarity could be computed\n"),
        lookup::ExplainedTarget::NotACandidate => {
            format!("explain {id}: not a live searchable candidate right now (unknown, a Lookup register, or expired)\n")
        }
    }
}

/// Everything `cmd_search` prints, in one string: the normal answer
/// (`render_search_reply`), then, only when asked, the explain block
/// strictly appended after it. Split out from `cmd_search` so a test can
/// call it directly against an in-memory store instead of spawning the
/// compiled binary - see `render_search_reply`'s own doc comment for why.
fn build_search_reply(
    store: &EventStore,
    vectors_path: &Path,
    query: &str,
    kinds: &[Kind],
    include_evaluations: bool,
    explain: bool,
    explain_id: Option<&str>,
) -> String {
    let leg = lookup::literal_leg(store, query);
    let (withheld, literal_found_any, stems_only) = (leg.withheld, leg.found_any(), leg.stem_only());
    let hits = lookup::search_best_effort(store, vectors_path, None, query);
    let lookup::Finished { hits, unfiltered_count, evaluations_left_out } =
        lookup::finish(hits, &lookup::Ask { query, scope: None, kinds, include_evaluations });
    let mut out = render_search_reply(&hits, query, kinds, unfiltered_count, literal_found_any, stems_only, withheld);
    if let Some(note) = lookup::left_out_note(evaluations_left_out, "--kind report or --include-evaluations") {
        out.push_str(&note);
        out.push('\n');
    }
    if explain || explain_id.is_some() {
        let explanation = lookup::explain_best_effort(store, vectors_path, None, query, explain_id);
        out.push_str(&render_explain_block(&explanation, &hits, explain, explain_id));
    }
    out
}

/// Surface 4: free-text search over every live item, any project, archive
/// kinds (Report/Chunk) included - never an injection surface, so there is
/// no delivery to record here at all. Calls `search_best_effort`, which
/// silently degrades to plain text match without the `semantic` feature, or
/// with it but no usable model/sidecar - so this one call site is correct in
/// every build without an `#[cfg]` of its own.
fn cmd_search(db_path: &Path, query: &str, kind: Option<&str>, include_evaluations: bool, explain: bool, explain_id: Option<&str>) {
    // Parsed BEFORE the store is opened and before anything is ranked: an
    // unusable kind is a mistake in the question, and answering an unfiltered
    // search instead would look like a result. Exit 2, not 1: a refused
    // argument is not the same outcome as a search that ran and found nothing.
    let kinds: Vec<Kind> = match kind.map(str::trim).filter(|k| !k.is_empty()) {
        None => Vec::new(),
        Some(raw) => match lookup::parse_searchable_kinds(raw) {
            Ok(k) => k,
            Err(refusal) => {
                eprintln!("{refusal}");
                std::process::exit(2);
            }
        },
    };
    let store = open_store_or_die(db_path);
    let vectors_path = serve::semantic_paths::default_vectors_path(db_path);
    print!("{}", build_search_reply(&store, &vectors_path, query, &kinds, include_evaluations, explain, explain_id));
}

/// Surface 4's other door: an explicit request for exactly one Lookup's key.
fn cmd_lookup_key(db_path: &Path, key: &str) {
    let store = open_store_or_die(db_path);
    match lookup::by_key(&store, key) {
        Some(hit) => println!("{}", hit.item.text),
        None => println!("no lookup found for key '{key}'"),
    }
}

/// A human line for a code answer's provenance - shared by `cmd_search_code`
/// and `cmd_status` so the two never phrase "how stale is this" differently.
fn format_code_provenance(p: &lookup::CodeProvenance) -> String {
    let current = match &p.current_commit {
        Ok(c) => c.clone(),
        Err(e) => format!("unknown ({e})"),
    };
    let differ = p.files_differ.map(|n| n.to_string()).unwrap_or_else(|| "an unknown number of".to_string());
    let uncommitted =
        p.uncommitted_changed.map(|n| n.to_string()).unwrap_or_else(|| "an unknown number of".to_string());
    let line = format!(
        "code index at commit {}, current commit {current}, {differ} file(s) differ, {uncommitted} file(s) uncommitted",
        p.indexed_commit
    );
    match lookup::other_checkout_line(p) {
        Some(other) => format!("{line}. {other}"),
        None => line,
    }
}

/// Surface 4's code door: search the code index against a repository,
/// printing its own drift line first, then every hit with the commit it
/// came from. A human-facing lookup, so a real error (a missing index, an
/// unreachable repository) is reported plainly and exits non-zero, never
/// swallowed.
fn cmd_search_code(index_db: &Path, repo: &Path, query: &str, limit: usize) {
    match lookup::search_code(index_db, repo, query, limit) {
        Ok(answer) => {
            println!("{}", format_code_provenance(&answer.provenance));
            if answer.hits.is_empty() {
                println!("no matches for '{query}'");
                return;
            }
            for hit in &answer.hits {
                println!(
                    "{}:{}-{} (commit {})\n{}\n",
                    hit.path, hit.start_line, hit.end_line, hit.commit_id, hit.text
                );
            }
            if let Some(note) = &answer.note {
                println!("{note}");
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// Who defines and who uses one name. Provenance first, deliberately: a line
/// number from an index three commits behind is a wrong line number, and the
/// reader has to see that before the list, not after it.
fn cmd_where_used(index_db: &Path, repo: &Path, name: &str, limit: usize) {
    match lookup::where_used(index_db, repo, name, limit) {
        Ok(usage) => {
            println!("{}", format_code_provenance(&usage.provenance));
            if usage.defined_at.is_empty() && usage.referenced_at.is_empty() {
                println!("the index knows no symbol named '{name}'");
                usage.notes.iter().for_each(|note| println!("{note}"));
                return;
            }
            println!("defined at ({} of {}):", usage.defined_at.len(), usage.defined_total);
            for s in &usage.defined_at {
                println!("  {}:{}", s.path, s.line);
            }
            println!("used at ({} of {}):", usage.referenced_at.len(), usage.referenced_total);
            for s in &usage.referenced_at {
                println!("  {}:{}", s.path, s.line);
            }
            usage.notes.iter().for_each(|note| println!("{note}"));
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

/// A file's shape. "Never indexed" and "indexed, defines nothing" are printed
/// as different sentences, because they call for different next steps.
fn cmd_outline(index_db: &Path, path: &str) {
    match lookup::outline(index_db, path) {
        Ok(None) => {
            println!(
                "'{path}' is not in the code index - check the path is repository-relative, or \
                 the file was added after the index was last built"
            );
        }
        Ok(Some(names)) if names.is_empty() => {
            println!("'{path}' is indexed but defines no named symbols");
        }
        Ok(Some(names)) => {
            println!("{path} ({} definitions):", names.len());
            for (name, line) in &names {
                println!("  {line}: {name}");
            }
        }
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
}

// ------------------------------------------------------------------ status

/// What this store knows right now (CONTRACT gap 3): the fact-store half
/// (item counts per kind, how many are declared but never fired) always
/// runs; the code-index half only when both `--index-db` and `--repo` are
/// given - printed as a plain sentence either way, so "not configured" is
/// never confused with "configured and silent".
fn cmd_status(db_path: &Path, index_db: Option<&Path>, repo: Option<&Path>) {
    let store = open_store_or_die(db_path);
    let s = status::store_status(&store);
    println!("{:<12} {:>6}", "kind", "count");
    for row in &s.counts {
        println!("{:<12} {:>6}", format!("{:?}", row.kind), row.count);
    }
    println!("\ndeclared, never fired: {} of {} fireable item(s)", s.declared_never_fired, s.fireable_total);
    println!(
        "served repeatedly, never marked useful: {} of {} fireable item(s) - a count to look at, not a filter",
        s.served_never_marked, s.fireable_total
    );
    println!(
        "retired as noise (called noise {}+ times since the last mark of usefulness): {} of {} fireable item(s) - still fully findable via search",
        serve::decay::NOISE_MARKS_BEFORE_STALE, s.decayed, s.fireable_total
    );
    println!("missing falsifier: {} of {} fireable item(s)", s.missing_falsifier, s.fireable_total);
    println!("\n{}", s.semantic_search);
    #[cfg(feature = "semantic")]
    print_vectors_report(&store, &serve::semantic_paths::default_vectors_path(db_path));

    match (index_db, repo) {
        (Some(index_db), Some(repo)) => match lookup::code_index_status(index_db, repo) {
            Ok(p) => println!("\n{}", format_code_provenance(&p)),
            Err(e) => println!("\ncode index: {e}"),
        },
        (None, None) => println!("\ncode index: not checked (pass --index-db and --repo to check one)"),
        _ => println!("\ncode index: both --index-db and --repo are required to check one"),
    }
}

// ---------------------------------------------- surface 4: vectors (semantic)

/// Print how many vectors are stored and whether they still match the
/// current content - shared by `cmd_status`'s own semantic block and the
/// dedicated `vectors-status` command, so the two can never phrase this
/// differently.
#[cfg(feature = "semantic")]
fn print_vectors_report(store: &EventStore, vectors_path: &Path) {
    match serve::vectors::report(store, vectors_path) {
        Ok(r) => {
            println!("vectors sidecar : {}", vectors_path.display());
            println!("model_id        : {}", r.model_id_stored.as_deref().unwrap_or("(none - never built)"));
            println!("expected        : {}", r.model_id_expected);
            println!(
                "model_id        : {}",
                if r.model_id_matches() { "matches" } else { "MISMATCH - vectors_build must run again" }
            );
            println!("stored vectors  : {} (of {} live item(s))", r.stored_count, r.live_count);
            println!("missing (no vector yet)                : {}", r.missing);
            println!("stale (content changed since embedding) : {}", r.stale);
            println!("orphaned (no longer a live item)        : {}", r.orphaned);
        }
        Err(e) => println!("semantic vectors: could not be read ({e})"),
    }
}

/// Rebuild the sidecar from every live, non-Lookup item (feature `semantic`).
#[cfg(feature = "semantic")]
fn cmd_vectors_build(db_path: &Path, model_dir: Option<&Path>, vectors_db: Option<&Path>) {
    let store = open_store_or_die(db_path);
    let model_dir = model_dir.map(PathBuf::from).or_else(serve::semantic_paths::default_model_dir);
    let Some(model_dir) = model_dir else {
        eprintln!("no per-user data directory could be resolved for the model - pass --model-dir");
        std::process::exit(1);
    };
    let vectors_db = vectors_db.map(PathBuf::from).unwrap_or_else(|| serve::semantic_paths::default_vectors_path(db_path));
    match serve::vectors::build(&store, &model_dir, &vectors_db) {
        Ok(n) => println!("built {n} vector(s) at {}", vectors_db.display()),
        Err(e) => {
            eprintln!("could not build vectors: {e}");
            std::process::exit(1);
        }
    }
}

/// How many vectors are stored and whether they still match the current
/// content (feature `semantic`).
#[cfg(feature = "semantic")]
fn cmd_vectors_status(db_path: &Path, vectors_db: Option<&Path>) {
    let store = open_store_or_die(db_path);
    let vectors_db = vectors_db.map(PathBuf::from).unwrap_or_else(|| serve::semantic_paths::default_vectors_path(db_path));
    print_vectors_report(&store, &vectors_db);
}

/// Embed only what changed, drop what is no longer live, and print one
/// honest line (feature `semantic`) - see `serve::vectors::refresh`'s own
/// doc comment for exactly what counts as changed.
#[cfg(feature = "semantic")]
fn cmd_vectors_refresh(db_path: &Path, model_dir: Option<&Path>, vectors_db: Option<&Path>, budget: usize) {
    let store = open_store_or_die(db_path);
    let model_dir = model_dir.map(PathBuf::from).or_else(serve::semantic_paths::default_model_dir);
    let Some(model_dir) = model_dir else {
        eprintln!("no per-user data directory could be resolved for the model - pass --model-dir");
        std::process::exit(1);
    };
    let vectors_db = vectors_db.map(PathBuf::from).unwrap_or_else(|| serve::semantic_paths::default_vectors_path(db_path));
    match serve::vectors::refresh(&store, &model_dir, &vectors_db, budget) {
        Ok(outcome) if outcome.model_id_mismatch => {
            println!("refused: stored model_id does not match this binary's - run vectors-build first");
        }
        Ok(outcome) if outcome.embedded == 0 && outcome.deleted == 0 => {
            println!("nothing needed doing at {}", vectors_db.display());
        }
        Ok(outcome) => {
            println!(
                "embedded {}, deleted {}, {} remaining at {}",
                outcome.embedded, outcome.deleted, outcome.remaining, vectors_db.display()
            );
        }
        Err(e) => {
            eprintln!("could not refresh vectors: {e}");
            std::process::exit(1);
        }
    }
}

// -------------------------------------------------------------------- mark

/// Record that `id` actually helped. A human-facing, deliberate write (R5's
/// "write and declare" side): a real failure is reported plainly, never
/// swallowed the way `hook`'s delivery telemetry is.
fn cmd_sweep(db_path: &Path, full: bool, backfill: bool, budget_secs: u64, json: bool, only: Option<&str>) {
    let store = match EventStore::open_read_only(db_path) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("could not open the store at {}: {e}", db_path.display());
            std::process::exit(1);
        }
    };
    let started = std::time::Instant::now();
    let budget = std::time::Duration::from_secs(budget_secs);
    let mut lines: Vec<String> = Vec::new();
    if backfill {
        match serve::claude_dirs::projects_dir() {
            Some(root) => {
                let done = serve::corpus::backfill(db_path, &root, budget.mul_f64(0.5), time::now_unix());
                lines.push(format!(
                    "backfill: read {} of {} transcript file(s) of the last {} days in {} ms, {} call(s) and {} reply(ies) recorded{}",
                    done.files_read,
                    done.files_total,
                    serve::corpus::KEEP_DAYS,
                    started.elapsed().as_millis(),
                    done.calls,
                    done.replies,
                    if done.complete { "" } else { " - the time ran out; run it again to finish" }
                ));
            }
            None => lines.push("backfill: no folder of Claude Code transcripts was found (USERPROFILE and HOME are not set)".to_string()),
        }
    }
    let mut opts = serve::sweep::Opts::new(budget.saturating_sub(started.elapsed()));
    opts.full = full;
    let mut report = serve::sweep::run(db_path, &store, &opts);
    if let Some(only) = only {
        report.calls.retain(|l| l.id == only);
        report.answers.retain(|l| l.id == only);
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&serve::sweep::report_json(&report)).unwrap_or_default());
        return;
    }
    lines.extend(serve::sweep::detail_lines(&report));
    lines.extend(serve::route_probe::lines_for(db_path, &store, time::now_unix(), budget.min(std::time::Duration::from_secs(20)), true));
    println!("{}", lines.join("\n"));
}

fn cmd_mark(db_path: &Path, id: &str, noise: bool, place: Option<&str>) {
    let mut store = open_store_or_die(db_path);
    let now = time::now_iso8601();
    let place = match place.map(str::trim).filter(|p| !p.is_empty()) {
        None => None,
        Some(named) => match model::store::show(&store, id).map_err(|e| e.to_string()).and_then(|item| serve::rank::resolve_place(&item, named)) {
            Ok(label) => Some(label),
            Err(problem) => {
                eprintln!("could not record the mark for {id}: {problem}");
                std::process::exit(2);
            }
        },
    };
    let written = if noise {
        mark::record_noise_at(&mut store, "cli", "cli", "cli", &mark::MarkVerdict { marked_at: &now, id, att: None, place: place.as_deref() })
    } else {
        mark::record_useful_at(&mut store, "cli", "cli", "cli", &mark::MarkVerdict { marked_at: &now, id, att: None, place: place.as_deref() })
    };
    // A verdict typed here is written, and counts for decay, but it clears no
    // judgement debt: only a verdict made through THOR's own `mark` tool in a
    // Claude Code session - one the session's Stop can verify - does (D9).
    let debt = "written from the command line, so it clears no judgement debt - to clear that, judge it with THOR's \
                mark tool inside the Claude Code session it fired in";
    match written {
        Ok(_) if noise => println!(
            "marked noise: {id} ({}+ of these, with no mark of usefulness, retires it from the injection surfaces; it stays findable via search) - {debt}",
            serve::decay::NOISE_MARKS_BEFORE_STALE
        ),
        Ok(_) => println!("marked useful: {id} (clears the noise recorded before it; a later noise mark still counts) - {debt}"),
        Err(e) => {
            eprintln!("could not record the mark for {id}: {e}");
            std::process::exit(1);
        }
    }
}

/// `Command::Retest` - see that variant's own doc comment. Opens an existing
/// store only (never creates one), tries each rule, prints what it found, and
/// exits with the code the variant's doc comment names.
fn cmd_retest(db_path: &Path, id: Option<&str>, project: Option<&str>, all: bool, apply: bool, compare: bool, allow_demote: bool) {
    let mut store = match EventStore::open_existing(db_path) {
        Ok(store) => store,
        Err(e) => {
            eprintln!("could not open the store at {}: {e}", db_path.display());
            std::process::exit(1);
        }
    };
    let corpus = serve::legit::Corpus::load(&store);
    if compare {
        let ids = match id {
            Some(id) => vec![id.to_string()],
            None => live_rule_ids(&store, project, all),
        };
        std::process::exit(compare_rules(&mut store, db_path, &ids, &corpus, apply, allow_demote));
    }
    if let Some(id) = id {
        std::process::exit(retest_one(&mut store, db_path, id, &corpus, apply));
    }
    let ids = live_rule_ids(&store, project, all);
    let (mut decided, mut tried) = (0usize, 0usize);
    let mut worst = 0;
    for id in &ids {
        if !matches!(model::store::current_verdict(&store, id), model::store::CurrentVerdict::Undecided { .. }) {
            decided += 1;
            continue;
        }
        tried += 1;
        let code = retest_one(&mut store, db_path, id, &corpus, apply);
        worst = worse_exit(worst, code);
        println!();
    }
    println!("tried {tried} rule(s) without a current verdict; {decided} already have one and were left as they are");
    std::process::exit(worst);
}

/// Every live rule and orientation: of `project` (exactly this key), or of
/// every project with `all`.
fn live_rule_ids(store: &EventStore, project: Option<&str>, all: bool) -> Vec<String> {
    let wanted = project.and_then(|p| model::normalize::normalize_project(Some(p)));
    serve::live::live_items(store)
        .into_iter()
        .filter(|li| li.item.kind.can_fire())
        .filter(|li| all || model::normalize::normalize_project(li.item.project.as_deref()) == wanted)
        .map(|li| li.id)
        .collect()
}

/// What a verdict a rule holds is called, in the words `retest` prints.
fn held_words(verdict: &model::store::CurrentVerdict) -> &'static str {
    match verdict {
        model::store::CurrentVerdict::RuleProven => "rule track, proven",
        model::store::CurrentVerdict::RuleWired => "rule track, wired",
        model::store::CurrentVerdict::Note => "note",
        model::store::CurrentVerdict::Undecided { .. } => "no verdict",
    }
}

/// What this build decided now, in one phrase, and why in one line.
fn decided_words(outcome: &serve::teeth::Maintenance, first_line: &str) -> (String, String) {
    match outcome {
        serve::teeth::Maintenance::Rule { proven: true, .. } => ("rule track, proven".to_string(), first_line.to_string()),
        serve::teeth::Maintenance::Rule { proven: false, .. } => ("rule track, wired".to_string(), first_line.to_string()),
        serve::teeth::Maintenance::Note { because } => ("note".to_string(), because.clone()),
        serve::teeth::Maintenance::Blocked(blocker) => ("blocked".to_string(), blocker.to_string()),
        serve::teeth::Maintenance::NeedsAgent(fix) => ("needs the agent".to_string(), fix.clone()),
    }
}

/// `retest --compare`: every rule in `ids` that already holds a verdict is
/// tried again with this build and compared with it, skipping none. Prints
/// only the rules whose class of verdict changed (bite, note, undecided), the
/// demotions loudly, and one summary. With `apply` it writes the changed
/// verdicts it can - promotions - and a demotion only with `allow_demote`.
/// Returns the exit code: 1 when a rule could not be tried, 5 when verdicts
/// that would change were not written, else 0.
fn compare_rules(store: &mut EventStore, db_path: &Path, ids: &[String], corpus: &serve::legit::Corpus, apply: bool, allow_demote: bool) -> i32 {
    use serve::teeth::Change;
    let rev = serve::teeth::matcher_rev();
    let (mut skipped, mut unchanged, mut errors, mut older, mut written) = (0usize, 0usize, 0usize, 0usize, 0usize);
    let (mut promoted, mut demoted, mut undecided): (Vec<String>, Vec<String>, Vec<String>) = (Vec::new(), Vec::new(), Vec::new());
    let mut left = 0usize;
    let mut demotions_left: Vec<String> = Vec::new();
    for id in ids {
        let compared = match serve::teeth::compare(store, Some(db_path), id, corpus) {
            Ok(Some(compared)) => compared,
            Ok(None) => {
                skipped += 1;
                continue;
            }
            Err(why) => {
                println!("{id}: cannot be tried - {why}");
                errors += 1;
                continue;
            }
        };
        if compared.old_rev.as_deref() != Some(rev.as_str()) {
            older += 1;
        }
        if compared.change == Change::Unchanged {
            unchanged += 1;
            continue;
        }
        let first_line = compared.retest.lines.first().cloned().unwrap_or_default();
        let (now, why) = decided_words(&compared.retest.outcome, &first_line);
        let held = held_words(&compared.old);
        let decided_by = compared.old_rev.as_deref().map_or("a build that recorded no matcher".to_string(), |r| format!("matcher {r}"));
        match compared.change {
            Change::Promote => println!("PROMOTE {id}: {held} -> {now}"),
            Change::Demote => println!("DEMOTION {id}: {held} -> {now} - it bites in the store now and this build would take its tooth away"),
            _ => println!("UNDECIDED {id}: {held} -> {now} - this build cannot decide it"),
        }
        println!("  decided by {decided_by}; this build is matcher {rev}");
        println!("  why: {why}");
        let writable = matches!(compared.change, Change::Promote | Change::Demote) && compared.retest.write.is_some();
        let may_write = apply && writable && (compared.change != Change::Demote || allow_demote);
        if may_write {
            match serve::teeth::apply_as_retest(store, &compared.retest) {
                Ok(event) => {
                    println!("  written: fact_revised at log seq {} by '{}'", event.seq, event.actor);
                    written += 1;
                }
                Err(e) => {
                    println!("  not written: {e}");
                    left += 1;
                }
            }
        } else if compared.change == Change::Demote {
            println!("  NOT WRITTEN: a demotion needs --compare --apply --allow-demote, or the evaluation's batch decides it");
            demotions_left.push(id.clone());
            left += 1;
        } else {
            println!("  nothing written{}", if writable { " - run again with --compare --apply to write it" } else { "" });
            left += 1;
        }
        match compared.change {
            Change::Promote => promoted.push(id.clone()),
            Change::Demote => demoted.push(id.clone()),
            _ => undecided.push(id.clone()),
        }
        println!();
    }
    println!(
        "compared {} rule(s) that hold a verdict with this build (matcher {rev}): {} promote, {} DEMOTE, {} this build cannot decide, \
         {unchanged} unchanged; {older} of them were decided by an older matcher; {skipped} hold no verdict and were skipped, \
         {errors} could not be tried, {written} written. Information only: nothing is written without --apply.",
        ids.len() - skipped - errors,
        promoted.len(),
        demoted.len(),
        undecided.len()
    );
    if !demotions_left.is_empty() {
        println!("DEMOTIONS NOT WRITTEN ({}): {}", demotions_left.len(), demotions_left.join(", "));
    }
    if errors > 0 {
        1
    } else if left > 0 {
        5
    } else {
        0
    }
}

/// The worse of two `retest` exit codes: an error, then needs the agent, then
/// blocked, then a verdict.
fn worse_exit(a: i32, b: i32) -> i32 {
    let rank = |c: i32| match c {
        1 => 3,
        4 => 2,
        3 => 1,
        _ => 0,
    };
    if rank(b) > rank(a) {
        b
    } else {
        a
    }
}

/// Retest one rule, print it, write it with `apply`; the exit code.
fn retest_one(store: &mut EventStore, db_path: &Path, id: &str, corpus: &serve::legit::Corpus, apply: bool) -> i32 {
    let retest = match serve::teeth::retest(store, Some(db_path), id, corpus) {
        Ok(retest) => retest,
        Err(why) => {
            println!("{id}: cannot be tried - {why}");
            return 1;
        }
    };
    println!("{id}:");
    match (&retest.root, retest.project.as_deref()) {
        (Ok(root), Some(project)) => println!("  root: {} (registered for '{project}')", root.display()),
        (Ok(root), None) => println!("  root: {}", root.display()),
        (Err(problem), Some(project)) => println!("  root: none - {problem} for '{project}'"),
        (Err(problem), None) => println!("  root: none - {problem}"),
    }
    for attempt in &retest.attempts {
        let outcome = match attempt.outcome {
            model::store::AttemptOutcome::Refused => "refused",
            model::store::AttemptOutcome::LetThrough => "let through",
        };
        println!("  tried {} (as a {} call): {outcome}", attempt.form, attempt.via);
    }
    for line in &retest.lines {
        println!("  {line}");
    }
    let (verdict, code) = match &retest.outcome {
        serve::teeth::Maintenance::Rule { proven: true, .. } => ("rule track, proven".to_string(), 0),
        serve::teeth::Maintenance::Rule { proven: false, .. } => ("rule track, wired".to_string(), 0),
        serve::teeth::Maintenance::Note { because } => (format!("note - {because}"), 0),
        serve::teeth::Maintenance::Blocked(blocker) => (format!("blocked: {blocker}; nothing written"), 3),
        serve::teeth::Maintenance::NeedsAgent(fix) => (format!("needs the agent - {fix}; nothing written"), 4),
    };
    println!("  verdict: {verdict}");
    if code != 0 {
        return code;
    }
    if retest.write.is_none() {
        println!("  nothing to write: it stays the note it is");
        return 0;
    }
    if !apply {
        println!("  nothing written - run this again with --apply to write this verdict");
        return 0;
    }
    match serve::teeth::apply_as_retest(store, &retest) {
        Ok(event) => {
            println!("  written: fact_revised at log seq {} by '{}'", event.seq, event.actor);
            0
        }
        Err(serve::teeth::ApplyError::NeedsAgent(fix)) => {
            println!("  needs the agent - {fix}; nothing written");
            4
        }
        Err(e) => {
            println!("  {e}");
            1
        }
    }
}

#[cfg(test)]
mod subagent_detection_tests {
    use super::payload_is_from_a_subagent;
    use serde_json::json;

    /// The documented shape (Claude Code hooks reference): `agent_id` is a
    /// non-empty string present only inside a Task-tool subagent call.
    #[test]
    fn a_payload_carrying_a_real_agent_id_is_a_subagent() {
        let payload = json!({"hook_event_name": "PreToolUse", "session_id": "s1", "agent_id": "a1dca2c0feb7f44fb"});
        assert!(payload_is_from_a_subagent(&payload));
    }

    /// The ordinary shape for the owner's own main session: no `agent_id` key
    /// at all. This is the case that must never misfire - see this
    /// function's own doc comment.
    #[test]
    fn a_payload_with_no_agent_id_is_not_a_subagent() {
        let payload = json!({"hook_event_name": "PreToolUse", "session_id": "s1"});
        assert!(!payload_is_from_a_subagent(&payload));
    }

    /// Defensive: an empty string or a non-string value must not be read as
    /// "present" - only a real, non-empty id counts.
    #[test]
    fn an_empty_or_non_string_agent_id_is_not_a_subagent() {
        assert!(!payload_is_from_a_subagent(&json!({"agent_id": ""})));
        assert!(!payload_is_from_a_subagent(&json!({"agent_id": null})));
        assert!(!payload_is_from_a_subagent(&json!({"agent_id": 42})));
    }
}

#[cfg(test)]
mod search_explain_tests {
    /// Why: by the first program that
    /// drives this boundary itself: `hook` prints nothing and exits 0 whether
    /// it looked and found nothing or could not look at all, and a program whose
    /// job is to stop a wrong action cannot tell those apart. Both real cases
    /// are pinned here.
    #[test]
    fn preflight_names_a_payload_that_is_not_json_and_blames_the_usual_cause() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        EventStore::new(&db).unwrap();
        let refusal = hook_preflight(r#"{"cwd": "C:\Users\dev\repo"}"#, &db)
            .expect_err("single backslashes are not valid JSON");
        assert!(refusal.starts_with("could not look:"), "{refusal}");
        assert!(refusal.contains("not valid JSON"), "{refusal}");
        assert!(refusal.contains("forward slashes"), "must name the fix: {refusal}");
    }

    /// A store path that does not exist reads, from outside, exactly like a
    /// memory with nothing to say. It has to be named instead.
    #[test]
    fn preflight_names_a_memory_that_is_not_there() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nowhere").join("thor.db");
        let refusal = hook_preflight(r#"{"hook_event_name":"SessionStart"}"#, &missing)
            .expect_err("a missing store must be named");
        assert!(refusal.starts_with("could not look:"), "{refusal}");
        assert!(refusal.contains(&missing.display().to_string()), "must name the path: {refusal}");
    }

    /// And the honest pass: a real payload against a real store says nothing at
    /// all, so the diagnosing path only ever speaks about real trouble.
    #[test]
    fn preflight_passes_a_real_payload_against_a_real_store() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        EventStore::new(&db).unwrap();
        assert_eq!(hook_preflight(r#"{"hook_event_name":"SessionStart"}"#, &db), Ok(()));
    }

    use super::*;
    use model::item::{Item, Kind};
    use model::store;
    use thor_core::event_store::EventStore;

    fn report(id: &str, text: &str) -> Item {
        Item {
            id: id.to_string(),
            kind: Kind::Report,
            text: text.to_string(),
            bindings: vec![],
            severity: None,
            project: Some("test-project".to_string()),
            tags: vec![],
            expires: Some("2027-01-01".to_string()),
            key: None,
            falsifier: None,
            check: None,
        }
    }

    /// Why: an `--explain`/`--explain-id` flag that
    /// altered the normal answer (reordered a hit, dropped one, changed a
    /// line) would make the diagnostic surface itself untrustworthy - a
    /// caller could never be sure what they saw was the real ranking, only
    /// what it looked like with a flag attached.
    #[test]
    fn explain_only_appends_never_alters_the_normal_reply_lines() {
        let mut db = EventStore::in_memory().unwrap();
        store::declare(&mut db, "s", "l", "a", &report("r1", "the bbq recipe lives here")).unwrap();
        store::declare(&mut db, "s", "l", "a", &report("r2", "a totally unrelated fact about zebras")).unwrap();
        let vectors_dir = tempfile::tempdir().unwrap();
        let vectors_path = vectors_dir.path().join("v.db");

        let plain = build_search_reply(&db, &vectors_path, "bbq", &[], false, false, None);
        let explained = build_search_reply(&db, &vectors_path, "bbq", &[], false, true, None);
        assert!(explained.starts_with(&plain), "explain must only ever append, never alter, the normal reply: {explained}");
        assert_ne!(explained, plain, "explain must actually add something when there are hits to explain");
    }

    /// Why: a kind-filtered search that finds nothing
    /// reads exactly like an empty memory unless it also says how many hits
    /// of OTHER kinds the same ranking found - a bare "no matches" there is
    /// a lie by omission.
    #[test]
    fn kind_filtered_empty_reply_names_how_many_other_kind_hits_there_were() {
        let mut db = EventStore::in_memory().unwrap();
        store::declare(&mut db, "s", "l", "a", &report("gizmo-1", "a gizmo has nothing to do with rules")).unwrap();
        let vectors_dir = tempfile::tempdir().unwrap();
        let vectors_path = vectors_dir.path().join("v.db");

        let reply = build_search_reply(&db, &vectors_path, "gizmo", &[Kind::Rule], false, false, None);
        assert!(reply.contains("no matches for 'gizmo' of kind Rule"), "{reply}");
        assert!(reply.contains("1 hit(s) of other kind(s)"), "must name how many other-kind hits there were: {reply}");
    }

    /// A search leaves THOR's evaluation reports out and says how many, and `--kind report` or
    /// `--include-evaluations` brings them back: the same finishing step the agent's tool uses.
    #[test]
    fn the_cli_door_leaves_out_evaluation_reports_and_names_the_count() {
        let mut db = EventStore::in_memory().unwrap();
        store::declare(&mut db, "s", "l", "a", &report("shop-notes", "plain notes about the shop")).unwrap();
        let mut weekly = report("eval-shop-2026-12-01", "weekly review of the shop notes");
        weekly.tags = vec![model::store::EVALUATION_REPORT_TAG.to_string()];
        // The write gate refuses a report that no THOR tool call filed, so the fixture appends the
        // body the way a filed one is stored.
        db.append_created_unless_live("s", "l", "a", &weekly.id, &store::canonical_body(&weekly).unwrap()).unwrap();
        let vectors_dir = tempfile::tempdir().unwrap();
        let vectors_path = vectors_dir.path().join("v.db");

        let plain = build_search_reply(&db, &vectors_path, "shop", &[], false, false, None);
        assert!(!plain.contains("eval-shop-2026-12-01"), "{plain}");
        assert!(plain.contains("(1 evaluation report(s) left out; pass --kind report or --include-evaluations)"), "{plain}");
        let flagged = build_search_reply(&db, &vectors_path, "shop", &[], true, false, None);
        assert!(flagged.contains("eval-shop-2026-12-01") && !flagged.contains("left out"), "{flagged}");
        let by_kind = build_search_reply(&db, &vectors_path, "shop", &[Kind::Report], false, false, None);
        assert!(by_kind.contains("eval-shop-2026-12-01"), "{by_kind}");
    }
}
