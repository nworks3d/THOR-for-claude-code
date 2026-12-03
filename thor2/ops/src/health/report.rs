use super::*;

// Each argument is a different input of one operation, passed as they are by about 130 call sites; grouping them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn report(
    db: &Path,
    index_db: Option<&Path>,
    repo: Option<&Path>,
    replica: Option<(&str, &str)>,
    model_dir: Option<&Path>,
    checkouts: Option<&Path>,
    full: bool,
    checkout_project: Option<&str>,
) -> Vec<String> {
    // The `-wal` size is read before ANYTHING else in this function, including `store_line`
    // right below (see `wal_line_from_size`): `store_line` opens and closes this report's own
    // connection to `db`, and that is enough for SQLite to have reclaimed or discarded the
    // `-wal` file by the time a later read would look at it.
    let wal_size = wal_raw_size(db);

    // One reading of the event log for every line below that needs all of it.
    let _one_reading = share_one_reading_of_the_log();
    let mut lines = vec![store_line(db)];
    // Silent unless this store is a read-only copy of another machine's memory.
    lines.extend(crate::copy_health::lines(db, serve::time::now_unix()));
    // Silent unless the WAL has actually outgrown its own store - see
    // `wal_line_from_size`'s own doc comment for why that is the right
    // default rather than a "wal: fine" line on every ordinary run.
    lines.extend(wal_line_from_size(wal_size, db));
    lines.extend(split_items_line(db));
    lines.push(dead_moment_bindings_line(db));
    // Silent at zero: a store with no secret in a note has nothing to say.
    lines.extend(secrets_in_notes_line(db));
    // Silent unless a rule of the reply or capture rulebook is dropped.
    lines.extend(ignored_rules_lines(db));
    lines.push(command_anchors_never_fired_line(db, full));
    lines.push(code_index_line(index_db, repo));
    lines.push(replica_line(db, replica));
    // Silent unless this machine has ever completed a ship - see
    // `ship_line`'s own doc comment for why "never shipped" is not itself a
    // finding worth a permanent line.
    lines.extend(ship_line(db));
    // Silent unless a Stop has ever run out of its upkeep time.
    lines.extend(stop_budget_line(db));
    // Where the last off-site copy went, or that it is failing right now.
    lines.extend(backup_line(db));
    // Silent unless a temp-until-live or tools folder is named.
    lines.extend(work_folders_report(db).detail);
    lines.extend(drain_refusals_line(db));
    lines.extend(stale_left_alone_line(db));
    lines.extend([
        falsifier_line(db),
        proof_line(db, full),
        gate_line(db),
        teeth_line(db, full),
        pinned_line(db),
    ]);
    lines.extend(pinned_block_lines(db));
    lines.extend(pin_exception_lines(db));
    lines.extend([
        decay_line(db, checkouts, full),
        crowding_line(db, checkouts, full),
        unjudged_line(db),
        semantic_line(model_dir),
        orphan_projects_line(db, checkouts),
    ]);
    lines.extend(working_copy_lines(db));
    // Silent unless standing rules do not fit at a session start somewhere.
    lines.extend(standing_rules_overflow_lines(db, full));
    // Silent unless two project names differ only in case, spaces or hyphens.
    lines.extend(split_scope_lines(db));
    // Silent unless a real refusal is on the log.
    lines.extend(refusal_outcomes_line(db, full));
    // Silent unless a rule would refuse real calls that ran fine.
    lines.extend(false_block_sweep_lines(db));
    // Silent unless something is actually owed - see `judgement_debt_line`'s
    // own doc comment for why this exists alongside `unjudged_line` above
    // rather than in place of it. `full` also lifts its named-items cap, the
    // same flag `decay_line`/`crowding_line` already take it from.
    lines.extend(judgement_debt_line(db, checkout_project, full));
    lines.extend(test_signal_line(db, checkout_project));
    lines.extend(volume_lines(db));
    lines.extend(evaluations_line(db, checkout_project));
    lines.push(cadence_line_for(db, checkout_project));
    lines.extend(work_clock_line(db, checkout_project));
    lines.extend(evaluation_batch_line(db, checkout_project, full));
    // Silent unless the store holds an open point / a rule names a
    // response-rulebook entry that is not there.
    lines.extend(open_points_line(db, full));
    lines.extend(owner_queue_line(db));
    lines.extend(answer_guard_line(db));
    // Silent unless two live checks on the same file actually disagree right
    // now - see `contradiction_line`'s own doc comment for how this differs
    // from `model::gate::opposing_literals`, which refuses a structural
    // opposition at write time and never runs here.
    lines.extend(contradiction_line(db, checkouts));
    // Silent unless a THOR bug candidate is waiting (`serve::thor_bugs`); the
    // full report also says the mode once a candidate or a mode exists.
    lines.extend(serve::thor_bugs::doctor_line(db));
    lines.extend(thor_changes_line(db, checkout_project));
    lines
}

/// The THOR-CHANGE points other projects asked for, for a project that
/// maintains THOR (`serve::thor_changes`); silent for every other project and
/// when none is open.
pub fn thor_changes_line(db: &Path, checkout_project: Option<&str>) -> Option<String> {
    let store = match open_store(db) {
        Ok(store) => store,
        Err(why) => return Some(not_checked("THOR changes", &why)),
    };
    serve::thor_changes::doctor_line(&store, db, checkout_project?)
}

/// THE TEST SIGNAL: whether the evaluation has to run the
/// project's tests again, from the real-call corpus (`serve::test_signal`).
/// `None` outside a project: there is no project whose tests it could name.
pub fn test_signal_line(db: &Path, checkout_project: Option<&str>) -> Option<String> {
    let project = checkout_project?;
    let now = serve::time::now_unix();
    Some(serve::test_signal::line(&serve::test_signal::read(db, project, now), now))
}

/// The last line of `doctor --eval`: what it printed and what it left out, so a
/// reader who needs another line knows it is one command away and not missing.
pub const EVAL_FOOTER: &str = "doctor --eval: only the lines the evaluation routine asks for (the store and chain line, as in the full report; tool server and installed programs, when one is wrong; ship, provable rules, gate, teeth, pinned, decay, crowding, false-block sweep, judgement debt, test signal, contradictions; THOR bug candidates, while one is waiting; THOR changes open, in the project that maintains THOR; rules left alone after a stale hold, while there are any), with the named items a few per kind - add --full to list every one; a line the store has nothing to say about is silent, as in the full report. For anything else - command anchors, hook launch failures, refusal outcomes, open points, the evaluation clock - run doctor without --eval; that takes longer, so wait for it to end and do not quote it before it has finished";

/// The lines of `report` that the evaluation routine (`eval-command.example.md`)
/// asks a reader to quote - `provable rules`, `gate`, `teeth`, `pinned`, `decay`,
/// `crowding`, `ship`, `judgement debt`, `contradictions`, the open THOR bug
/// candidates and changes, and the rules left alone after a stale hold - and nothing
/// else, for `doctor --eval`.
///
/// The lines come from the same functions the full report calls, with the same
/// arguments, so a line here cannot say something its twin in the full report does
/// not. Two lines differ on purpose: the bug candidates use the open-candidates form
/// (`serve::thor_bugs::open_line`, the full report prints `doctor_line`), and the
/// store/chain line is printed by `doctor` itself before these. What is left out is what
/// the routine never reads: the command anchors, the code index and replica, the backup,
/// the falsifier count, the refusal outcomes, the working copies, the evaluation clock and
/// the open points. The full report still has them.
pub fn eval_report(
    db: &Path,
    checkouts: Option<&Path>,
    full: bool,
    checkout_project: Option<&str>,
) -> Vec<String> {
    let _one_reading = share_one_reading_of_the_log();
    let mut lines = Vec::new();
    lines.extend(ship_line(db));
    lines.extend([
        proof_line(db, full),
        gate_line(db),
        teeth_line(db, full),
        pinned_line(db),
    ]);
    lines.extend(pinned_block_lines(db));
    lines.extend(pin_exception_lines(db));
    lines.extend([decay_line(db, checkouts, full), crowding_line(db, checkouts, full)]);
    lines.extend(false_block_sweep_lines(db));
    lines.extend(judgement_debt_line(db, checkout_project, full));
    lines.extend(test_signal_line(db, checkout_project));
    lines.extend(contradiction_line(db, checkouts));
    lines.extend(serve::thor_bugs::open_line(db));
    lines.extend(thor_changes_line(db, checkout_project));
    lines.extend(stale_left_alone_line(db));
    lines
}

/// How many named lines of one kind the short form of `doctor --eval` keeps under a
/// headline; the headline itself always carries the count.
pub const EVAL_SHORT_PER_KIND: usize = 3;

/// The short form of `doctor --eval` (what it prints without `--full`): every headline line
/// (a line that starts at the left edge) stays whole, so the summary and every number an
/// evaluation quotes is there; under a headline, the indented lines that name single items
/// are kept `per_kind` at a time per kind (the text before the first colon or quote) and the
/// rest is replaced by one line that says how many were left out and how to get them.
/// A large store prints tens of KB of such lines; with `--full` nothing is left out.
pub fn compact_eval_lines(lines: &[String], per_kind: usize) -> Vec<String> {
    // The kind of a named line: its words up to the first colon or quote, without a leading count.
    fn kind_of(line: &str) -> String {
        let text = line.trim_start().trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ');
        text.chars().take_while(|c| *c != ':' && *c != '\'').take(32).collect::<String>().trim().to_string()
    }
    // One headline with the named lines under it, in order.
    let mut blocks: Vec<(String, Vec<String>)> = Vec::new();
    for physical in lines.iter().flat_map(|l| l.lines()) {
        match blocks.last_mut() {
            Some((_, named)) if physical.starts_with(char::is_whitespace) => named.push(physical.to_string()),
            _ => blocks.push((physical.to_string(), Vec::new())),
        }
    }
    let mut out = Vec::new();
    for (headline, named) in blocks {
        out.push(headline);
        let mut seen: Vec<(String, usize)> = Vec::new();
        for line in &named {
            let kind = kind_of(line);
            let at = seen.iter().position(|(k, _)| *k == kind).unwrap_or_else(|| {
                seen.push((kind, 0));
                seen.len() - 1
            });
            seen[at].1 += 1;
            if seen[at].1 <= per_kind {
                out.push(line.clone());
            }
        }
        for (kind, count) in seen.into_iter().filter(|(_, count)| *count > per_kind) {
            out.push(format!("  and {} more '{kind}' line(s), not shown here (doctor --eval --full lists every one)", count - per_kind));
        }
    }
    out
}

/// THOR checks its own doctor against its own routine: every labelled line
/// `doctor --eval` prints must be one the installed evaluation routine names,
/// or the agent is left to guess what the line means. A label the routine
/// never mentions becomes a THOR bug candidate (`serve::thor_bugs`). Silent
/// when the routine is not installed. Writes only the candidates sidecar.
pub fn note_routine_gaps(db: &Path, printed: &[String]) {
    let Some(path) = serve::claude_dirs::eval_command_file() else { return };
    let Ok(routine) = std::fs::read_to_string(path) else { return };
    note_routine_gaps_against(db, &routine, printed);
}

/// `note_routine_gaps` against a routine text in hand; the labels it noted.
pub fn note_routine_gaps_against(db: &Path, routine: &str, printed: &[String]) -> Vec<String> {
    let gaps = serve::thor_bugs::routine_gaps(routine, printed);
    for label in &gaps {
        serve::thor_bugs::add(db, serve::thor_bugs::doctor_routine_finding(label));
    }
    gaps
}

/// The three-way answer `--gate` needs. See `gate_verdict` for exactly what
/// separates `Clean` from `Failing`, and why a store that could not be
/// judged is neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateVerdict {
    /// The store could not be judged at all: missing, or present but
    /// unreadable. The caller must treat this as a PASS, never a failure -
    /// see `gate_verdict`'s doc comment.
    NotAvailable,
    /// The store was judged and nothing gate-worthy was found.
    Clean,
    /// The store was judged and at least one real finding was found.
    Failing,
}

/// Decide `--gate`'s verdict with the same functions (`decay_check`, `chain_intact`) the
/// plain-language lines above use, so the verdict and the printed lines cannot disagree. While
/// a reading is shared (doctor holds one around the report and the gate) the decay scan is
/// computed once. This function is the one place that decides which finding is gate-worthy; `doctor` only
/// turns its answer into an exit code.
///
/// FAILS the gate (`Failing`):
///
/// - The event chain is broken (`chain_intact`, the same check `store_line`
///   reports as "CHAIN BROKEN"): the store's own audit trail no longer
///   holds together. Not a matter of degree or opinion, and worse than any
///   single item being wrong, so this applies regardless of `project`.
/// - A dead anchor, or a proof that now comes out FALSE (`decay_check`): a
///   fact that fires nowhere, or a rule whose own machine-checkable claim is
///   presently untrue. Both are current and concrete, not historical debt -
///   scoped to `project`'s own items when one is given, so one repository's
///   gate can never be failed by another checkout's rot under the same
///   `--checkouts` directory.
///
/// Does NOT fail the gate (`Clean`, even where the line above may read as
/// less than perfect) - and why each was left out:
///
/// - Code index / replica lines report a COMPANION system's staleness or
///   reachability, never the memory's own correctness. A replica that is
///   merely unreachable (no network, a cloud sandbox) would fail every
///   single commit for a reason that has nothing to do with what changed -
///   exactly the kind of noise that trains people to skip a gate.
/// - Falsifier coverage and provable-rule coverage are whole-store
///   PERCENTAGES of historical debt, not a defect introduced by this run.
///   Forcing either up in bulk was already tried and explicitly rejected
///   (raise per fact where being wrong is costly, never bulk-link the whole
///   store) because it reintroduces the noise this whole feature exists to
///   keep out - so the gate must not recreate that same pressure by another
///   route. (Also: `declare` already requires a falsifier for anything that
///   can fire, so a missing one is legacy debt from before that rule
///   existed, never something a normal write can create today.)
/// - Unjudged items are explicitly a nudge, not a defect: silence decides
///   nothing about whether an item belongs where it fired.
/// - Semantic search mode is a build/deploy fact (is the feature compiled
///   in, is a model installed on THIS machine) - never a statement about
///   any store's content, so it can never be a store's finding.
/// - Orphan project keys are real, but only as trustworthy as the
///   `--checkouts` directory is complete. Miss one sibling checkout, rename
///   a project, or archive one on purpose, and this reports an orphan that
///   has nothing to do with the commit being gated - a false positive with
///   no way for `project` to rule it out the way it can for decay. Left out
///   until it can be scoped as safely as decay already is, rather than risk
///   exactly the false positive this function exists to avoid.
///
/// FAILS OPEN (`NotAvailable`) when the store is missing or cannot be read.
/// A cloud session has no thor.db at all, and must never be blocked by its
/// absence - nor may a store that is present but corrupt/mid-sync turn into
/// a build failure, since neither case says anything about whether THIS
/// change is wrong. A gate that cries wolf gets bypassed, which is the reason every
/// "does not fail" case above errs toward `Clean` as well.
pub fn gate_verdict(db: &Path, checkouts: Option<&Path>, project: Option<&str>) -> GateVerdict {
    let events = match open_and_read(db) {
        Ok(e) => e,
        Err(_) => return GateVerdict::NotAvailable,
    };
    let chain_broken = !chain_intact(&events);
    let decay_finding = match &*decay_check(db, checkouts) {
        DecayCheck::Counted { dead, failing, .. } => dead.iter().chain(failing).any(|rot| project.is_none_or(|only| only == rot.project)),
        _ => false,
    };
    if chain_broken || decay_finding {
        GateVerdict::Failing
    } else {
        GateVerdict::Clean
    }
}
