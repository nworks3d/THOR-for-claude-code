//! CLI for `ops::health`: one plain-language line per component.

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;

// Doctor's exit status is decided by `--gate` alone, never by what it prints.
// `println!` panics (exit 101) when the reader of its output has gone away - a
// `| head`, a closed terminal, a harness that stopped reading - and that
// turned a report with no PROBLEM line into a failing exit. These write and
// ignore a closed pipe instead.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

macro_rules! say_err {
    ($($arg:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

#[derive(Parser)]
#[command(
    name = "doctor",
    version = env!("CARGO_PKG_VERSION"),
    about = "One plain-language line per component: the memory store, the code index, the replica, and how many rules still lack a falsifier"
)]
struct Cli {
    #[arg(long, value_parser = thor_core::app_data::parse_db_path)]
    db: PathBuf,
    #[arg(long = "index-db")]
    index_db: Option<PathBuf>,
    #[arg(long)]
    repo: Option<PathBuf>,
    /// The replica's base URL, e.g. http://nas:5555. Reads THOR_SYNC_TOKEN
    /// for the shared secret when given.
    #[arg(long)]
    to: Option<String>,
    /// A directory whose immediate subdirectories are checkouts. Each one is
    /// resolved, and any project key held by an item that no checkout answers
    /// to is reported - the class of defect that is otherwise invisible from
    /// every surface (see `ops::health::orphan_projects_line`).
    ///
    /// Optional since 2026-09-07: omitted, doctor INFERS one from where it is
    /// standing (the parent of the nearest repo above the current directory -
    /// see `ops::health::infer_checkouts_root`) rather than leaving decay and
    /// crowding unmeasured. This flag always overrides that guess; the report
    /// itself says which one was actually used (`ops::health::
    /// checkouts_root_line`).
    #[arg(long)]
    checkouts: Option<PathBuf>,
    /// Override the semantic embedding model's directory (feature
    /// `semantic`). Omitted = the per-user default (see
    /// `serve::semantic_paths::default_model_dir`).
    #[arg(long = "model-dir")]
    model_dir: Option<PathBuf>,
    /// Turn this report into a gate: exit 1 when something gate-worthy was
    /// found (a broken event chain, a dead anchor, or a proof that now comes
    /// out false), exit 0 when clean. Without this flag doctor always exits
    /// 0, findings or not - that behaviour is unchanged. See
    /// `ops::health::gate_verdict` for exactly what counts as gate-worthy and
    /// why, and for why a store that could not even be judged (missing, or
    /// present but unreadable) exits 0 as well: a cloud session with no
    /// thor.db must never be blocked by its own absence.
    #[arg(long)]
    gate: bool,
    /// With --gate, narrow the dead-anchor/false-proof check to this
    /// project's own items, so one repository's gate can never fail because
    /// of another checkout's rot under the same --checkouts directory.
    /// Ignored without --gate.
    #[arg(long)]
    project: Option<String>,
    /// Name every finding instead of the first twenty. The capped lists keep a
    /// daily report readable; a cleanup needs the whole list, and until
    /// 2026-08-15 there was no way to get it - the only route was reading the
    /// store by hand, which is exactly the kind of detour this report exists to
    /// remove.
    #[arg(long)]
    full: bool,
    /// The fast form for an evaluation: only the lines the evaluation routine
    /// (`/thor-eval`) asks for - provable rules, gate, teeth, pinned, decay,
    /// crowding, ship, judgement debt and contradictions - each exactly as the
    /// full report prints it (`ops::health::eval_report`). Runs the checks the
    /// full report runs for those lines and none of the others, so it ends
    /// in seconds where the full report takes minutes on a large store. Wait
    /// for it: a report that quotes a line must have read it. Not for use with
    /// --gate.
    #[arg(long, conflicts_with = "gate")]
    eval: bool,
    /// Claude Code's settings file, when it is not in the standard place (the
    /// same flag `install` has). Without it doctor looks in `~/.claude/settings.json`
    /// and says "Claude Code does not know about THOR" if THOR's hooks are in
    /// another file.
    #[arg(long)]
    settings: Option<PathBuf>,
    /// Claude Code's tool-server file, when it is not in the standard place
    /// (the same flag `install` has). Default: `~/.claude.json`.
    #[arg(long = "mcp-json")]
    mcp_json: Option<PathBuf>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    // This folder's project is spelled the way the memory already spells it.
    serve::project::load_known_scopes(&cli.db);
    say!("{}", ops::health::version_line());

    let token = match &cli.to {
        Some(_) => match std::env::var("THOR_SYNC_TOKEN") {
            Ok(t) if !t.trim().is_empty() => Some(t),
            _ => {
                say_err!("THOR_SYNC_TOKEN is not set - cannot check the replica named with --to");
                None
            }
        },
        None => None,
    };
    let replica = match (&cli.to, &token) {
        (Some(url), Some(tok)) => Some((url.as_str(), tok.as_str())),
        _ => None,
    };

    // THE DEFECT THIS CLOSES, reported at the end of two separate sessions:
    // "decay and crowding not measured (requires --checkouts)" - doctor left
    // its two most important lines unmeasured and gave no hint the flag even
    // existed. An explicit --checkouts still always wins
    // (`ops::health::resolve_checkouts_root`); this only fills the gap when
    // it was left out, and the printed line says which happened either way.
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let checkouts_root = ops::health::resolve_checkouts_root(cli.checkouts.as_deref(), &cwd);
    let checkouts = checkouts_root.as_path();

    // The event log is read once for the whole run, not once per line: on a long log each reading
    // takes seconds, and the short version, the chain line and the report all want all of it.
    let _one_reading = ops::health::share_one_reading_of_the_log();

    // Hooks Claude Code could not start: read once (the transcripts of a week are slow), said
    // in the short version below as a PROBLEM and in the full report as its detailed line.
    // The fast `--eval` form prints neither.
    let inputs = ops::health::SummaryInputs {
        hook_failures: if cli.eval { ops::health::HookFailures::default() } else { ops::health::HookFailures::scan(serve::time::now_unix()) },
        model_dir: cli.model_dir.clone(),
    };

    // The short version first, in plain words. Not for the fast `--eval` form
    // (a routine reads that one) and not for `--gate` (a script runs that one).
    if !cli.eval && !cli.gate {
        let settings = cli.settings.clone().or_else(ops::install::default_settings_path);
        let mcp_json = cli.mcp_json.clone().or_else(ops::install::default_user_mcp_path);
        for line in ops::health::plain_summary_with(&cli.db, &cwd, settings.as_deref(), mcp_json.as_deref(), &inputs) {
            say!("{line}");
        }
        // A THOR program that a hook, the tool server or a scheduled task calls
        // and that is gone (an antivirus quarantine): said here, right under the
        // short version, because every other line depends on those programs.
        let bin_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(std::path::Path::to_path_buf));
        for line in ops::health::program_lines(&cli.db, settings.as_deref(), mcp_json.as_deref(), bin_dir.as_deref()) {
            say!("{line}");
        }
    }
    say!("{}", ops::health::checkouts_root_line(&checkouts_root));
    // THOR failing to run at all comes before the per-component lines, because
    // nothing below can be trusted while it holds: a running tool server older
    // than its program on disk (field test 5, D4) and installed programs built
    // from different sources. Each is silent when there is nothing to say, so
    // the fast `--eval` form prints them too (field test 13, D1): they are the
    // two lines that predict a report that would be on file and dead.
    if let Some(bin_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(std::path::Path::to_path_buf)) {
        let lines = [ops::health::stale_tool_server_line(&bin_dir), ops::health::version_skew_line(&bin_dir)];
        lines.into_iter().flatten().for_each(|line| say!("{line}"));
    }
    if cli.eval {
        // The same chain check the plain doctor runs (10.9): an evaluation that only ever ran the
        // fast form never learned that the event log's hash chain was broken. Printed apart from
        // `eval_report`'s lines, which are the ones the routine is checked against.
        say!("{}", ops::health::store_line(&cli.db));
        // This checkout's own project, resolved exactly as the full report does
        // below, so the judgement debt line counts the same checkout.
        let checkout_project = serve::project::resolve_project(cli.repo.as_deref().unwrap_or(&cwd));
        let printed = ops::health::eval_report(&cli.db, checkouts, cli.full, checkout_project.as_deref());
        // Short by default: every headline whole, the named items a few per kind. `--full` prints all.
        let shown = if cli.full { printed.clone() } else { ops::health::compact_eval_lines(&printed, ops::health::EVAL_SHORT_PER_KIND) };
        for line in &shown {
            say!("{line}");
        }
        // THOR checks its own doctor against its own routine.
        ops::health::note_routine_gaps(&cli.db, &printed);
        say!("{}", ops::health::EVAL_FOOTER);
        return ExitCode::SUCCESS;
    }
    // Hooks Claude Code could not start come right after, in the full report.
    if let Some(line) = inputs.hook_failures.line() {
        say!("{line}");
    }
    // This checkout's own project, the same resolver every real injection
    // surface uses (`serve::project::resolve_project`) - an explicit --repo
    // wins (it already names the checkout `code_index_line` above checks
    // against), otherwise fall back to where doctor itself is standing, the
    // same default `resolve_checkouts_root` already applies to --checkouts.
    // Feeds `judgement_debt_line`'s own project-scoped half; see that
    // function's doc comment for why doctor needs this at all.
    let checkout_project = serve::project::resolve_project(cli.repo.as_deref().unwrap_or(&cwd));
    for line in ops::health::report(
        &cli.db,
        cli.index_db.as_deref(),
        cli.repo.as_deref(),
        replica,
        cli.model_dir.as_deref(),
        checkouts,
        cli.full,
        checkout_project.as_deref(),
    ) {
        say!("{line}");
    }

    // --gate turns the report above into an exit code, reusing its verdict
    // rather than deciding anything new here - see `ops::health::gate_verdict`
    // for which findings count and why. Without --gate, cli.gate is false and
    // control falls straight through to the unchanged ExitCode::SUCCESS below.
    // Uses the SAME resolved `checkouts` as the report above (inferred or
    // explicit, never the raw un-resolved flag) so a dead anchor the report
    // just named under an inferred root can never pass the gate silently for
    // no reason but this call forgetting to infer it too.
    if cli.gate {
        match ops::health::gate_verdict(&cli.db, checkouts, cli.project.as_deref()) {
            ops::health::GateVerdict::Failing => return ExitCode::FAILURE,
            ops::health::GateVerdict::Clean | ops::health::GateVerdict::NotAvailable => return ExitCode::SUCCESS,
        }
    }

    ExitCode::SUCCESS
}
